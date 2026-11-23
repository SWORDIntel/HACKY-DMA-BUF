# Portability expansion roadmap

This is an engineering backlog, not a claim that the features below are implemented.
Preserve the renderer ABI and previously validated GTX 750 route while expanding.

## P0 — qualify the whole existing path

1. Rebuild the pinned Ghostty integration offline and run application-level
   rendering, resize, high-churn and teardown acceptance. Resolve any remaining
   renderer-thread/lifetime failures before describing an integrated release.
2. Repeat hardware handoff under **Wayland** with a real GDK/EGL context; then
   test the actual target compositor (COSMIC, KDE/KWin, Labwc, etc.) separately.
   A successful X11 handoff is not evidence of compositor acceptance.
3. Record which transport was **actually used per frame**, why it was selected,
   fallback reasons, semaphore waits, lease releases and timeout quarantines.
4. Expand negative tests: mismatched Vulkan/GL UUIDs, missing extensions,
   unsupported format/modifier, imported-FD failure, resizing with outstanding
   leases, stale generations, CPU batch fallback and simulated device loss.
5. Capture repeatable evidence in `docs/compatibility/*.json` and retain the
   underlying test commands/logs.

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
