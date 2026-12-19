# Portability expansion roadmap

This is an engineering backlog, not a claim that the features below are implemented.
Preserve the renderer ABI and previously validated GTX 750 route while expanding.

## Qualified baseline (operator decision, 2026-12-18)

No lab GPU exposes `VK_EXT_external_memory_dma_buf` (GTX 750 does not; 730xd is
not reachable from the lab host), so **native hardware DMA-BUF export is not a
supported lab route**. The qualified interop baseline is:

- **CPU-Vulkan DMA-BUF (Mesa Lavapipe)** — production zero-copy transport:
  per-slot DMA-BUF export, fourcc/modifier negotiation, `GdkDmabufTextureBuilder`
  import, 3-slot bounded pool, resize generations, zero CPU readback. Qualified
  on X11 (4/4) and Wayland via weston headless (3/3).
- **NVIDIA opaque-FD GL** — GTX 750 X11 consumer route (4/4).
- **Memory fallback / host composition** — everywhere, including NVIDIA
  memory-only demotion and Wayland EGL without `GL_EXT_semaphore_fd` (3/3).

## P0 — qualify the whole existing path

1. ~~Rebuild the pinned Ghostty integration offline and run application-level
   rendering, resize, high-churn and teardown acceptance.~~ **Interop-level
   acceptance is done** via the C handoff harness (B01–B13 + W0-C: rendering,
   resize, high-churn coalescing, teardown, exactly-once lease release) on X11
   and Wayland. **Application-level** acceptance (full Ghostty launch, PTY
   lifecycle) remains in the ARXANT repository (AT-05/AT-06) and is out of
   scope here.
2. ~~Repeat hardware handoff under **Wayland** with a real GDK/EGL context.~~
   Qualified under **weston 14.0.2 headless** for both consumer variants
   (Lavapipe DMA-BUF 3/3, NVIDIA EGL memory 3/3; the previously documented
   NVIDIA-stack teardown crash did not reproduce). **Remaining:** native desktop
   compositor sessions (KDE/KWin on hardware, COSMIC, Labwc) and compositor
   scanout without GPU copies.
3. ~~Record which transport was **actually used per frame**.~~ The renderer logs
   negotiated routes with rejection reasons; the harness prints the W4 GL probe
   and W0-C per-scenario transport samples; patch 0006 records
   `input_to_frame_ms`/`frame_age_ms` per frame in the consumer.
4. ~~Expand negative tests.~~ Mismatched Vulkan/GL UUIDs, missing extensions,
   unsupported format/modifier, late imported-FD failure, resize with
   outstanding leases, stale generations, CPU batch fallback and simulated
   device loss are all covered in `renderer/tests/` (58 Rust tests + 1 ignored
   GPU benchmark).
5. ~~Capture repeatable evidence in `docs/compatibility/*.json`.~~ Seven
   validated records (2026-11-17 through 2026-12-18), with raw logs retained
   outside the repo under `SHA256SUMS`.

## P1 — reuse and measurable performance

1. Expose a small transport capability/result description at the existing
   producer/consumer boundary. Keep GTK's GL-context and texture-building logic
   in the GTK adapter, not a generic core dependency. Extend the ABI by version
   only after a concrete alternative consumer requires it.
2. Add optional machine-readable capability-probe outputs for Vulkan external
   memory, GL memory objects/semaphores, UUID matching and GDK supported
   DMA-BUF formats. Distinguish 'advertised' from 'actually imported'.
3. Record colour order, alpha pre-multiplication, sRGB/linear handling, DRM
   fourcc and modifiers (including multi-plane cases), orientation and scaling.
4. Benchmark the same rendering workload with DMA-BUF, OPAQUE_FD_GL and memory
   fallback: present latency, percentile frame pacing, CPU time, GPU memory,
   transfer bandwidth and GPU-side copies where measurable.
5. Improve cross-GPU/virtualised selection reporting. Never attempt external
   memory import on a presumed compatible device without verifying handles and
   the consumer's real context.

## P2 — broader hardware/software reach

- Prototype non-GTK consumers (wlroots-oriented, Qt, other compositors) behind
  explicit adapters; compositor buffer import is a separate protocol contract.
- Verify additional older/newer AMD, Intel, NVIDIA, integrated, virtual and
  professional devices using supplied evidence, not vendor-specific heuristics.
- Evaluate colour management, high-DPI, HDR and multi-monitor resize/scaling
  without assuming legacy GPUs support each feature.
- Publish a reproducible, privacy-conscious test protocol and performance
  methodology so others can contribute trustworthy compatibility records.

## Non-goals

- Calling OPAQUE_FD a native DMA-BUF or claiming a missing driver feature
  has been secretly enabled.
- Claiming end-to-end zero-copy, direct scanout or universal compatibility
  based solely on a texture import/pixel check.
- Making unverified changes to fragile live renderer synchronisation to
  improve a benchmark or bypass explicit fallback.
- Adding CI infrastructure or automatic GPU probes to every repository checkout.
