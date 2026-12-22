# HACKY-DMA-BUF — capability-driven Vulkan-to-GTK4 GPU interoperability

Reusable reference implementation and methodology for presenting offscreen **Vulkan** frames inside
**GTK4 / GSK** without CPU readback *where a verified GPU transport permits it* — including drivers/GPUs that lack
`VK_EXT_external_memory_dma_buf` (e.g., legacy NVIDIA drivers) by bridging through **Vulkan
`OPAQUE_FD` + `GL_EXT_memory_object_fd` + `GL_EXT_semaphore_fd` + `GdkGLTextureBuilder`**, with
first-class `DMA-BUF` (`GdkDmabufTextureBuilder`) when available and automatic per-frame `Memory`
(`GdkMemoryTexture`) fallback.

Extracted and generalized from an internal Linux terminal GPU-interop project (ARXANT) after
closing Phase 1 (`AT-02` / `W0`–`W5`) and Phase 2 (`AT-03` live X11 opaque-FD + OpenGL runtime
switching).

## Compatibility Snapshot (Verified Evidence)

Each row reflects an evidence-scoped test run under [`docs/compatibility/`](docs/compatibility/) —
never an inferred cross-session guarantee:

| Device / Producer | Session / Compositor | Transport | Result | Record |
| --- | --- | --- | --- | --- |
| NVIDIA GeForce GTX 750 (`550.163.01`) | X11 (`GTK 4.18.6`) | `OPAQUE_FD_GL` | **Pass (4/4)** | [`gtx750-gtk-x11-20261218.json`](docs/compatibility/gtx750-gtk-x11-20261218.json) |
| Mesa Lavapipe (CPU Vulkan) | X11 (`GTK 4.18.6`) | `DMA-BUF` | **Pass (4/4)** | [`lavapipe-gtk-x11-20261218.json`](docs/compatibility/lavapipe-gtk-x11-20261218.json) |
| Mesa Lavapipe (CPU Vulkan) | Wayland (`weston 14.0.2` headless) | `DMA-BUF` | **Pass (3/3)** | [`lavapipe-weston-headless-20261218.json`](docs/compatibility/lavapipe-weston-headless-20261218.json) |
| NVIDIA GeForce GTX 750 (`550.163.01`) | Wayland (`weston 14.0.2` headless) | `Memory` (host comp.) | **Pass (3/3)** | [`gtx750-weston-headless-20261218.json`](docs/compatibility/gtx750-weston-headless-20261218.json) |

## Mission: keep capable hardware useful

AI-driven hardware demand makes extending existing equipment's useful lifetime
increasingly important. This project avoids assuming that an older or unusual GPU
must be discarded because it lacks a specific modern interoperability extension.
The contract is **capability negotiation, explicit ownership, verified pixels
and truthful fallback**, not GPU-generation whitelists. The same method can
help on older, embedded, virtual or professional hardware if the *actual*
driver and consumer expose compatible capabilities.

**Terminology matters:** Vulkan `OPAQUE_FD` external memory is **not** a DRM
DMA-BUF. Importing a texture into GTK without CPU readback does not prove
end-to-end zero-copy through the compositor or direct scanout. Supported
transports and failure conditions must be established per host and session.
See [the portability contract](docs/PORTABILITY.md).

The existing GTX 750 result is a **documented GTK/X11 handoff**, not
an accepted full Ghostty integration or a tested COSMIC/Wayland configuration.
Scope and provenance are tracked separately in
[the compatibility evidence guide](docs/COMPATIBILITY.md).

## 1. The Three-Tier Transport Hierarchy

Negotiate once per surface against the live GPU and consumer GL context, then verify per frame:

1. **`DMA-BUF` (`AT_FRAME_KIND_DMABUF` -> `GdkDmabufTextureBuilder`)**
   - Requires `VK_EXT_external_memory_dma_buf` and `VK_EXT_image_drm_format_modifier`.
     Vulkan enumerates single-plane modifiers and checks each candidate's exportability for
     the requested format and image usage before allocating a modifier-tiled image.
   - The producer exports the selected modifier, fourcc, plane FD, offset and stride. GTK4
     imports via `GdkDmabufTextureBuilder` only where the consumer accepts the tuple.
2. **`OPAQUE_FD_GL` (`AT_FRAME_KIND_OPAQUE_FD_GL` -> `GdkGLTextureBuilder`)**
   - Used when DMA-BUF is unavailable, provided Vulkan exposes `VK_KHR_external_memory_fd` +
     `VK_KHR_external_semaphore_fd` **and** the consumer `GdkGLContext` exposes
     `GL_EXT_memory_object_fd` + `GL_EXT_semaphore_fd` **and** at least one `GL_DEVICE_UUID_EXT`
     matches `VkPhysicalDeviceIDProperties.deviceUUID`.
   - **Producer (Vulkan):** allocates a bounded 3-slot `VkImage` (`VK_IMAGE_TILING_OPTIMAL`,
     `VK_EXTERNAL_MEMORY_HANDLE_TYPE_OPAQUE_FD_BIT`, honoring `dedicated_allocation`), transitions
     with `VK_QUEUE_FAMILY_EXTERNAL` release/acquire barriers, exports `memory_fd` +
     `producer_sync_fd` (`OPAQUE_FD`) + optional `consumer_sync_fd` (`OPAQUE_FD`), and tracks
     slot state (`Free -> VkRecording -> ProducerReady -> Exported -> ConsumerRetiring ->
     VkReacquired`) with fence-timeout quarantine (`W0-L`).
   - **Consumer (GTK4 / GL):** makes its `GdkGLContext` current, imports `memory_fd` via
     `glImportMemoryFdEXT` (honoring `GL_DEDICATED_MEMORY_OBJECT_EXT`), binds immutable storage
     with `glTexStorageMem2DEXT`, waits on `producer_sync_fd` with `glWaitSemaphoreEXT(...,
     GL_LAYOUT_GENERAL_EXT)`, creates a `GLsync` with `glFenceSync` + **`glFlush()`**, hands the
     texture + sync + destroy callback to `GdkGLTextureBuilder`, and in the texture destroy
     callback signals `consumer_sync_fd` (`glSignalSemaphoreEXT` + `glFlush()`), deletes GL
     objects, calls `notify_consumer_done`, and releases the lease.
3. **`Memory` (`AT_FRAME_KIND_MEMORY` -> `GdkMemoryTexture`)**
   - Per-frame and whole-surface fallback when GL interop is absent, UUIDs mismatch, import fails
     (`presentation_health == .unhealthy`), or an individual batch exceeds GPU draw budgets (e.g.,
     color glyphs or `> MAX_GPU_MASKS`).

## 2. Hard-Won Pitfalls Solved in This Repo

Any team reusing this pattern on Linux/GTK4 should keep these verified invariants:

1. **Dispatch through `libepoxy` (`epoxy_gl*` function pointers), never `libGL.so` (`gl*`).**
   - GTK4 under Wayland or `GDK_DEBUG=opengl` creates an **EGL / OpenGL ES 3.2** context, not a
     GLX context. Calling `libGL.so.1`'s `glImportMemoryFdEXT` / `glTexStorageMem2DEXT` directly
     from FFI (Zig/Rust) hits GLX's empty stub dispatcher, silently produces `GL_NO_ERROR`, and
     renders all-zero `(0,0,0,0)` textures.
   - `libepoxy.so.0` exposes `epoxy_gl*` as **global function pointers (`D` data symbols)**, not
     functions (`T`). Declare them as `extern const epoxy_gl*: *const fn (...) callconv(.c) ...`
     and invoke through the pointer (`probes/` C files get this automatically via `#include
     <epoxy/gl.h>` macros).
2. **Use exact `GL_EXT_memory_object` UUID enums (`0x9596` / `0x9597`).**
   - `GL_NUM_DEVICE_UUIDS_EXT = 0x9596` and `GL_DEVICE_UUID_EXT = 0x9597` (note `0x9590`/`0x9591`
     are `GL_LAYOUT_*` enums). Always drain stale `glGetError()` before probing UUIDs.
3. **Call `glFlush()` immediately after `glFenceSync(GL_SYNC_GPU_COMMANDS_COMPLETE, 0)`.**
   - `GdkGLTextureBuilder` passes `GLsync` to GTK4's GSK render context. Per OpenGL sync rules,
     a cross-context `GLsync` requires `glFlush()` in the originating context before GSK waits/draws
     with it.
4. **Track per-slot render transport truth (`rendered_via_opaque_fd` / `rendered_via_dmabuf`).**
   - Never export an `OpaqueFdSlotTarget` or `DmabufSlotTarget` simply because it is allocated;
     if a batch falls back to CPU/memory composition (`gpu_eligible == false`), mark the slot
     `rendered_via_* = false` so `poll_opaque_fd_frame` returns `AT_UNSUPPORTED` and the caller
     polls the CPU `Memory` frame instead of displaying an uninitialized `(0,0,0,0)` GPU image.
5. **Separate backend strictness from transport fallback.**
   - Pinning `backend = vulkan` strictly (`strict_no_backend_fallback`) should not forbid
     Vulkan-to-CPU `Memory` fallback unless the caller explicitly demands zero-copy-only
     (`strict_no_transport_fallback`).
6. **Never leak `GdkGLContext` currency on error paths.**
   - Always `defer` clearing the current GL context when `make_current` succeeds, and release
     duplicated FDs on every error branch.
7. **Create renderer/surface handles on the render worker, not the UI thread.**
   - The Rust ABI binds `at_renderer`/`at_surface` handles to the thread that created them
     (`creator_thread: ThreadId` in `renderer/src/lib.rs`); wrong-thread calls return
     `AT_INVALID_ARGUMENT` and leave the handle untouched. A surface created before the renderer
     worker starts therefore rejects every later `at_surface_resize`/submit, which surfaces as a
     terminal that opens but never paints.
   - Keep the whole lifecycle inside the worker callbacks: `threadEnter` does
     `at_renderer_create` → route policy/capability negotiation → `at_surface_create`, and
     `threadExit` does `at_surface_destroy` → `at_renderer_destroy` in that exact order.
     CPU-side state (`deinit`) must not destroy handles.
   - The UI thread may only use consumer-safe calls: `takeFrame()`, `notify_consumer_done`, and
     `at_frame_release`. Marshal state changes (e.g. presentation-health downgrades) through the
     worker message queue instead of calling handle mutators inline.
   - A **runtime capability probe must be a throwaway handle** created and destroyed on the
     caller's own thread (`defer at_renderer_destroy`), never stored into the real device — that
     keeps the probe legal from the UI thread without violating handle ownership.
8. **Demote memory-only transport to host composition on NVIDIA devices.**
   - On the NVIDIA proprietary Linux stack, `libnvidia-glcore` is shared between the GL/EGL and
     Vulkan drivers. Destroying Vulkan objects (notably readback fences in
     `render_layers_clipped`) while any GL context lives in the process segfaults inside glcore.
   - `Surface::new_for_renderer` computes the ACTIVE transport from physical-device capability
     flags first and, when the active transport is memory-only AND `is_nvidia_device()`, skips
     pipeline creation entirely (host composition) — verified by
     `test_nvidia_memory_transport_demotes_to_host_composition` (58 Rust tests, 1 manual GPU
     benchmark ignored). Zero-copy
     transports (opaque-FD / DMA-BUF) on NVIDIA are unaffected, and `preferred_device` pins a
     GPU back in.
9. **Compositors may stall frame pacing; never assume prompt lease release.**
   - A compositor that stops driving frame cycles (e.g. nested `kwin_wayland --virtual`) keeps
     the last presented frame alive inside GSK's render tree, so the consumer texture and the
     producer lease behind it legitimately cannot finalize until the surface is torn down.
   - The GTK handoff test bounds the prompt-release wait and falls back to deterministic
     teardown-release verification; production absorbs the same retention via the 3-slot pool
     and teardown quarantine. Negotiate the surface transport from the live capability query
     (memory when `GL_EXT_semaphore_fd` is absent) instead of hard-coding zero-copy flags.

## 3. Repository Contents

- `renderer/` (`desktop/renderer/`): Rust `arxant-renderer` offscreen Vulkan crate (`ash` + C ABI
  `include/arxant_renderer.h` + Zig mirror `arxant_renderer.zig`), including:
  - `src/{abi,lib,surface,vulkan}.rs`, `src/shaders/`
  - `tests/gtk_x11_handoff.c` (`B09`–`B13` multi-frame, coalescing, resize, multi-surface,
    fallback, plus production DMA-BUF import via `GdkDmabufTextureBuilder`), `tests/test_c_abi.c`,
    and 58 Rust unit/ABI/resource/thread/Vulkan tests (1 manual GPU benchmark ignored)
- `vendor/rio/` (`desktop/vendor/rio/`): Pinned Rio/Sugarloaf workspace referenced by
  `renderer/Cargo.toml` (`../vendor/rio/sugarloaf`) so `renderer/` builds offline standalone.
- `ghostty-bridge/`:
  - [`patches/`](ghostty-bridge/patches/README.md): renderer, host-control, negotiated-transport,
    DMA-BUF retry, GL-context restore, frame-telemetry, error-free downgrade and zero-copy-route
    patches plus the hash manifest (8 patches).
  - `changed-zig-sources/`: Materialized Ghostty Zig renderer & GTK consumer sources
    (`Arxant.zig`, `arxant/*`, `renderer.zig`, `generic.zig`, `image.zig`, `cell.zig`,
    `Overlay.zig`, `Dmabuf.zig`, `render_surface.zig`, `surface.zig`, `application.zig`,
    `SharedDeps.zig`, etc.)
  - `scripts/`: `test_terminal_handoff.sh`, `build_terminal.sh`, `stage_ghostty.py`
  - `tests/`: `test_ghostty_patch.py`, `test_build_terminal.py`
- `probes/`: Standalone minimal C prototypes and hardware dumps:
  - `at02-nvidia-opaque-gl.c` — minimal GTX 750 `OPAQUE_FD` + `GL_EXT_memory_object_fd` +
    `GL_EXT_semaphore_fd` -> `GdkGLTextureBuilder` reproducer
  - `at02-llvmpipe-dmabuf-probe.c` — `DMA_BUF` -> `GdkDmabufTextureBuilder` probe
  - `at02-gdk-gl-interop-cap.c` & `at02-gtk-dmabuf-formats.c` — GDK capability/format probes
  - `arxant-at02-wait-x11-content.c`, `arxant-at02-gtx750-vulkaninfo.txt`, and
    `ds-888c65e2-db12-46b0-9914-5e3973e4fca4.json`
- `docs/`: `ARXANT_TERMINAL_LINUX_SPEC.md`, `terminal-gpu-interop-bridge-plan.md`, and related
  `terminal-*.md` architecture/baseline docs.

## 4. Quick Verification

```sh
# Rust crate unit/ABI/Vulkan suite (offline)
cargo test --offline --manifest-path renderer/Cargo.toml --target-dir /tmp/hacky-dmabuf-target --jobs 30

# Minimal standalone C probe (X11/Wayland)
cc -std=c11 -Wall -Wextra -Werror probes/at02-nvidia-opaque-gl.c \
  $(pkg-config --cflags --libs gtk4 epoxy vulkan) -o /tmp/at02-nvidia-opaque-gl
```

## 5. Portability, validation and contributions

- [Portability contract](docs/PORTABILITY.md) — precise transport semantics,
  security/lifetime invariants, and the difference between avoiding CPU
  readback and end-to-end zero-copy.
- [Compatibility evidence and record format](docs/COMPATIBILITY.md) —
  evidence-scoped results, not a vendor support guarantee.
- [Expansion roadmap](docs/ROADMAP.md) — compositor acceptance, typed
  negotiation telemetry, portability to new consumers and benchmarking.
- [Recorded observations](docs/compatibility/) — GTX 750 and Lavapipe GTK/X11
  handoffs and the pre-reboot driver baseline, with separate scopes.

The standard-library-only matrix tool turns independently contributed
evidence records into a deterministic, reviewable table:

```sh
python3 -m unittest discover -s tests -v
python3 tools/interop_matrix.py --check docs/compatibility/*.json
python3 tools/interop_matrix.py docs/compatibility/*.json
```

This utility validates the **records**, not GPU function or the truth of
contributed evidence. Add separate records for separately verified capability,
GTK handoff, full application and compositor scopes. Do not turn successful
X11 results into inferred Wayland/other-compositor compatibility.

The [ARXANT interop updates](renderer/README.md#arxant-interop-updates) preserve
both the C ABI and the pinned Ghostty base. Full terminal acceptance remains open.

## License

Licensed under the [SWORD Restricted Source Licence v1.2 (SRSL-1.2)](LICENSE).
