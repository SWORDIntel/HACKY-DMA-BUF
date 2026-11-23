# ARXANT Terminal — Linux implementation specification

**Revision:** 1.1 — opaque-FD transport plan; baseline dated 14 November 2026
**Status:** Implementation plan with bounded t420 diagnostic evidence, not integrated qualification.
No host-performance or compositor zero-copy validation claimed.
**Canonical repository path:** `docs/design/ARXANT_TERMINAL_LINUX_SPEC.md`
**Repository:** `SWORDIntel/ARXANT`  
**Working executable name:** `arxant-terminal`  
**Target:** X11 first; native Wayland subsequently; Linux-only desktop component.

## 1. Decision and outcome

Build an optional native terminal application around Ghostty's existing Linux GTK interface, terminal engine and text handling, with a Linux-only adaptation of Rio's Sugarloaf native Vulkan rendering code. Keep Ghostty's OpenGL path as a real compatibility alternative. Replace ARXANT's active WezTerm-specific integration with a small terminal-host interface, port useful Contour-era behavior, and remove obsolete terminal dependencies once their replacements pass the migration tests.

This is not a merger of three complete terminal applications. It is one Ghostty-derived application, one authoritative terminal state, two rendering choices, and one ARXANT host-control contract. ARXANT's native C agent remains an independent process, usable in any terminal, over SSH, and without the desktop component.

Success means a responsive, mouse-friendly terminal for real ARXANT work: independent session forks, reliable exact-session recovery, useful tabs and splits, image rendering, command/output navigation, and explicit agent-control boundaries. Vulkan is an implementation choice, not a claim of superior performance on unmeasured hardware.

### Release boundaries

| Requirement | First supported release | Subsequent work |
|---|---|---|
| Desktop/display | Linux x86-64, native X11; KDE is the primary acceptance environment | Native Wayland on KDE and one additional compositor; other Linux architectures after qualification |
| Main renderer | Rio-derived native Vulkan, offscreen output into Ghostty/GTK | Lower Vulkan requirements only after a feature audit; additional optimizations |
| Compatibility | Ghostty OpenGL; documented software-OpenGL experiment where the installed stack supports it | Direct CPU renderer after correctness/feature-parity work |
| ARXANT integration | Status, tabs/splits, capture, controlled input, exact `/fork`, managed recovery | Broader optional tooling only after the core contract is stable |
| Platforms removed | Apple application/runtime/renderer paths and unrelated non-Linux frontend targets | No requirement to reintroduce them |
| Out of scope | Electron/browser shell, bundled AI provider layer, cloud accounts, mandatory services, OpenCL/SYCL/NPU/FPGA backends, remote-control listeners on TCP, general terminal plugin framework | Compute experiments remain possible behind the rendering boundary, not dependencies of this release |

The Linux-only scope applies to this desktop component. Do not opportunistically remove unrelated ARXANT Android, remote Windows, or other existing runtime functionality.

## 2. Inspected baseline and evidence

Use these as the initial, reproducible source bases, not floating branches:

| Component | Inspected reference | Resolved commit |
|---|---|---|
| ARXANT | Remote default branch `master` | `9514eba5052dcb6bc11f476a79986d53d7708570` |
| Ghostty | `v1.4.0` | `83fb95624b0439ee660c2679b43b38c8b63769cd` |
| Rio | `v0.5.30` | `72e05649327a941373bf61eda587a6ac8f80209d` |

These are inspected baselines, not a promise that they will remain the latest or that the user's local checkout matches them. Before editing, discover the actual local path, branch, dirty changes, toolchains, GPU, driver, GTK and display session. Preserve uncommitted work. Do not replace a newer local implementation with this snapshot. The remote branch is named `master`, despite prior conversational references to “main.” [A1, G1, R1]

### Findings that materially affect implementation

**ARXANT already has reusable functionality.** Current production sources include `src/terminal/wezterm.c`, `src/terminal/fork_launch.c`, and `src/tools/wezterm_tool.c`. `docs/wezterm.md` describes exact-session recovery, and `scripts/terminal_restore.py` implements private manifests, host identity, generation checks and locking. Do not rebuild session storage in the frontend. [A2–A7]

**Bare `/fork` is currently hardwired to WezTerm.** It uses a sibling tab inside WezTerm and `wezterm start` outside it. The snapshot and exact UUID survive launcher failures. The new implementation must replace the terminal selection without weakening that session behavior. Its current new-window path can classify uncertain results as success; the replacement must represent uncertainty explicitly. [A2, A3]

**Requirements raised by the operator (14 November 2026).** These restate the finding above as
testable requirements:

- **REQ-FORK-1 — default to the hosting terminal.** A bare `/fork` must launch into whatever terminal
  is hosting the current session, not select a terminal by name. The terminal name is not a
  configuration input for the default path.
- **REQ-FORK-2 — never report a launch as success when it is unknown.** A launcher that cannot prove
  it started must return an explicit uncertain outcome alongside the saved session UUID and resume
  command. Success is only a positive, observed result.

**The current pane tool has incomplete semantics.** `label` and `no_focus` are accepted but ignored, `event` is unsupported, and sending input is not proof of command completion. Port intent and authorization, not those limitations. Its manually assembled JSON and command/exit handling deserve replacement with validated structured results and byte-level input tests. [A5]

**Contour is a legacy migration input, not another dependency to revive.** The checked changelog records replacing Contour with WezTerm, and the checked production build includes WezTerm rather than a Contour adapter. Inventory local/untracked Contour assets as well: the remote evidence does not establish that all local remnants are gone. Historical changelog references stay historical. [A6, A8]

**Ghostty already separates drawing from GTK presentation.** The inspected GTK surface consumes either DMA-BUF frames or memory frames, and requests CPU readback if importing a DMA-BUF fails. Readback is still GPU rendering followed by a copy, not a native CPU renderer. [G2]

**Ghostty does not already provide runtime renderer switching.** Its inspected `renderer.zig` selects one backend at compile time. Runtime Vulkan/OpenGL selection and fallback are explicit new work, not an existing configuration flag. [G3]

**Rio's C wrapper is the wrong boundary to preserve wholesale.** The wrapper is AppKit-oriented and also depends on `rio-grid`, `rio-vt` and `librio`. Reuse the low-level rendering code through a narrower Linux adapter, without importing a second terminal parser or a second interpretation of terminal state. The inspected native Vulkan context requests Vulkan 1.3 and owns a swapchain/presentation surface. Offscreen output is a required adaptation. [R2–R4]

## 3. Architecture and ownership

```text
ARXANT native C runtime                 Other shell/TUI processes
        | PTY + scoped control                   | PTY
        +--------------------------+-------------+
                                   |
                   Ghostty terminal engine / state
                   parsing, scrollback, selection,
                   input, shaping, image semantics
                                   |
                 prepared glyphs / cells / image draws
                                   |
                    per-surface renderer interface
                       /                       \
        Rio/Sugarloaf Vulkan adapter       Ghostty OpenGL
        Linux-only, offscreen             retained backend
                       \                       /
                 exported-frame + release contract
            DMA-BUF / opaque-FD GL import / memory frame
                                   |
               GTK presentation layer (GL import proposed)
                    X11 now / Wayland subsequently
```

**GTK owns windows, input methods, drag-and-drop, the application lifecycle and presentation.** The renderer never presents directly into the application's top-level X11 window. Do not insert a Rio Xlib swapchain inside a GTK-owned surface or create X11 child windows for every pane.

**Ghostty owns terminal semantics.** Keep its VT parser, keyboard and mouse protocols, scrollback, selection, shell integration, Unicode handling and Kitty graphics interpretation. The adapter receives prepared drawing data. Do not feed Ghostty state into Rio's terminal `Square` model and re-run Rio's terminal/parser/shaping pipeline.

**ARXANT owns conversations and execution state.** Terminal state may reference a session UUID; it does not become a second conversation database or a replacement for QIHSE/KEYSTONE. A terminal title is never a session identity or evidence of execution success.

**The renderer owns GPU resources.** Glyph atlases, image textures, command resources and output buffers belong to the rendering device/surface layer. Exported frames retain sufficient references to keep their resources alive until both GPU work and consumer use have finished.

A successful implementation keeps these ownership boundaries even if internal filenames change to match the actual upstream tree.

## 4. Remove the Apple integration correctly

Create a maintained Linux renderer adapter rather than extending `sl_new(NSView *, ...)` into a cross-platform constructor.

Remove from the desktop component's active sources and dependency graph: AppKit/NSView/CAMetalLayer adapters, Metal backend selection, Objective-C/Swift frontend glue, Apple frameworks, Xcode project integration, notarization and macOS bundle generation. Remove equivalent unused Windows/web frontend targets from this Linux component. No Apple SDK, framework stub or compatibility shim may be required to configure, build, link or test it.

Do **not** delete common rendering, font or lifetime code simply because it is adjacent to a macOS implementation. Preserve upstream license texts, attribution and provenance. Keep immutable upstream archives outside the maintained generated source tree if needed for reconstruction; excluded archive content is not a runtime dependency.

Do not carry `libsugarloaf`'s high-level Rio terminal convenience API into the new adapter. Depend on Sugarloaf's renderer primitives and the smallest required support crates. Audit the transitive graph. Shared graphics POD types are acceptable; a second VT engine is not. Keep Ghostty's existing Linux shaping and rasterization behavior rather than introducing CoreText replacements or a second font fallback policy.

The renderer ABI must not take `Display *`, XID, XCB window, `wl_surface *` or `NSView *`. Offscreen targets, output capabilities and device identities are enough. This is the key decision that prevents an X11-only constructor from becoming the next portability obstacle.

## 5. Renderer implementation contract

### 5.1 Adapter and ABI

Use a Rust static library for the Rio-derived implementation and a narrow, versioned C ABI for Zig integration. ARXANT's C executable does not link this library.

The following sketch describes the planned boundary. Corresponding entry points now exist in
`desktop/renderer/include/arxant_renderer.h`; that current header, not this abbreviated sketch,
is the ABI authority. The opaque-FD negotiation/descriptor API in §5.4.2 remains **proposed**:

```c
/* All structures carry abi_version and struct_size where appropriate. */
uint32_t at_renderer_abi_version(void);
at_result at_renderer_create(const at_renderer_desc *, at_renderer **);
at_result at_surface_create(at_renderer *, const at_surface_desc *, at_surface **);
at_result at_surface_resize(at_surface *, const at_extent *);
at_result at_renderer_upload_glyphs(at_renderer *, const at_glyph_batch *);
at_result at_renderer_upload_image(at_renderer *, const at_image_upload *);
at_result at_renderer_retire_resource(at_renderer *, at_resource_id);
at_result at_surface_submit(at_surface *, const at_draw_batch *);
at_result at_surface_poll_frame(at_surface *, at_exported_frame *);
void      at_frame_release(at_exported_frame *);
void      at_surface_destroy(at_surface *);
void      at_renderer_destroy(at_renderer *);
```

Opaque handles, fixed-width integers and pointer/length arrays cross the boundary. Do not export Rust collections, Zig layout-dependent structs, exceptions or ownership-ambiguous pointers. Explicitly define enum values, alignment, byte order, alpha conventions and zero/unknown-field behavior. Every result distinguishes success, not-ready, invalid input, unsupported capability, allocation failure and device loss.

Validate counts, dimensions, arithmetic and buffer lengths before access. Copy or retain submission data under a documented lifetime contract; never keep a borrowed caller pointer past its lifetime. Allocations must be released by their originating allocator. No panic may unwind across the ABI. Error buffers are bounded and do not dump terminal content.

Create and mutate rendering objects on their owning rendering thread. Queue release notifications back to that thread where necessary. Do not add unchecked `Send`/`Sync` implementations merely to satisfy the compiler. GTK widget work remains on the GTK thread.

### 5.2 Mapping Ghostty drawing to Sugarloaf

Keep Ghostty shaping and glyph rasterization. Translate its prepared output into Sugarloaf draw primitives: background rectangles, glyph placements, cursor/decorations, images, clipping and layering. Reuse existing atlas/upload primitives where appropriate; do not run a second shaper.

The adapter must preserve:

- Glyph positions and clipping for wide characters, combining marks, ligatures, variation selectors, fallback fonts, emoji and styled text.
- Monochrome coverage and color glyph textures, correct bearings/baselines, underline variants, strikethrough and block/beam/underline cursors.
- Selection and search highlighting, reverse-video and opacity behavior, with explicit premultiplication and color-space handling.
- Images above/below text, placements, clipping, replacement/deletion, scrolling and animation frames as directed by Ghostty.

Uploads use immutable resource IDs and explicit revisions. Retiring a glyph/image resource defers destruction until no submitted frame or exported texture references it. Replacing an image must not mutate pixels still being sampled by a consumer. Atlas keys include font identity, glyph index, relevant style/variation settings, render size and scale. Handle DPI changes and cache invalidation without stale glyphs. Share immutable device-level resources where safe; do not share mutable per-session state.

Ghostty's existing graphics semantics must survive the adapter. Reusing Rio rendering does not mean using Rio's Kitty parser, and neither engine's existing feature list proves adapter parity. Image animation, relative placement and color glyphs are explicit acceptance tests. [G4]

### 5.3 Offscreen Vulkan output

Adapt Sugarloaf's native Vulkan code to render into owned offscreen images. Separate device/queue/resource management from the existing window/swapchain-specific context. Reuse compatible lifetime and shader infrastructure rather than rewriting the renderer gratuitously.

Negotiate actual image and external-memory capabilities before allocating targets. Query format, tiling/modifier, usage and export support. Prefer a GPU compatible with GTK's presentation path, not an arbitrary device with the largest memory capacity. Support an explicit device override using a stable identity and show both requested and selected devices in diagnostics.

Initially retain the inspected Vulkan 1.3 requirement. Lowering it requires auditing actual feature use and adding tests; removing Mac code does not lower GPU API requirements. Absence of Vulkan support must not prevent loading the OpenGL alternative. [R3]

### 5.4 Export, synchronization and lifetime

An exported frame includes surface ID, monotonic sequence, resize generation, physical extent,
pixel format, color state, premultiplication, orientation and damage. DMA-BUF frames include modifier
and per-plane FD/offset/stride metadata. Proposed opaque-FD frames instead describe an opaque
allocation and synchronization handles (§5.4.2), never DRM planes. Memory frames include immutable
pixels, stride and an explicit release owner.

External-memory sharing and synchronization are separate concerns for DMA-BUF and opaque FDs.
Do not expose incomplete writes to a consumer or assume exporting an FD makes them safe. Initially,
wait for a bounded producer completion fence on the render side before publishing; never block
GTK's main loop. A negotiated GPU-wait bridge may replace that CPU wait only after both directions
of synchronization and lifetime are proven (§5.4.3). [P1, P2]

Use the pinned GDK texture ownership contract to keep buffers alive through consumer completion. A frame is recyclable only after producer completion **and** the consumer's release contract are satisfied. If GDK's destruction callback is used, verify its actual resource-release semantics; do not assume a callback or dropped application reference alone proves the GPU is done. Retain device ownership while any exported frame exists.

On resize, tag all work with a new generation, stop presenting old-size frames, and retire rather than prematurely destroy in-flight buffers. When dropping an unpresented frame, preserve enough damage history to produce a correct next frame; a full redraw is the safe initial policy.

Provide a bounded output pool, initially up to three buffers per surface. If all buffers are held, defer rendering/coalesce invalidations rather than allocating without bound. Reuse output targets only after release. Prefer a latest-frame mailbox over a growing presentation queue.

Start with a tested single-plane DMA-BUF or single-image opaque-FD format; negotiate others
explicitly. Unsupported modifiers, device mismatches and missing transport capabilities are normal
fallback cases, not crashes. Missing DMA-BUF support alone does not disqualify accelerated t420
interop: probe the opaque-FD GL route below. Retain visible memory-frame/readback fallback; never
label it “zero-copy.” DMA-BUF portability remains a separate open test gate. [G2, P1]

#### 5.4.1 Opaque-FD GL transport decision and evidence boundary

Add a negotiated accelerated transport for supported same-device contexts:
**Vulkan device-local image → OPAQUE_FD → GL_EXT_memory_object_fd → GdkGLTextureBuilder**.
This avoids a CPU pixel readback/upload at the Vulkan-to-GDK handoff. It is not a replacement for
Vulkan content rendering, and it is not proof of compositor zero-copy. Driver modifications are
unnecessary for the demonstrated t420 route; production integration remains proposed work.

The supplied hardware record is debug run `ds-888c65e2-db12-46b0-9914-5e3973e4fca4`:

- On **t420 only**, the NVIDIA GTX750 with driver **550.163.01** exposed
  `GL_EXT_memory_object_fd` and `GL_EXT_semaphore_fd` in an actual NVIDIA GDK X11 GL context.
  GL and Vulkan device UUIDs matched. This is not a result for another GPU, driver or display stack.
- Vulkan's RGBA8 optimal-image OPAQUE_FD query returned external-memory features `0x6`
  (exportable/importable); the opaque semaphore query returned `0x3` (exportable/importable).
  The GTX750 still lacks `VK_EXT_external_memory_dma_buf`. OPAQUE_FD is **not DMA_BUF**;
  it has no DRM plane/modifier metadata that can be inferred or passed to a DMA-BUF builder.
- Temporary standalone `at02-nvidia-opaque-gl.c`, built with
  `-std=c11 -Wall -Wextra -Werror`, exited zero twice. It allocated a dedicated 16×16 RGBA8
  DEVICE_LOCAL image allocation of 1024 bytes, memory flags `0x1`.
- Vulkan cleared the image, released queue-family ownership to `VK_QUEUE_FAMILY_EXTERNAL` in
  `GENERAL`, and signaled an exportable binary semaphore. A producer fence wait had a five-second
  bound; memory and semaphore were exported as OPAQUE_FD handles.
- GL set `GL_DEDICATED_MEMORY_OBJECT_EXT` **before** `glImportMemoryFdEXT`, then created texture
  storage with `glTexStorageMem2DEXT` and used `glImportSemaphoreFdEXT` / `glWaitSemaphoreEXT`
  with the GENERAL layout. The diagnostic used `glFinish` before `GdkGLTextureBuilder` handoff.
- A diagnostic GTK download verified 256/256 pixels, approximately BGRA `(191, 127, 64, 255)`;
  the release callback ran exactly once. There was no CPU pixel upload. The download was a
  verification readback, not the proposed presentation path.

The temporary diagnostic is not a tracked repository test or a shipped reproduction command.
It establishes one allocation/import/content/release experiment, **not** window/compositor
zero-copy, speed, slot reuse, resize, multiwindow behavior, failure correctness or production
integration. In particular, one callback does not establish GPU completion semantics.

| Content renderer | Transport to GDK | Qualification and disposition |
|---|---|---|
| Vulkan | DMA_BUF → GDK DMA-BUF texture | Keep on qualified format/modifier stacks; portability gate open |
| Vulkan | OPAQUE_FD → GL memory object → GDK GL texture | Same-device GL context; probe first; t420 integration pending |
| Vulkan | Readback → GDK memory texture | Explicit bounded fallback; report CPU transfer costs |
| Ghostty OpenGL | Native Ghostty presentation path | Separate content-renderer alternative; qualify independently |

Report three distinct choices: terminal-content renderer, frame transport, and GTK renderer.
A Vulkan-produced frame imported through GL is still Vulkan content, not the Ghostty OpenGL
backend. Rust stays offscreen; Ghostty prepared glyph/image semantics remain unchanged. GTK owns
GL contexts, share groups, texture wrapping and final presentation; no XID, native window handle
or public raw GL-context pointer enters the Rust ABI.

The current GTK application sets `GDK_DISABLE=vulkan` before initialization. Existing application
results therefore do not qualify GTK's Vulkan renderer, even when content was produced by Vulkan.
Do not remove that setting by implication here. Qualifying GTK Vulkan is separate work, and native
Wayland requires its own context/import/presentation evidence rather than extrapolation from X11.

#### 5.4.2 Capability negotiation and ABI evolution

Current contracts are `desktop/renderer/include/arxant_renderer.h` and its Zig mirror
`desktop/renderer/arxant_renderer.zig`: `AT_RENDERER_ABI_VERSION` is **1**, with DMA-BUF and memory
frame kinds only. The maintained GTK adaptation is
`desktop/patches/ghostty/0001-arxant-renderer.patch`; the materialized adapter is
`desktop/vendor/ghostty/src/apprt/gtk/class/render_surface.zig`. Neither has this GL import path.
These documentation changes do not change ABI 1 or claim an implemented transport API.

Implement an explicit opt-in capability handshake and a **distinct** transport descriptor. Use a
versioned, size-checked extension API or a new coordinated ABI version as necessary; choose exact
function names/layouts during implementation review. Do not append fields to the v1 frame in place,
reuse its DMA-BUF kind, or encode opaque allocation handles in `at_dmabuf_plane`. Old peers must
negotiate existing memory output, not reinterpret an unknown frame or assume larger storage.

The handshake must validate, rather than infer from extension strings:

1. The actual GDK context's GL API/version, required functions and extensions, selected Vulkan
   physical device UUID, GL device UUID set, and the context/share group used by GTK consumption.
   A renderer-name string is not device identity; mismatch or unverifiable identity rejects this
   route. Revalidate after context recreation and when moving between GPU-backed displays.
2. The exact Vulkan image format, tiling, usage bits, extent, samples, mip levels and OPAQUE_FD
   external-image support, including export/import compatibility and dedicated-only requirements.
   Query the production usage combination, not just the diagnostic clear-image configuration.
3. GL internal-format/tiling compatibility, memory-object allocation size and binding offset,
   dedicated-allocation flag and required texture-storage rules. Set memory-object parameters
   before import makes them immutable. Validate limits and arithmetic before allocation/import;
   do not substitute DRM pitch/plane interpretations for opaque storage.
4. Exportable/importable binary-semaphore compatibility in both required directions, queue/layout
   transfer semantics and a demonstrable GTK consumer-completion mechanism. Extension presence
   alone does not prove that GTK's actual sampling commands are covered by the synchronization.
5. An actual small import/render probe in the target context with asymmetric pixels: RGBA/BGRA
   swizzles, orientation, premultiplied alpha, linear/sRGB interpretation and color state.
   Validate glyph/image output subsequently; the single-color diagnostic cannot prove orientation.

The proposed descriptor needs surface/slot identity, sequence and resize generation, physical
extent/scale, Vulkan format and compatible GL format, tiling, samples/mips, alpha/color/orientation,
damage, device UUID, allocation size, binding offset, dedicated flag, memory FD, producer sync
handle/type/layout and lease identity. Define consumer-completion reporting in the same negotiated
contract, including ownership, thread, cancellation and exactly-once release rules. All metadata
must be bounded and size/version checked; no GL object names or context pointers are portable
cross-process/device identities. Keep GL objects and context ownership inside the GTK adapter.

Memory and semaphore FDs are separate owned capabilities. On successful GL import, ownership of
that FD transfers to GL: invalidate the local FD immediately and never close it again. On failed
import, close the still-owned FD once; after a later failure, delete already imported GL objects
on their owning context and close only remaining unconsumed FDs. Track each transfer separately,
including memory-success/semaphore-failure and builder-failure cases. Release the frame lease
exactly once on every path, but only after any submitted GPU use is safely retired. Never equate
closing an exported FD with permission to destroy its Vulkan allocation.

#### 5.4.3 Bounded slots, bidirectional synchronization and teardown

Allocate slots lazily, with **up to three per surface** and the existing **64 MiB pixel-frame
limit** retained. The pixel cap is not an allocation-size promise: account actual driver allocation
sizes, host staging/readback memory, retained old generations and shared device resources against
explicit budgets. Do not eagerly triple both exportable images and readback buffers. Create memory
fallback staging only when needed and within budget; allocation failure leaves old valid frames
and leases intact. Coalesce invalidations at saturation instead of adding a fourth live slot.

Retain reusable exportable VkImages, VkDeviceMemory and device ownership per slot. GTK-side GL
imports may be cached only while their context/share group, device and generation remain valid.
A lease must own lifetime-safe shared state, never a raw renderer pointer which GTK calls after
renderer teardown. Release callbacks enqueue generation-tagged retirement work to an owner that
outlives them; they do not directly destroy renderer handles from the GTK thread.

Required slot state sequence, with error/quarantine branches at every submitted-work state:

```text
FREE → VK_RECORDING → VK_SUBMITTED → PRODUCER_READY → EXPORTED
     → GL_WAIT_QUEUED → GDK_LEASED → CONSUMER_RETIRING
     → CONSUMER_GPU_DONE + LEASE_RELEASED → VK_REACQUIRED → FREE
```

- Producer → consumer: record appropriate access masks/stages and release Vulkan queue ownership
  to EXTERNAL with an agreed layout (GENERAL for the initial route). Signal the exportable binary
  semaphore after writes; GL queues the matching wait and layout declaration before sampling.
  If a producer CPU fence wait is retained for initial correctness, it is bounded on the renderer
  worker, never GTK. Timeout means pending/unknown completion, not a reusable or failed-safe slot.
- Consumer → producer: establish completion of **all GTK/GSK sampling**, not merely the import
  context's earlier commands. Queue an appropriate consumer semaphore signal/fence after last GPU
  use, flush as required, and make Vulkan wait before acquiring ownership/layout for the next write.
  A fence inserted before GTK sampling is insufficient. Use a negotiated reverse external semaphore
  where valid, or a proven context-correct completion bridge with bounded nonblocking observation.
- Specify one signal/wait consumption cycle for each binary semaphore, including reset/reuse and
  dropped-frame paths; never re-signal an outstanding binary payload. Do not confuse an opaque
  semaphore FD with a sync-file fence FD. Lease release and consumer GPU completion are separate
  predicates; neither alone permits slot reuse.
- GTK context operations execute on the GTK-owned context thread, with the correct context current.
  Release notifications may arrive elsewhere: marshal GL deletion and completion handling safely.
  No infinite GTK CPU waits, `glFinish` or `vkDeviceWaitIdle` in the production hot path. The
  diagnostic's synchronous sequence is evidence, not a production scheduling design.
- Resize retires old generations while new slots fit the total budget; stale callbacks identify
  their original generation and cannot free a new slot at the same index. Dropped mailbox frames
  still complete producer work, resolve any sync obligations and release exactly once. Carry damage
  forward or request a full redraw. Hidden surfaces stop submissions without abandoning leases.
- Teardown stops submissions, detaches widgets/mailboxes, resolves retained leases and drains or
  quarantines GPU work before releasing images, memory and device ownership. A closing window must
  not free a device still retained by another window or callback. Bound shutdown attempts and
  report unresolved retirement instead of freeing resources known to be in use.

**AT05 remains a prerequisite:** the known failed-Vulkan-wait resource-lifetime issue needs a
verified fix before this path can be accepted. A failed/timed-out wait must not partially free
potentially in-flight command/image/memory resources or be masked as device loss. Actual
`AT_DEVICE_LOST` and timeout/error outcomes need distinct recovery evidence. This plan does not
assert that the issue is fixed by adding external memory or that the successful probe exercised it.

If a genuine last-consumer GPU completion bridge cannot be proven for the pinned GTK stack, do
not enable reusable opaque slots. Keep the route unqualified and use the tested memory/native
OpenGL alternative; a callback-only implementation is not an acceptable optimization.

#### 5.4.4 Failure policy and exact transport diagnostics

| Event | Required response |
|---|---|
| Missing extension, entry point or UUID match | Reject opaque route before sessions; record exact reason |
| Unsupported format/usage/dedicated constraint | Try another explicitly qualified transport; no guessing |
| Import or builder failure | Unwind each FD/object/lease once; retain pending GPU resources safely |
| Three occupied slots or memory pressure | Coalesce/defer; bounded fallback only if it fits the budget |
| Producer/consumer delay or timeout | Keep slot pending/quarantined; do not block GTK or recycle it |
| Real device/context loss | Stop affected submissions; bounded recovery; preserve PTYs and sessions |
| Resize or share-group change | Retire old generation; renegotiate/reprobe before new imports |
| Consumer closes or mailbox drops a frame | Resolve GPU obligations and lease independently; carry damage |
| No qualified accelerated transport | Report memory readback, or select native Ghostty OpenGL by policy |

Distinguish content-backend selection from transport fallback: Vulkan may remain active with memory
output. Honor explicit Vulkan/no-fallback policy rather than silently changing content renderer.
Avoid retry loops that thrash allocation or context creation. Report attempted and selected route,
exact capability/probe failure, format/usage, device identities, GTK renderer/context, generation,
slot counts, retained bytes and CPU transfer counters without dumping terminal pixels. Renderer
recovery must never restart PTYs, shell commands or ARXANT model turns.

#### 5.4.5 Staged deliverables and acceptance checklist

All items below are **open**, with owners by component rather than an implied assignment or date.
They refine D2/D3; none completes the DMA-BUF portability or accepted-executable identity gates.
The follow-on [GPU interoperability bridge plan](terminal-gpu-interop-bridge-plan.md) decomposes
these stages into component contracts, owner handoffs, an execution DAG and conditional extraction.

- [ ] **Hardware-test owner — tracked diagnostic.** Promote the temporary experiment into a bounded,
  reviewed hardware test with source provenance, exact device/driver/context metadata and failure
  cleanup. Preserve the supplied run as historical evidence, not an executable test artifact.
- [ ] **ABI owner — negotiation.** After descriptor/ownership review, add the size/version-checked
  handshake and distinct transport API, C/Rust/Zig layout tests and old-peer memory fallback.
  No renderer branch may emit an opaque frame before the consumer explicitly accepts it.
- [ ] **Rust renderer owner — slots and synchronization.** After AT05 lifetime repair and ABI tests,
  implement lazy exportable allocations, external ownership transitions, producer completion and
  reverse completion/reacquisition. Verify retained device ownership and budget enforcement.
- [ ] **Zig/GTK owner — import and retirement.** After context probing and the handshake, import
  memory/semaphores, construct GDK GL textures and prove last-consumer GPU completion. Exercise
  exactly-once FD/release behavior and owner-thread deletion before enabling slot reuse.
- [ ] **Integration owner — bounded mailbox.** Join producer and GTK lifecycle with generation-safe
  leases, saturation/coalescing, damage, resize, hidden-window and teardown behavior. Keep memory
  fallback and native Ghostty OpenGL independently testable; preserve prepared drawing semantics.
- [ ] **Validation owner — failure/performance qualification.** After integration, run the matrix
  below and §15, record failures/skips and compare warmed baselines. Enable automatic selection
  only for qualified context/device/driver combinations; keep other stacks on explicit fallback.

Required automated coverage includes malformed sizes/versions, unknown kinds, old ABI peers,
overflowing extents/offsets and incompatible capability combinations. Test GL FD import success,
first/second import failure, builder failure, exactly-once closes/releases, retained leases across
resize/teardown, three-slot saturation and stale callbacks arriving after a slot index is reused.
Include dropped frames, FD/RAM/VRAM leak checks, producer and consumer delay/timeout/loss, and
failure after submission but before publication. Mock tests establish state-machine behavior only.

The optional hardware lane must explicitly skip with a capability reason when the real stack is
absent; software rendering is not a substitute pass. Exercise same/different GPU contexts, context
recreation, hidden/minimized windows, multiwindow sharing, fractional DPI and monitor changes.
Verify light/dark glyph and image content in an actual X11 window identified by its XID in the test
harness, never in the renderer ABI. Keep DMA-BUF portability tests open on a capable stack and
qualify native Wayland separately. Run focused tests, applicable sanitizers and the full available
build/test/lint suite after code edits; this documentation-only change needs no application build.

Performance evidence must separate CPU readbacks and uploads (counts and bytes/frame), GPU copies,
allocations/frame, retained host/device bytes, queue age and input-to-present latency. Report
p50/p95/p99/max with repeated runs against warmed, comparable pinned Ghostty OpenGL and Vulkan
memory-transport baselines. Use the same dimensions, font, scale, theme, workload and compositor;
record driver and GTK renderer. Absence of CPU transfers here proves neither compositor
zero-copy nor a speedup. Diagnostic downloads must be excluded from production timing and counted
explicitly when used for correctness checks.

#### 5.4.6 Compatibility, migration and driver contingency

This revision changes documentation only: no session/config/storage migration, ABI bump, driver
change or runtime route is performed. Future ABI work requires a coordinated Rust/C/Zig rebuild
using the existing `scripts/build_terminal.sh build` entry point after its documented dependencies
are prepared. Today that script deliberately rejects a Ghostty-only build as an accepted ARXANT
terminal: GTK frame handoff and executable identity remain unverified. Its nonzero rejection is
not a successful release build, and this plan neither bypasses nor completes that separate gate.

Do not modify drivers to obtain the demonstrated route. Driver work is a last contingency only
if required qualified transports cannot be achieved through supported APIs. Adding DMA-BUF support
would require real userspace Vulkan image/format semantics, kernel allocation/export support and
synchronization correctness, not advertising or spoofing an extension bit. NVIDIA open kernel
modules support Turing and newer, not this Maxwell GTX750; switching to them is not a GTX750 fix.
No driver install, switch, firmware flash or kernel modification is authorized by this plan.

Normative API references:

- GDK GL texture builder: https://docs.gtk.org/gdk4/class.GLTextureBuilder.html
- Khronos memory-object and semaphore specification (including parameter ordering):
  https://registry.khronos.org/OpenGL/extensions/EXT/EXT_external_objects.txt
- Khronos memory-object FD and semaphore FD specification:
  https://registry.khronos.org/OpenGL/extensions/EXT/EXT_external_objects_fd.txt
- Vulkan external memory and synchronization model: [P2].

### 5.5 OpenGL, startup selection and failure

Implement an application-level renderer selection with concrete Vulkan and OpenGL implementations and a common surface/frame contract. Keep the hot draw path in the concrete implementation; do not introduce a general-purpose GPU abstraction framework.

Proposed configuration: `renderer = auto | vulkan | opengl`. `auto` probes the Vulkan content
backend and qualified DMA-BUF or opaque-FD GL transports, with explicit memory-transport policy;
it selects native Ghostty OpenGL if the Vulkan configuration is unusable, recording the reason.
Do this before managed ARXANT sessions start. Transport fallback to memory is not content-backend
fallback to OpenGL. Explicit `vulkan` fails clearly if unusable unless an explicit backend-fallback
option is enabled. Report content renderer, transport and GTK renderer separately (§5.4.4); never
claim the requested backend is active when it is not.

Initial support requires startup selection, not seamless arbitrary live switching. Renderer-only device-loss recovery must preserve PTYs and conversation ownership; enter a visible degraded state and attempt one bounded, documented recovery path. Never re-execute shell commands or model turns to recreate the screen. A process crash or GPU driver hang is not contained merely by using a rendering thread: do not promise survival of all failures.

Ghostty currently selects its renderer at compile time, so implementing this selector and decoupling presentation orientation are real tasks. Its GTK code currently derives the vertical flip from a renderer property; use per-frame orientation or an equivalent correctly dispatched property when multiple backends coexist. [G2, G3]

A true CPU renderer is a later backend. Rio's CPU path and Mesa software OpenGL can be evaluated separately, but neither should be advertised as a qualified CPU-only Ghostty configuration before end-to-end testing. GTK's own rendering path and the terminal-content renderer must be reported separately.

### 5.6 Scheduling and resource budgets

Draw on invalidation. Stop rasterizing fully hidden tabs, while continuing to process their PTY data and maintain bounded terminal state. Throttle status updates and image animation appropriately. Coalesce repeated resize and output invalidations. Keep input handling and GTK interactions responsive under output floods.

Avoid an unconditional timer/polling loop. Do not copy Rio's swapchain present-mode code into the offscreen integration: GTK now controls final presentation. Measure queue depth, frame age, redraw causes and copy bytes. Cache resources under explicit RAM/VRAM limits and evict deterministically. Budget settings belong in diagnostics and tests, not hidden hardcoded “infinite” buffers.

## 6. X11 first, Wayland without a renderer rewrite

### X11 release gate

Qualify native X11 on the actual host, including compositor enabled/disabled where supported. Test tabs/splits, fullscreen, clipboard and PRIMARY selection, keyboard mappings, input methods, drag-and-drop, resize storms, mixed-DPI monitors and suspend/resume. Do not identify the environment solely by `DISPLAY`, since it can coexist with Wayland.

Allow an explicit display-backend selection before GTK initialization. A running instance with a different requested display backend must not silently absorb the launch. Keep X11-specific window-management conveniences in the application layer, outside rendering and ARXANT's host protocol.

### Wayland preparation required now

Keep GTK's Wayland build path available. Avoid XID-based identity, XTest-based input automation, global-coordinate assumptions, raw X11 clipboard calls in shared code, and absolute-window-placement requirements. Pane/window IDs are internal IDs, not display-server handles.

Carry logical size, physical size and fractional scale as separate values. Use GTK for clipboard, drag-and-drop, input methods, cursors and activation. Use internal application actions for pane operations rather than desktop input injection. Persist split ratios and logical geometry, not physical pixel coordinates alone.

### Native Wayland release gate later

Test a real native Wayland session—not only XWayland—on KDE and one additional compositor. Cover fractional scaling, monitor transitions, keyboard repeat, IME preedit/commit, clipboard/drag-and-drop, activation tokens, decorations, suspend and graphics-buffer imports. Exact top-level window positions are not a cross-compositor recovery guarantee; restore internal layout and request sensible window sizing.

The offscreen renderer and ARXANT protocol must remain unchanged except for capability negotiation and bug fixes. Wayland support is not an excuse to fork a second session/control architecture.

## 7. ARXANT migration: port, retain, remove

Treat this as replacement work, not an additional permanent WezTerm/Contour subsystem.

| Existing inspected location or behavior | Decision | Replacement / preservation rule |
|---|---|---|
| `src/terminal/wezterm.c`, `wezterm.h` | Port then remove vendor-specific production module | `src/terminal/host_status.{c,h}` for semantic working/waiting/idle/error events; optional standard OSC fallback outside native host |
| `src/terminal/fork_launch.c`, `fork_launch.h` | Refactor in place | Host-aware exact-session launch, no compulsory `wezterm` executable; explicit launch receipts and uncertain state |
| `src/tools/wezterm_tool.c`, companion header | Port then remove active vendor-specific tool | `src/tools/terminal_host.{c,h}`, with real labels, no-focus, structured results, scoped permissions and events |
| Tool schemas, registry, caller includes and config in current source | Port all call sites | Advertise capabilities actually negotiated; retire WezTerm-only configuration without silently widening permissions |
| `scripts/terminal_restore.py` | Retain and extend | Add native host adapter and migration support; keep manifest validation, exact UUID resolution and locking |
| `scripts/wezterm_restore.lua` | Retire after migration gate | No Lua requirement in native terminal; retain only during transition or as explicitly retained legacy source, not loaded by the new host |
| `tests/test_wezterm.c`, `tests/test_tool_wezterm.c` | Port assertions before deletion | Host-neutral status/control tests plus new native integration tests; preserve security and failure cases |
| `tests/test_terminal_restore.py` | Retain and extend | Native adapter, old-manifest migration, corrupt/missing/foreign-host cases, once-per-boot behavior |
| `docs/wezterm.md`, README, current help/tool reference | Replace active instructions | `docs/terminal-host.md`, migration notes and native examples; generated references updated through actual repository tooling |
| `meson.build`, `tests/meson.build`, Makefile comments | Update | Remove obsolete production objects and registrations; optional desktop build must not make ordinary CLI builds require graphics toolchains |
| Contour-specific dependencies, launchers, env detection, build hooks, extensions and live documentation found locally | Remove after classifying and porting useful behavior | Preserve command lifecycle, pane grouping and status concepts where useful; do not resurrect the Contour daemon/API |
| Historical Contour/WezTerm changelog entries | Retain | They document history and are not active dependencies |
| User-owned installed WezTerm/Contour configurations | Leave untouched | Inventory and provide explicit migration/retirement instructions; no unsolicited deletion or default-terminal change |
| Existing independent XFCE restoration adapter | Preserve unless separately retired | Do not remove unrelated working support merely to simplify this frontend |

Before editing, produce a local tracked-and-untracked inventory covering source, scripts, tests, build metadata, tool registries, documentation, desktop entries and configuration examples. Classify each match as active, transitional compatibility, historical, or user-owned. A `git grep` of tracked files alone is not a complete inventory of local work.

The final native release has no operational dependency on WezTerm or Contour. Compatibility aliases may remain for reading old config/transcripts, but must not invoke retired executables or expose a duplicate model tool. Historical records are never rewritten to pretend the old integration did not exist.

Legacy `wezterm.control` or `HAX_WEZTERM_CONTROL` settings must not automatically grant the new host cross-pane privileges. Report deprecated configuration and require an explicit native authorization mapping. Plain ARXANT operation outside the native host remains fully functional.

## 8. Minimal terminal-host control protocol

Reuse ARXANT's existing process-spawn, JSON, cancellation and authorization helpers. Add a small native host client; do not add a generic RPC framework, new background daemon or cloud dependency.

### Transport and identity

Use a Unix-domain socket in an instance-specific private directory beneath `$XDG_RUNTIME_DIR/arxant-terminal/`. Directory mode is 0700; control socket and sensitive state are owner-only. Reject unsafe ownership and symlink substitutions. No TCP listener by default or as an accidental side effect.

Authenticate the local peer and bind requests to the terminal instance, session and granted pane scope. Prefer a dedicated inherited control channel for an ARXANT child, with descriptors closed on exec for unrelated descendants after attachment. A socket path or `TERM_PROGRAM` value is discovery information, not authorization. Never forward authority through SSH, tmux or environment copying by default.

Same-UID authentication and capability scoping prevent accidental/cross-session misuse; they are not a sandbox against arbitrary hostile code already running as that UID. Do not claim otherwise. Keep session-scoped decisions in the host, not only in an agent's client-side array of created IDs.

Use random instance IDs, opaque pane/tab/window IDs and a generation. Do not reuse a numeric pane ID across instance restarts as though it identified the same resource. A forked ARXANT session obtains its own attachment and grants.

### Wire format and operations

Use bounded length-prefixed JSON with explicit protocol version, request ID, operation, target identity and arguments. Reject duplicate keys, invalid types, oversized frames and unknown required semantics. Serialize with a JSON library, not string interpolation.

Core operations:

| Operation | Required behavior |
|---|---|
| `hello` / `capabilities` | Return supported version, operations, scope, limits and active host/backend identity |
| `create_tab`, `create_split`, `create_window` | Explicit executable argv, cwd, title and focus policy; return validated resource and launch identities |
| `list`, `focus`, `rename`, `resize_split`, `close` | Scope enforcement, stale-generation rejection, meaningful result/error |
| `send_input` | Text/input delivery with explicit paste/Enter behavior; never implies execution completion |
| `capture` | Explicit screen/scrollback/command scope, bounded bytes, truncation and continuation metadata |
| `subscribe`, `wait_event` | Sequenced events, bounded queues, deadlines/cancellation and overflow/resync indication |
| `set_status` | Validated semantic ARXANT status, separate from arbitrary terminal title text |
| `get_launch_result` | Reconcile an uncertain request by request/launch identity without spawning a duplicate |

A request frame is capped at 1 MiB initially. Normal capture responses are capped at 64 KiB and must indicate truncation; retrieve additional content through bounded continuation or an explicitly requested artifact. Large images do not travel through the control JSON protocol. Use the terminal graphics path or a separately bounded attachment mechanism.

New-tab/split launch uses executable plus argv. An explicit shell-command operation may use the existing tool governor and a clearly identified shell, but a text label or path is never interpolated into a shell command. Resolve the ARXANT executable to a verified absolute path and preserve the existing session UUID launch contract.

### Permission and event semantics

Default agent permissions cover its own attached session and panes it creates. Reading, typing into or closing unrelated panes requires explicit operator authorization. Destructive close with a running process gets a confirmation policy; an agent cannot obtain it by printing an escape sequence.

Events distinguish `pane.created`, `process.started`, `process.exited`, `session.attached`, `session.idle`, `session.waiting`, `command.started`, `command.finished`, `surface.degraded` and `pane.closed`. Include timestamps and sequence numbers. Command markers emitted by a shell are labeled shell-reported metadata; they are not independently trusted execution receipts. For authoritative job outcomes, use tracked child exit status or ARXANT's execution broker, not a prompt regex or a quiet screen.

OSC status/progress compatibility may paint a badge, but untrusted PTY output cannot authorize control requests or impersonate an authenticated session attachment. Scope events to the relevant pane, handle slow subscribers with bounded queues, and require resync after overflow.

## 9. `/fork`: independent conversations, exact launch

Preserve the existing distinction: bare `/fork` creates and launches an independent child; `/fork --pick` and `/fork n` retain their documented in-place branch behavior. [A2]

The runtime takes a consistent snapshot at a defined session boundary, writes a new durable UUID and explicit parent reference, and launches that exact child UUID. The two sessions diverge immediately. Do not duplicate in-flight tool execution, automatically resubmit a model request, or copy mutable ownership locks. Do not confuse a copied conversation with a cloned PTY process.

Inside the native terminal, launch a sibling tab in the originating window by default. A later explicit option may choose a split or new window. Outside a supported host, launch an explicitly configured `arxant-terminal` instance; if unavailable, retain the saved child and print the exact resume command. No hidden WezTerm fallback.

Track the following separate outcomes:

1. Snapshot saved.
2. Launch accepted/resource created.
3. Child process started.
4. Exact session attached and ready.

A timeout after submission is `unknown`, not `failed` and not confirmed success. Query the original request ID; do not retry a create operation blindly. Preserve the snapshot and provide an exact resume path. If the host restarts and cannot establish the prior outcome, require reconciliation rather than claiming exactly-once execution across the crash.

Only the ARXANT runtime may assert that it attached the exact UUID after obtaining its ownership lock. Terminal titles, nonempty CLI output and window existence do not prove attachment. Parent and child need separate writers, cancellation state and terminal grants.

## 10. Managed recovery and layout persistence

Extend existing recovery rather than building a second launcher/state authority. Preserve owner-only files, nonsymlink validation, atomic write/fsync, host identity, generation checks, exact locator/UUID verification, exclusive session ownership, explicit enrollment and no automatic same-boot retry of failed launch claims. Keep current `hax` state paths unless an explicit state migration is separately designed. [A2, A7]

Separate two concerns:

- **Conversation recovery:** ARXANT's existing store/manifests identify what may be resumed.
- **Visual layout:** the terminal records windows, ordered tabs, split trees, proportions and references to enrolled sessions.

Version a new layout schema. Initially import old managed unsplit-tab arrangements without inventing missing split metadata. Native layouts may record split trees after that path is tested. Use one recovery owner; do not simultaneously ask the desktop session manager and the terminal adapter to relaunch the same managed sessions.

Migration is explicit, makes a private backup, validates all referenced sessions, and is reversible. Do not infer identity from a title, cwd alone or “most recent” history. A missing or pruned session produces a clear error/placeholder, not a replacement conversation. A corrupt layout must not modify valid session files.

Restore enrolled ARXANT sessions and explicitly opted-in shell launch descriptions. Never replay arbitrary shell history or rerun the last command automatically. Plain shell process survival after a terminal crash/reboot is not promised. Closed/finished/detached sessions follow their existing dispositions. Recovery remains local; remote locations and credentials are not silently reconnected.

## 11. Quality-of-life requirements

### First-release requirements

**Mouse-friendly organization.** Visible new-tab and split controls; right-click menu; drag tabs to reorder or detach; resize and rearrange splits; pane zoom; tab rename/pin; preserve focus when a background agent opens a pane. Reuse Ghostty controls where they already work. Do not build a second layout system for the same windows.

**Useful ARXANT state.** Compact, optional working/waiting/idle/error indicators with unread output, attention on operator input, and per-session labels. Do not steal focus when a task finishes. Notification content is minimal and does not leak prompts or output to desktop notification history.

**Reliable drag-and-drop and paste.** Files dropped onto ARXANT become reviewed attachments through its existing attachment path where supported; a plain shell receives safely escaped paths through paste protection, never automatic Enter. Handle spaces, quotes, leading dashes, newlines and control characters. Use real MIME types and bounded decode. Show a clear confirmation when a drop would add file contents to a model request; rendering a local preview is not consent to upload.

**Find and navigate.** Search current scrollback; previous/next prompt or command when integration metadata exists; copy command, output or selection; click links with scheme checks. Unknown command boundaries must be labeled as unavailable, not guessed from prompt styling. Preserve ordinary terminal selection and keyboard habits.

**Small settings interface.** Native controls for font/size, theme, padding, opacity, cursor, keybindings, scrollback budget, renderer preference and status indicators. Back it with one config representation and validation; preview changes live where safe, mark restart-required options, preserve unknown/commented settings, and provide undo/revert. Do not add a second configuration database.

**Practical diagnostics.** A `doctor` view/command reports display backend, content renderer, GTK
renderer, driver/device UUIDs, Vulkan/GL probe outcome, DMA-BUF versus opaque-FD GL versus memory
transport, exact fallback reason, queue/slot/resource counts, retained host/device bytes, CPU
readback/upload counters, effective scale and relevant versions. Export is opt-in and redacted;
no prompts, terminal transcript, tokens or environment dump by default.

**Responsive defaults.** No wallpaper video, blur, decorative shaders or continuous animations by default. Background tabs stop drawing. New output does not pull a deliberately scrolled-back viewport to the bottom; show an unobtrusive jump-to-live indicator.

### Report-derived visual direction (desktop chrome only)

Use the SWORD Reports palette as a reference for the optional GTK desktop chrome, not as terminal
content or packaged artwork. The default analytical appearance is **report-red**: near-black
`#000000`/`#0A0A0A` chrome, `#111111`/`#1A1A1A` cards and `#CC0000`/`#FF2222` focus accents.
Offer **report-steel** as a selectable alternate: `#05080C`/`#0A0F15` chrome, `#111820`
panels, `#4C8FCC` focus and muted amber for branch/attention cues. Neither theme changes status.

Error and destructive states remain semantic red in both themes, independent of report-red focus.
Red focus is not an error: distinguish focus, selection and status with labels, shapes or icons,
not hue alone. Blue focus in steel must not masquerade as informational status, and amber
branch/attention must never be the sole encoding.

Theme the GTK controls and panels independently of terminal cell content. Offer a solid terminal
background matching the chrome only by opt-in; keep user-configured ANSI foreground/background,
color-space handling and text shaping intact. Theme changes use the existing settings representation
and support preview and undo/revert. The independent CLI and SSH experience is unaffected. No
wallpaper or animation is enabled by default.

The [eight themed previews](terminal-themed-previews/README.md) across four add-on package mockups
are synthetic direction references only, not feature acceptance or screenshots of an implemented
terminal. Preserve the packaged mockups, their `PREVIEW.png` copies and declared screenshot hashes;
do not rewrite original architecture milestones, versions or hash declarations. The
[visual-asset brief](terminal-visual-assets.md) separately governs any optional production art.

Design acceptance at D3 checks legible contrast and focus/selection and semantic-state parity across
Vulkan and OpenGL without altering terminal content or shaping. At D5, exercise both themes in
settings with undo/revert, 1×/2×/fractional scaling, high-contrast and reduced-motion modes, and
keyboard focus and selection. Qualify X11 first; retain equivalent visual behavior for native
Wayland qualification at D7. D6 keeps the packaged references and their hashes unchanged; preview
art alone proves no implemented feature, live accessibility result or GPU performance claim.

### Subsequent, bounded enhancements

Add command-output folding using reliable markers, saved named layouts, a native task summary panel driven by ARXANT metadata, and an attachment tray with local previews. Use existing ARXANT task state rather than creating a second agent scheduler. PDF/diagram previews should use a bounded local helper when needed; do not resurrect a remote Mermaid endpoint or introduce an embedded browser merely for previews.

Terminal image support does not itself make ARXANT emit images. Audit the retired Contour/Mermaid/image-output glue before adding a bounded, capability-negotiated producer path. Keep this separate from clipboard-image input and from model uploads; preserve text-only behavior in unsupported hosts.

Reopening a closed tab must obey session disposition and execution rules, not blindly rerun a command. Custom shader effects and more media types are optional later features with explicit renderer support; they do not gate the first release.

## 12. Security and robustness gates

Treat all PTY output as untrusted, including local build output, repository filenames, SSH output, terminal titles and image escape sequences. Preserve Ghostty's current validation paths and include regression cases for large/malformed images, temporary-file references, crafted hyperlinks, paste carriage returns and tmux/control sequences. Do not base this fork on the older Vulkan prototype at the cost of losing newer fixes. [G4]

Apply bounded dimensions, decoded-byte budgets, placement counts, frame counts, decompression limits and allocation limits to images. Drop malformed data safely without killing all terminal windows. File-based image reads must follow the host's established restrictions; a terminal escape is not authorization for arbitrary filesystem access.

Protect both clipboard directions. Terminal-output requests to read clipboard data are denied or explicitly approved; writes obey the user's policy. Distinguish CLIPBOARD and PRIMARY selection on X11. Drag-and-drop uses the same control-character safeguards as paste. URI activation follows an allowlist/confirmation policy; do not dispatch arbitrary application schemes silently.

Disable broadcast input by default. Never make a visual selection, pane title, environment variable, image filename or shell marker into a capability. Scrub control FDs and tokens from unrelated child processes and diagnostic exports. Keep model/provider credentials out of frontend state and launch argv.

Use cache directories with safe permissions, size limits and atomic writes. Validate cache identity against device/driver/shader versions and treat corrupt caches as discardable. Do not write logs or caches into arbitrary shell working directories. Graceful degradation must not fabricate a successful build, command execution, launch or session recovery.

## 13. Repository and build arrangement

Suggested new paths are proposals; existing paths below were inspected where referenced in section 7.

```text
ARXANT/
  docs/design/ARXANT_TERMINAL_LINUX_SPEC.md
  docs/terminal-host.md
  docs/terminal-migration.md
  desktop/
    upstream.lock.json
    README.md
    ghostty/                 # pinned Linux-maintained source, provenance retained
    sugarloaf/               # pinned rendering subset + Linux offscreen modifications
    renderer-ffi/            # narrow Rust/C ABI, not a second terminal engine
    tests/                   # renderer, presentation and real-desktop acceptance
    packaging/
  src/terminal/
    host.c, host.h           # bounded native-host client and capability negotiation
    host_status.c, host_status.h
    fork_launch.c, fork_launch.h
  src/tools/
    terminal_host.c, terminal_host.h
  scripts/
    build_terminal.sh        # proposed optional desktop build entry point
    terminal_restore.py      # extend existing file, not a parallel recovery system
  tests/
    test_terminal_host.c
    test_terminal_host_status.c
    test_terminal_host_fork.c
    test_terminal_restore.py  # extend existing test suite
```

Keep native CLI build/install independent of Zig, Rust, GTK and Vulkan. Add an explicit desktop build target/script. Use the upstream build systems rather than reimplementing Ghostty's complete build in Meson. Lock source commits, Rust dependencies, Zig/compiler versions and required system-library versions; record license/provenance information for retained code.

Do not make ordinary builds fetch arbitrary floating dependencies. Provide an explicit dependency preparation step and support offline rebuilds after materialization. Inspect each upstream tree's actual toolchain requirements; an individual GDK API's “since” version is not proof that the entire Ghostty application builds on that GTK release.

Install a separate executable, desktop entry, application ID and config/state namespace. Do not overwrite `ghostty`, change the user's default terminal, rewrite shell profiles, or add autostart without an explicit install/migration choice. Keep ARXANT session storage independent of the terminal's UI config. Uninstall removes only files owned by the component, not session history or user configs by default.

No GitHub Actions, CI pipeline, new hosted service or external repository creation is part of this specification. Local builds and tests provide the first qualification record.

## 14. Implementation phases and deliverables

| Phase | Work | Exit gate |
|---|---|---|
| D0 — Discovery and baseline | Inspect local checkout/dirty state, actual dependencies, host/GPU; inventory WezTerm/Contour and caller contracts; save current test and performance baseline | Reproducible source pins and migration map; no accidental loss of local work |
| D1 — Linux-only source/build | Pin Ghostty/Rio; extract minimal renderer dependency graph; remove Apple build paths; optional desktop build works separately | Native CLI unaffected; Linux desktop builds without Apple SDK/frameworks or Rio terminal parser |
| D2 — Offscreen Vulkan proof | Memory output; qualified DMA-BUF or opaque-FD GL transport (§5.4) | Actual GTK/X11 glyph/image frames; bidirectional sync/lifetime tests; all gates remain open |
| D3 — Ghostty renderer integration | Preserve shaping and terminal/image semantics; implement actual Vulkan/OpenGL selection; scheduling/resource limits | Feature parity corpus, no blocking UI waits, startup fallback, resize/tab/multiwindow endurance |
| D4 — ARXANT host/control port | Port status, pane operations, argv launch, permissions, exact `/fork`, event semantics and capture | Native control tests and real child-attachment tests pass; no compulsory WezTerm |
| D5 — Recovery and QoL | Extend existing recovery, migrate managed tabs, add native layouts, drag/drop, visible settings and diagnostics | Real reboot/login qualification; session identities and parent/child isolation correct |
| D6 — Cutover and cleanup | Remove migrated active WezTerm/Contour production code, update generated docs/tests, package opt-in desktop install | No undeclared legacy runtime dependency; CLI regression suite and uninstall/rollback tests pass |
| D7 — Native Wayland qualification | Exercise existing display-neutral architecture, activation/IME/scaling/presentation behavior | Real native Wayland acceptance on two compositors; no renderer/session rewrite |

Keep each phase runnable and reviewable. Do not combine rendering correctness, data migration and destructive legacy cleanup into one untestable change. A failed phase retains the previous working binary and state; it is not a reason to invent fallback success.

## 15. Validation and acceptance

### 15.1 Existing repository validation

At the inspected commit, the real entry points are `scripts/check.sh build`, `scripts/check.sh test`, `scripts/check.sh lint`, or the Makefile's `all`, `tests`, and `lint` targets. Do not blindly use stale `make build`, `make test` or `make check` instructions from other documentation. Check the current checkout before executing. The existing installer also invokes unrelated dependency/principal setup, so it is not an appropriate “harmless smoke test.” [A9, A10]

Run baseline tests before edits and relevant focused tests during development. Finish the complete available build/test/lint checks. Record baseline failures separately; do not hide them or claim a clean run from mocks. Preserve the dirty diff and inspect changes from generated-document tools. Use repository-defined tooling, not a blanket formatter that rewrites unrelated files.

### 15.2 Required acceptance matrix

| Area | Required cases |
|---|---|
| Build isolation | CLI without desktop dependencies; desktop without Apple tools; pinned offline rebuild after dependency preparation; source/provenance audit |
| Rendering | ASCII, Unicode, CJK, combining marks, ligatures, fallback fonts, emoji/color glyphs, underline/cursors, reverse video, selection/search, wide/zero-width glyph boundaries |
| Images | Static and animated Kitty images, relative placements, scrolling regions, deletion/replacement, clipping/z-order, malformed/oversized payloads and file-reference restrictions |
| Presentation | DMA-BUF modifier acceptance/rejection; opaque-FD GL negotiation/import; memory fallback; §5.4.5 lifecycle and actual-window matrix |
| GPU failures | Vulkan unavailable, bad device override, external-memory unavailable, allocation pressure, device-loss path, forced OpenGL, corrupted cache, renderer startup failure before sessions launch |
| X11 | Actual native X11 session, input/IME, clipboard and PRIMARY, drag/drop, split/tab manipulation, multi-monitor DPI, suspend/resume, window close/reopen |
| Control | Version negotiation, duplicate JSON keys, malformed IDs, stale instance generations, unauthorized foreign panes, cancellation, deadlines, bounded capture, event overflow and resync |
| Launch | Empty/malformed response, nonzero exit with stdout, timeout after successful creation, lost ACK, no duplicate launch on retry, child exits before attachment, exact UUID ready receipt |
| Fork | Parent unaffected, separate UUIDs/writers, no in-flight tool replay, child-history divergence, no implicit mutable-memory/session aliasing, durable child snapshot after launch failure |
| Recovery | Old managed tabs, native split layouts, two simultaneous launchers, same-boot claims, active writer, missing cwd/history, pruned session, corrupt/symlink manifest, foreign host, reboot/login |
| QoL | Background split really preserves focus; labels persist; file names with quotes/newlines; paste safety; scroll lock; settings revert; redacted diagnostics |
| Cleanup | Active build/source/tool registration no longer depends on WezTerm/Contour; intentional historical/migration references allowlisted; user-owned installed files preserved |
| Wayland later | Native session, fractional scaling, activation, decorations, IME, clipboard/drag/drop, multiple monitors and buffer import on two compositors |

Use unit tests for mappings/validation, integration tests for real PTY child lifecycles and host IPC, golden rendering fixtures for visual parity, and real desktop tests for presentation and input. Xvfb or mocks do not establish native Vulkan/driver compatibility. Record the exact hardware/driver/display context with each graphics result.

### 15.3 Performance qualification

Measure the proposed terminal against unmodified pinned Ghostty OpenGL on the same machine, using the same font, size, opacity, scrollback budget, terminal dimensions and workload. Rio itself may be an additional comparison, not a substitute baseline. Use synthetic fixtures for reproducibility and a sanitized long ARXANT conversation for relevance.

Workloads include rapid streaming, build logs, long-history scrolling, continuous resize, hidden
tabs, visible splits, static images and animation. Compare warmed comparable runs: report
p50/p95/p99/max input-to-present latency, frame age, redraws, dropped/coalesced frames, CPU time,
resident memory, VRAM, allocations/frame, CPU readback/upload counts and bytes/frame, GPU copies,
startup and time-to-ready. Record content renderer, transport and GTK renderer separately. Include
Vulkan memory transport as a baseline for opaque-FD GL (§5.4.5). PTY throughput is not responsiveness;
absence of CPU transfers does not establish compositor zero-copy or a performance advantage.

Proposed release gates, not measured claims:

- No input corruption, lost output semantics or visual-state errors in the corpus.
- No unbounded increase in RAM, VRAM, FDs or queued frames during a one-hour mixed workload and repeated tab/resize cycles.
- With cursor/image animation disabled, idle content rendering has no continuous polling/rasterization loop; hidden terminals do not keep submitting frames.
- The Vulkan path's p95 interaction latency must be no worse than the larger of 115% of the OpenGL baseline or baseline plus 2 ms on the primary qualified host. Record repeated-run variability; adjust a demonstrably noisy test before changing a product target.
- Both explicit OpenGL and Vulkan modes produce honest diagnostics. DMA-BUF, opaque-FD GL,
  readback, backend fallback and unsupported modes remain distinct and visible.

Do not publish a “faster” claim without comparable results. If a Vulkan configuration regresses substantially, retain the feature but do not make it the automatic choice for that configuration until the regression is addressed.

## 16. Contingency, rollback and definition of done

Keep a previously working terminal binary available through the renderer and recovery migration. The native desktop component has independent installation paths, so reverting it does not roll back ARXANT conversation data. Preserve original recovery manifests during migration and never downgrade a new schema by discarding fields silently.

A rendering failure falls back or reports failure; it does not modify session records. A recovery failure leaves the exact session recoverable manually. A host-control timeout yields an uncertain result with reconciliation, not a repeated command. A permission failure is explicit and does not trigger a weaker transport. Missing graphics capabilities never cause the CLI agent to stop working in another terminal.

Definition of done for the first supported release:

1. Native Linux/X11 Ghostty-derived application renders through the Rio-derived Vulkan path and exposes a tested OpenGL alternative.
2. No Apple SDK/framework/runtime path or second Rio terminal engine is required by the desktop component.
3. ARXANT status, pane control, exact `/fork` and managed recovery use the native host contract, with real launch/attachment evidence.
4. Current WezTerm functionality is ported; useful Contour behavior is accounted for; obsolete active dependencies are removed rather than left as hidden defaults.
5. The specified mouse, drag/drop, search, configuration and diagnostic behavior works under the qualified X11 session.
6. Real graphics, reboot/recovery, security, build and performance results are recorded with failures/limitations disclosed.
7. The shared renderer/control design remains display-server-independent and the Wayland build path remains available, while native Wayland support is honestly marked unqualified until D7 passes.

## 17. Instructions for the implementing agent

Read this spec, the current repository instructions and the actual local code before editing. Work in the existing checkout without discarding uncommitted changes or inventing a parallel project. Resolve the implementation against current sources, not remembered paths. Keep the core runtime terminal-agnostic. Reuse existing session/restore/spawn/authorization code and isolate terminal-specific changes.

Start with D0 and D1, then prove offscreen rendering and frame ownership before broad UI work. Implement the smallest required bridge between Ghostty prepared drawing and Sugarloaf. Do not import Rio's full application, build a browser UI, add an AI backend to the terminal, or preserve macOS glue in the Linux adapter. Do not claim `/fork`, command completion, GPU zero-copy or reboot restoration from a mocked success response.

For every phase report changed files, tests actually executed, results, remaining limits and rollback. No new CI, no system-default changes, no deletion of user configurations, and no live shell-command replay. Conclude only when the relevant acceptance gates are met; clearly separate a runnable prototype from a supported release.

## 18. Visualisation and investigation surfaces

*Added 14 November 2026. Candidate scope for the same terminal work. It is post-upgrade work in
the §14 sense: nothing here starts before the D6 cutover gate.*

Quite a lot. With Ghostty's terminal engine, Rio's Vulkan renderer and the proposed GTK
integration, **ARXANT could become a hardware-accelerated development and investigation
environment**, without turning into a heavyweight IDE.

The biggest opportunity isn't making terminal text faster. It's giving ARXANT interactive
visualisations of information it already produces.

### 18.1 What I'd add, ranked by usefulness

**1. Interactive CodeGraph** — *Highest priority*

Render KEYSTONE's dependency and call graphs directly inside ARXANT. GPU-assisted node/edge
rendering, zoom, search, clustering, and highlighting affected functions. Click a node to inspect
code or initiate analysis. Use graph level-of-detail so large repositories remain navigable.

**2. Live multi-agent control centre**

Visualise agent forks, active tasks, dependencies, model calls, tool activity, blocked operations
and token consumption. Click an agent to open its terminal. Show independent sessions branching
from `/fork`, including their shared ancestry and divergence.

**3. Hardware-rendered debugger and execution traces**

Connect METHRA, ANGRYIER and your debugging tools to an interactive execution timeline. Visualise
instruction traces, call stacks, memory regions, branching paths and exceptions. GPU rendering
helps when inspecting dense traces, while analysis and evidence generation remain in the existing
engines.

**4. Native visual code-review workspace**

Side-by-side diffs, synchronized scrolling, syntax highlighting, file navigation, conflict
inspection and an integrated test-results panel. The real gain is smooth navigation and incremental
rendering of large changesets, rather than accelerating ordinary syntax parsing on the GPU.

**5. Binary and memory visualisation**

Hex views, entropy heatmaps, PE/ELF section maps, memory access patterns, allocation timelines and
binary-diff overlays. Particularly useful for firmware reverse engineering and identifying dense
encrypted or compressed regions.

**6. Network and infrastructure topology**

Map VM relationships, network paths, services, tunnels and observed connections. Add time-based
traffic playback and selectable evidence. This could cover both infrastructure operations and
investigation datasets without mixing observed connections with inferred relationships.

### 18.2 Smaller improvements with immediate impact

I would also implement these as part of the terminal work rather than separate major projects.

| Feature | What it adds | Complexity |
| --- | --- | --- |
| GPU-rendered Markdown | Rich tables, diagrams, inline images and code blocks | Low–medium |
| Inline charts | Sparklines, latency, model usage, memory, tokens/sec | Low |
| Image and document preview | Images, PDF pages, screenshots, visual comparisons | Medium |
| Command-block UI | Collapsible output, error highlighting, per-command timings | Medium |
| Interactive diagrams | Mermaid, Graphviz, architecture and dependency diagrams | Medium |
| Hardware performance panel | GPU utilization, VRAM, frame times, CPU, memory and thermal metrics | Medium |
| Visual investigation timeline | Timestamped events, relationships and provenance links | Medium–high |

A useful detail: Ghostty 1.4 already supports Kitty graphics animation and relative image
placements. That gives us a standards-based way to display images and some animated diagrams
without inventing another terminal graphics protocol.

### 18.3 How I'd implement it

The important architectural distinction is between **terminal graphics** and **interactive native
views**.

```
ARXANT core
  Agents · CodeGraph · Debugger · QIHSE · STRATA · Tool results

Typed visual event interface
  Immutable snapshots · incremental changes · evidence identifiers
        /                                        \
Terminal graphics                        Native GPU surfaces
  Kitty protocol, images,                  Interactive graphs, timelines,
  charts and static diagrams               inspectors and debugging views
        \                                        /
GTK desktop presentation
  Negotiated transport · GTK renderer reported separately · X11 / Wayland
```

This avoids rendering an interactive graph as a succession of terminal escape sequences. The graph
uses a native surface, and ARXANT communicates through a versioned, bounded local interface. A plain
TTY or SSH session still gets text and exportable SVG/PNG where applicable.

For graph layout specifically, we could reuse Graphviz's JSON output rather than write a layout
engine immediately; hardware acceleration handles the large interactive rendering workload.

### 18.4 An additional feature I'd seriously consider: a GPU-based investigative canvas

Imagine opening a dataset inside ARXANT and dragging entities from KEYSTONE, QIHSE or STRATA onto an
infinite workspace.

The canvas would support correlated evidence, relationship graphs, timelines, screenshots and direct
links back to source records. You could save a view, open another investigation, or hand a selected
cluster to an agent without sacrificing source provenance.

That's a substantial feature, but it reuses the same rendering primitives needed by CodeGraph and
debugger visualisation.

### 18.5 Proposed build order

First the common graphics interface and inline previews; then GPU CodeGraph; then the multi-agent
control centre; then execution timelines and binary inspection.

We should enforce idle-frame suppression, bounded GPU memory, accelerated hit-testing where
warranted, and no mandatory GPU dependency for the CLI.

The goal would be a harness that stays lightweight during ordinary coding but becomes a powerful
visual workbench when you ask it to inspect complex systems.

## 19. Post-upgrade feature packages

Four self-contained feature packages were supplied on 14 November 2026 as the starting point for
post-upgrade work. They are mockups, plans and **proposed** contracts — not implemented features and
not existing ARXANT endpoints. Treat them as the D6-successor backlog for the surfaces in §18.

| Package | Committed directory | Source archive | Archive SHA-256 | Surface |
| --- | --- | --- | --- | --- |
| 01 — CodeGraph Explorer | `docs/design/packages/01_codegraph/` | `ARXANT_01_CODEGRAPH.zip` (443,191 B) | `c7fdda2333e4d17d70e5ee1fd47b07aa209d96049e49089cb4f682dc10793153` | §18.1 item 1, highest priority |
| 02 — Agent Control | `docs/design/packages/02_agent_control/` | `ARXANT_02_AGENT_CONTROL.zip` (396,297 B) | `ba6ffc2a18c551d99f3b7053a076a24e93c43abec14d840e3e0340d7413b0ee8` | §18.1 item 2 |
| 03 — Debug Trace | `docs/design/packages/03_debug_trace/` | `ARXANT_03_DEBUG_TRACE.zip` (436,072 B) | `bb5a45ae206a7f23059c3fbc42be775ea6b1b3ce2cb66bc94816a7e77c7e7d50` | §18.1 item 3 |
| 05 — Binary/Memory | `docs/design/packages/05_binary_memory/` | `ARXANT_05_BINARY_MEMORY.zip` (314,426 B) | `97af94ab0d0449f1cf37a56752feb69d331a5c56f7c9bdcdb5a72bd86757dbb3` | §18.1 item 5 |

The packages are committed extracted — 10 files each, 1.8 MB total — with every entry verified
against its own `SHA256SUMS` (`sha256sum -c` clean in all four). The archives themselves remain at
`/home/john/Downloads/` and are not committed; the table above pins their contents. No package
numbered 04 was supplied in that delivery. The later feature 04 plan is listed in §20; it does not
extend the original archives or their QA claims.

All four embed a byte-identical copy of the baseline specification
(`references/ARXANT_TERMINAL_LINUX_SPEC.md`, so the repository holds four copies of that baseline by
design, to keep each package self-contained). Edit the top-level specification and leave the packaged
copies as the pinned baseline.

### 19.1 Common structure

Each archive holds the same ten files (~10 entries, 376–503 KB uncompressed):

| Path | Role |
| --- | --- |
| `README.md` | Scope, file list, how to open the mockup, integration starting point |
| `IMPLEMENTATION.md` | Feature requirements, data flow, evidence/security rules, migration order, acceptance gates |
| `mockup/index.html` | Self-contained offline HTML/CSS/JS interaction mockup; no CDNs, no network |
| `PREVIEW.png` | Chromium screenshot of that mockup at 1600×900 |
| `contracts/event.schema.json` | **Proposed** event-envelope schema |
| `samples/events.jsonl` | Synthetic snapshot and delta examples validating the schema |
| `QA.md` | What was actually tested, and what was not |
| `SHA256SUMS` | Checksums of the packaged files |
| `references/ARXANT_TERMINAL_LINUX_SPEC.md` | This specification, pinned as the baseline |
| `references/ARXANT_TERMINAL_SOURCE_BASES.json` | Pinned upstream provenance and the baseline spec checksum |

### 19.2 Binding conditions

- **Mockups are not implementation.** `QA.md` in each package records page errors, the rendered
  screenshot and a module-specific interaction smoke test against deterministic synthetic fixtures.
  Explicitly **not** tested: the Ghostty/Rio adapter, GPU performance, Vulkan, GTK, X11 or Wayland
  integration, real datasets, source authenticity, or permission enforcement. Those are acceptance
  gates, not completed work.
- **Contracts are proposals.** No `event.schema.json` describes an existing ARXANT endpoint. The
  typed visual event interface in §18.3 is new work and must be versioned and bounded, matching the
  §12 security gates.
- **Synthetic data only.** The mockups neither reach an ARXANT session nor execute any control
  operation. Production adapters must preserve that separation and must keep evidence identifiers
  attached to every rendered element (§18.1, §18.4).
- **Order.** §18.5's build order is authoritative: graphics interface and inline previews first, then
  CodeGraph, then the agent control centre, then execution timelines and binary inspection. Package
  numbers 01/02/03/05 follow that order; they are not a schedule on their own.
- **Baseline.** All four packages embed the same baseline specification, whose packaged checksum is
  `88f6e1d4c1785c71c09bc4f97ba2042e65eb95e44c7d2d844c6cff8b64496c52` (56,382 B, 502 lines). This
  repository file is that baseline plus §18, §19, the REQ-FORK entries in §2 and subsequent
  canonical planning revisions, including opaque-FD transport in §5.4. Packaged copies remain
  immutable baselines; use this canonical document for the current plan.

### Sources cited in the visualisation draft

Guri Singh (@heygurisingh) on X; OpenAI Developer Community — *Hierarchical Multi-Agent Workflow:
Visual Tree-Based Agent Orchestration in Codex App*; GitHub — *mxmlnkn/rapidgzip*; Mitchell Hashimoto
(@mitchellh) on X; Dribbble — *Network Map Traffic Map Data Interface Design* (George Railean);
ImHex hex editor article; ghostty.org release notes; graphviz.org; Help Net Security — *Review:
Group-IB Threat Intelligence & Attribution (TI&A)*; CyCraft on Medium — *The CyCraft Advantage*;
braedonsaunders/codeflow; *Top 10 AI-Powered Cybersecurity Platforms*; Exterro — *FTK Virtual
License*; *Ancient Darkweb Marketplace Wakes Up After 9 Years*; BISO — *Your Codebase's Immune
System*; Gartner — *Features CyCraft Technology in AI Market Guide*; *Digital Intelligence*;
Phantom Helix — *SIERRA local-first desktop investigation workspace*; Phoenix Purple — *AI Code
Security & Autofix*; Devpost — *CyberFusion: AI-Driven AML Intelligence*; Flowsint — *Automated graph
analysis & intelligence*.

*Editor's notes:* the visualisation draft carried its references as image-proxy links
(`images.openai.com/static-rsc-*` and favicon URLs), which are opaque, machine-generated and not
stable, so they are listed by title and domain instead. The four feature packages are committed
under `docs/design/packages/` in extracted form, verified against their own checksums.

## 20. Additional panel implementation plans

*Added 18 November 2026. Proposed post-D6 implementation backlog; documentation only.*

The [panel expansion plan](PANEL_EXPANSION_PLAN.md) defines shared evidence identities, exact
navigation, read-only projections, bounded event/paging contracts, capability handling and release
gates. The [package catalog](packages/README.md) distinguishes the original four archived packages
from these eight new plan-only documents:

1. [Evidence & Provenance Explorer](packages/07_evidence_provenance/IMPLEMENTATION.md): inspect
   assertions, source records, corroboration, contradictions and verification receipts.
2. [Change Impact & Verification](packages/04_change_verification/IMPLEMENTATION.md): complete the
   reserved code-review workspace with candidate-bound impact, checks and reviewer evidence.
3. [AI Memory & Knowledge Inspector](packages/08_memory_knowledge/IMPLEMENTATION.md): inspect
   scoped versions, source lineage, capture delivery and explicitly recorded recall use.
4. [Infrastructure & Network Topology](packages/06_infrastructure_topology/IMPLEMENTATION.md):
   develop §18.1 item 6 with source-qualified dependency and observation views.
5. [Provider Intelligence & Routing](packages/09_provider_routing/IMPLEMENTATION.md): inspect
   recorded usage, cost coverage, attempts and routing decisions.
6. [SWACP Coordination Heatmap](packages/02_agent_control/COORDINATION_PLAN.md): extend Agent
   Control with observed claims, ranges, intentions and contention; reuse the existing authority.
7. [Harness Quality & Regression Laboratory](packages/10_harness_quality/IMPLEMENTATION.md): compare
   pinned runs, checker receipts and recorded divergence without overstating provenance.
8. [Investigation Canvas](packages/11_investigation_canvas/IMPLEMENTATION.md): develop §18.4 with
   saved evidence views, attributed annotations and scoped task handoffs.

The D6 prerequisite and §18.5 baseline panel sequence remain binding. For the additional work,
prioritize evidence, change verification and memory; refine Agent Control with SWACP, then add
provider/evaluation views, topology and finally the canvas. The shared plan records dependencies;
package numbering is not a schedule.

These additions contain no native implementation, new preview, deployable event schema or executed
panel QA. The original four ten-file packages, reference snapshots and checksum manifests remain
unchanged. Source capabilities are inspected at ARXANT
`66420ee9776b364f08e42b195dbc82b60fbc7707`; future implementation must recheck the actual checkout
and service capabilities. Completing these documents does not complete a terminal or panel gate.

## Sources and audit references

The following links identify inspected source or primary documentation. Repository references are pinned. Design requirements elsewhere in this document are proposals derived from those observations, not claims that the proposed APIs already exist.

- **A1:** ARXANT branch snapshot: https://github.com/SWORDIntel/ARXANT/commit/9514eba5052dcb6bc11f476a79986d53d7708570
- **A2:** Existing integration and exact recovery: https://github.com/SWORDIntel/ARXANT/blob/9514eba5052dcb6bc11f476a79986d53d7708570/docs/wezterm.md
- **A3:** Current fork launcher: https://github.com/SWORDIntel/ARXANT/blob/9514eba5052dcb6bc11f476a79986d53d7708570/src/terminal/fork_launch.c
- **A4:** Current status/progress emission: https://github.com/SWORDIntel/ARXANT/blob/9514eba5052dcb6bc11f476a79986d53d7708570/src/terminal/wezterm.c
- **A5:** Current pane tool: https://github.com/SWORDIntel/ARXANT/blob/9514eba5052dcb6bc11f476a79986d53d7708570/src/tools/wezterm_tool.c
- **A6:** Production build/source inventory: https://github.com/SWORDIntel/ARXANT/blob/9514eba5052dcb6bc11f476a79986d53d7708570/meson.build
- **A7:** Existing recovery implementation: https://github.com/SWORDIntel/ARXANT/blob/9514eba5052dcb6bc11f476a79986d53d7708570/scripts/terminal_restore.py
- **A8:** Contour replacement history: https://github.com/SWORDIntel/ARXANT/blob/9514eba5052dcb6bc11f476a79986d53d7708570/CHANGELOG.md
- **A9:** Actual Make targets/install behavior: https://github.com/SWORDIntel/ARXANT/blob/9514eba5052dcb6bc11f476a79986d53d7708570/Makefile
- **A10:** Actual build/test/lint wrapper: https://github.com/SWORDIntel/ARXANT/blob/9514eba5052dcb6bc11f476a79986d53d7708570/scripts/check.sh
- **G1:** Ghostty source base: https://github.com/ghostty-org/ghostty/tree/83fb95624b0439ee660c2679b43b38c8b63769cd
- **G2:** GTK frame presentation, import failure/readback, orientation: https://github.com/ghostty-org/ghostty/blob/83fb95624b0439ee660c2679b43b38c8b63769cd/src/apprt/gtk/class/render_surface.zig
- **G3:** Compile-time renderer selection: https://github.com/ghostty-org/ghostty/blob/83fb95624b0439ee660c2679b43b38c8b63769cd/src/renderer.zig
- **G4:** Ghostty 1.4 release capabilities/security fixes: https://ghostty.org/docs/install/release-notes/1-4-0
- **R1:** Rio source base: https://github.com/raphamorim/rio/tree/72e05649327a941373bf61eda587a6ac8f80209d
- **R2:** Current renderer C ABI dependencies: https://github.com/raphamorim/rio/blob/72e05649327a941373bf61eda587a6ac8f80209d/libsugarloaf/Cargo.toml
- **R3:** Native Vulkan context, requirements and lifetime: https://github.com/raphamorim/rio/blob/72e05649327a941373bf61eda587a6ac8f80209d/sugarloaf/src/context/vulkan.rs
- **R4:** Existing AppKit-oriented C ABI: https://github.com/raphamorim/rio/blob/72e05649327a941373bf61eda587a6ac8f80209d/libsugarloaf/src/capi.rs
- **P1:** GDK DMA-BUF texture API: https://docs.gtk.org/gdk4/class.DmabufTextureBuilder.html
- **P2:** Vulkan external-memory/synchronization model: https://docs.vulkan.org/guide/latest/extensions/external.html

**Original execution record (revision 1.0):** Remote source inspection and document generation;
no source edits, commits, local application builds, hardware benchmarks or reboot tests. The
working container could not resolve public source hosts for a separate bulk-download attempt;
inspection used connected GitHub tools and primary documentation. No source archive/hash claimed.

**Revision 1.1 evidence boundary:** Current local ABI/GTK/build-script inspection and documentation
edits, incorporating the supplied t420 standalone diagnostic record in §5.4.1. This revision did
not run that hardware experiment again, implement its transport, build the application, modify
drivers or measure performance. Implementation, portability and release gates remain open.
