# ARXANT Terminal offscreen renderer: narrow C ABI & Rust adapter

This crate implements the narrow C ABI and offscreen rendering adapter foundation specified in
[terminal Linux specification](../docs/ARXANT_TERMINAL_LINUX_SPEC.md)
§5.1–§5.4.

## Architecture

- **Narrow C ABI (`include/arxant_renderer.h`)**:
  - Stable `uint32_t at_renderer_abi_version(void)` returning `AT_RENDERER_ABI_VERSION` (1).
  - Versioned structs carrying explicit `abi_version` and `struct_size` fields.
  - Opaque handles for `at_renderer` and `at_surface`; handle mutations and destruction require
    their creator thread, while an exported frame lease may be released by a consumer thread.
  - Image uploads are limited to 64 MiB of pixel data; glyph batches are limited to 64 MiB
    including per-glyph staging entries. Oversized uploads leave stored resources unchanged.
  - Result code taxonomy: `AT_SUCCESS`, `AT_NOT_READY`, `AT_INVALID_ARGUMENT`, `AT_UNSUPPORTED`,
    `AT_OUT_OF_MEMORY`, `AT_DEVICE_LOST`.
  - Fallible `extern "C"` entry points and frame-release paths catch Rust panics rather than
    unwinding through C; allocation aborts and invalid caller-owned pointers are not recoverable.
- **Bounded output buffer pool**:
  - Implements a bounded output pool of up to 3 frames per surface (`DEFAULT_MAX_BUFFER_POOL`).
  - Each RGBA frame is limited to 64 MiB (enough for 4096 × 4096 pixels); zero extents, stride
    overflow and extents over the cap return `AT_INVALID_ARGUMENT` on create/resize. Allocation
    failure returns `AT_OUT_OF_MEMORY`; a failed resize leaves existing frames and leases intact.
  - When all frames are held by the presentation consumer, `at_surface_submit` returns
    `AT_NOT_READY`.
  - Release each polled frame exactly once with `at_frame_release(&frame)`, including on
    consumer failure; it invokes the callback, recycles the slot and clears borrowed pointers.
- **GPU glyph prototype**:
  - `VulkanPipelineFoundation::render_glyph_mask` draws one prepared monochrome glyph mask in
    the owned Vulkan image. Readback tests cover RGBA/BGRA, clipping, and alpha blending.
  - Shader sources are `src/shaders/mask.{vert,frag}` and `src/shaders/image.frag`; keep the
    embedded SPIR-V in `src/vulkan.rs` in sync with source changes.
  - `Surface::submit` draws up to 128 opaque partial backgrounds, 128 prepared monochrome glyph
    runs, and 128 eligible image placements in one clipped offscreen pass/readback. Image layers
    remain below backgrounds, below text, or above text as supplied. Combined mask/image staging
    is limited to 64 MiB; GPU images use bounded RGBA/BGRA crop and nearest-neighbor scaling.
    Eligible translucent backgrounds blend through the image shader; color glyphs, unsupported
    image mappings, oversized translucent rectangles, and larger batches retain CPU blending.
    GPU allocation failure also retries CPU composition before publishing a frame; device loss
    remains an error. Each draw still creates temporary Vulkan resources; this is not a qualified
    high-performance renderer. **Historical note:** the original adapter exported copied
    memory frames only. The current Vulkan and Surface sources also include conditional
    per-slot DMA-BUF export and OPAQUE_FD_GL transports, with fallback when qualification
    fails; this paragraph is not runtime acceptance evidence for those paths. The
    producer-to-GTK handoff and full compositor presentation have separate test scopes.
    See [portability](../docs/PORTABILITY.md) and
    [recorded evidence](../docs/COMPATIBILITY.md).
- **Resize and damage handling**:
  - Resizing increments `resize_generation`, purges obsolete ready frames of previous dimensions,
    and invalidates old-generation frame presentations.
  - Each draw-batch array (backgrounds, text runs, image runs, damage) has a 1 MiB metadata
    limit; damage admits up to 65,536 rects. Larger counts return `AT_INVALID_ARGUMENT` before
    reading an array or changing the queued frame. Empty damage uses one full-surface rect.

## Building and testing

```sh
# Build static library
cargo build --manifest-path renderer/Cargo.toml --target-dir <build-dir>

# Run Rust ABI & unit test suite
cargo test --manifest-path renderer/Cargo.toml --target-dir <build-dir>

# Compile and run C ABI integration test
clang -std=c11 -Wall -Wextra -Werror -I renderer/include \
  renderer/tests/test_c_abi.c \
  <build-dir>/debug/libarxant_renderer.a -lpthread -ldl -lm -o /tmp/test_c_abi
/tmp/test_c_abi

# Real GTK/X11 handoff: GPU glyph/image composition, red/green window pixels,
# resize generations, and exact consumer-owned frame release
DISPLAY="${DISPLAY:?X11 display required}" sh ghostty-bridge/scripts/test_terminal_handoff.sh
```

## ARXANT interop updates

- **Vulkan producer (ARXANT `d7d9a8b2`):** enumerate exportable single-plane DRM
  modifiers with the Vulkan format query; use DRM modifier tiling and a
  dedicated memory allocation. Export the actual modifier and memory-plane
  layout. Use DRM `AB24` for RGBA bytes and `AR24` for BGRA bytes.
- **GTK harness:** explicitly request memory for memory-only cases and reserve
  a full image buffer for `gdk_texture_download`. The strict DMA-BUF case
  requires real export, then tests exact pixels if GDK advertises the exported
  fourcc/modifier. A missing producer modifier or consumer tuple is a skip,
  not a passing GTK import; failure after a matching tuple fails the test.
- **Ghostty bridge:** the [transport-pin patch](../ghostty-bridge/patches/README.md#patch-composition)
  is ARXANT's `0008-pin-negotiated-transport.patch`, replayed after the two
  existing standalone patches. The producer uses the negotiated transport
  before creating the surface; the Ghostty base is unchanged.

The [pre-reboot record](../docs/compatibility/2026-12-11-pre-reboot-driver-baseline.md)
records opaque-FD GL on the GTX 750 and a DMA-BUF import with the Lavapipe CPU
Vulkan producer. Native hardware DMA-BUF still needs a producer and GDK importer
that support a shared format/modifier. The test checks one exported tuple, not
full producer/consumer modifier negotiation.

## Transport and proof boundary

`renderer/src/vulkan.rs` and `renderer/src/surface.rs` implement conditional
DMA-BUF and OPAQUE_FD_GL slot paths in addition to memory fallback. A route
being implemented or selected does not prove a particular GPU successfully
imports it. Test the live consumer, error cleanup, resize/lease ownership and
presentation independently; record the outcome by exact GPU, driver and
display-server scope in [the evidence matrix](../docs/COMPATIBILITY.md).

An OPAQUE_FD_GL frame is imported into a consumer GL texture. It is not itself
a DRM DMA-BUF suitable for a linux-dmabuf Wayland protocol submission, and
zero CPU readback at this handoff is not proof of direct compositor scanout.
