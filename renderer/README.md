# ARXANT Terminal offscreen renderer: narrow C ABI & Rust adapter

This crate implements the narrow C ABI and offscreen rendering adapter foundation specified in
[`docs/design/ARXANT_TERMINAL_LINUX_SPEC.md`](../../docs/design/ARXANT_TERMINAL_LINUX_SPEC.md)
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
    high-performance renderer. Export remains a copied memory frame, not DMA-BUF. Zig/GTK now
    retains a prospective DMA-BUF frame lease through GTK texture destruction and closes the
    duplicated plane FDs before release. Rust still needs per-slot/per-generation exportable
    Vulkan images, producer completion, compatible DRM format/modifier, and import-failure
    memory fallback before publishing DMA-BUF frames.
- **Resize and damage handling**:
  - Resizing increments `resize_generation`, purges obsolete ready frames of previous dimensions,
    and invalidates old-generation frame presentations.
  - Each draw-batch array (backgrounds, text runs, image runs, damage) has a 1 MiB metadata
    limit; damage admits up to 65,536 rects. Larger counts return `AT_INVALID_ARGUMENT` before
    reading an array or changing the queued frame. Empty damage uses one full-surface rect.

## Building and testing

```sh
# Build static library
cargo build --manifest-path desktop/renderer/Cargo.toml --target-dir <build-dir>

# Run Rust ABI & unit test suite
cargo test --manifest-path desktop/renderer/Cargo.toml --target-dir <build-dir>

# Compile and run C ABI integration test
clang -std=c11 -Wall -Wextra -Werror -I desktop/renderer/include \
  desktop/renderer/tests/test_c_abi.c \
  <build-dir>/debug/libarxant_renderer.a -lpthread -ldl -lm -o /tmp/test_c_abi
/tmp/test_c_abi

# Real GTK/X11 handoff: GPU glyph/image composition, red/green window pixels,
# resize generations, and exact consumer-owned frame release
DISPLAY="${DISPLAY:?X11 display required}" sh scripts/test_terminal_handoff.sh
```
