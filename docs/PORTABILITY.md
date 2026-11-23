# Portability contract: capability-driven GPU frame sharing

## Purpose

Make useful graphics hardware last longer. A producer and consumer should select a
**working, measured transport**, not reject a GPU merely because it predates one
extension. This is especially valuable where newer GPUs and memory are expensive,
but it is not a promise that any particular legacy driver, GPU, compositor, or
window system can support every route.

The GTX 750 work motivated this repository. The reusable result is an interop
strategy and failure discipline, not a claim that an OPAQUE_FD is a DMA-BUF.

## Boundaries and terminology

- **Native DMA-BUF:** DRM-formatted allocations, plane FDs, modifiers and layout
  metadata that the consumer can import. Support requires a compatible exported
  image format/modifier and consumer capabilities, not merely extension presence.
- **OPAQUE_FD_GL:** Vulkan external-memory and semaphore FDs imported into the
  *matching GPU's* OpenGL/EGL context; GTK consumes the resulting GL texture.
  OPAQUE_FD is **not** a DRM DMA-BUF and cannot simply be handed to a Wayland
  linux-dmabuf compositor protocol as though it were one.
- **Memory fallback:** Bounded CPU-readable frames; slower but deliberate, rather
  than a black/transparent image or a broken presentation loop.
- **Avoiding CPU readback** describes the producer-to-GTK handoff. It does **not**
  establish end-to-end zero-copy through GTK's renderer, window-system buffers,
  the compositor, scan-out or cross-GPU paths. Measure those separately.

## Transport negotiation

| Route | Minimum evidence | Valid consumer | Failure path |
| --- | --- | --- | --- |
| DMA-BUF | Vulkan external-memory DMA-BUF + DRM modifier support, exportable image-format/modifier/plane combination, compatible consumer formats | `GdkDmabufTextureBuilder` | OPAQUE_FD_GL, if independently qualified, else Memory |
| OPAQUE_FD_GL | Vulkan external-memory FD and external semaphore FD support; live GL memory-object FD + semaphore FD support; matching Vulkan/GL device UUID; compatible allocation parameters | `GdkGLTextureBuilder` on the current GL context | Memory with explicit unhealthy presentation state |
| Memory | Size/stride bounds and an accepted CPU conversion/upload path | `GdkMemoryTexture` | Report error, never display uninitialised pixels |

Probe the **actual producer device and consumer context**, not an assumed driver
capability list or a hardcoded vendor generation. Route selection is per surface;
individual frames still need validation of the selected route. A Vulkan backend
pinned by policy may use CPU-memory transport unless the separate no-transport-
fallback policy forbids it.

## Ownership and synchronisation contract

1. Check Vulkan and GL refer to the same GPU, using UUIDs where available. Do
   not assume Vulkan device index equals GL device index.
2. Verify external memory handle type, image tiling, format, size, alignment,
   dedicated-allocation requirements and, for DMA-BUF, all plane offsets/strides
   and modifiers before allocating/importing.
3. Make the correct EGL/GL context current. Use libepoxy dispatch for GTK's
   context, not GLX stubs in libGL for extension calls.
4. Transfer FD ownership exactly once at import; close all remaining/duplicated
   descriptors on each error path. A frame lease must be released exactly once.
5. Wait for the producer semaphore before sampling. Call `glFlush()` immediately
   after generating the cross-context GL fence handed to GTK.
6. Signal completion only when the consumer is finished; quarantine timed-out
   slots instead of recycling memory that may still be in use.
7. Surface generation, resize, device loss, import failure and consumer teardown
   must not publish stale frames or double-release resources.
8. Enforce memory, metadata and staging limits before allocating. Preserve
   application backend policy separately from transport fallback policy.

These invariants are design/test requirements; they do not certify every possible
driver or display backend.

## Evidence levels (do not collapse these)

1. **Enumerated:** the GPU/driver/API advertises a capability.
2. **Imported:** allocations and synchronisation handles are accepted.
3. **Pixels checked:** a consumer displays/reads expected pixels; include dimensions,
   colour interpretation, multiple frames and releases.
4. **Application accepted:** the real application renders and survives resize,
   churn, teardown, device-loss handling and representative workloads.
5. **Compositor accepted:** live Wayland/X11 compositor path validated on the
   specified driver and session, not assumed from a different display server.
6. **Performance measured:** demonstrate timing, CPU/GPU copying overhead, memory
   use, latency and frame pacing under a documented workload.

A result at one level is not automatic evidence of higher levels. See
[the evidence matrix](COMPATIBILITY.md) and the
[expansion roadmap](ROADMAP.md).

## Reuse beyond Ghostty

The `renderer/` C ABI is a practical producer boundary. To support another
consumer, implement an explicit adapter for its texture import, ownership and
completion callbacks. Do not embed GTK-specific assumptions in a new generic
renderer transport interface. Preserve the current ABI until tests demonstrate
why a versioned extension is needed.

For another GPU or driver: probe Vulkan and the actual GL/GDK context, choose
the highest *verified* route, exercise the failure fallback, and record the
result. Being old, new, integrated, virtual, or datacenter-class is not itself
a capability result. Hostile or malformed frame descriptors must not become
unchecked allocation sizes, FD counts, offsets or pointer lifetimes.

The present repository's recorded successful hardware handoff is GTK/X11 on
the GTX 750. A complete integrated Ghostty acceptance and COSMIC/Wayland
compositor qualification are **not yet established by the committed reports**.
