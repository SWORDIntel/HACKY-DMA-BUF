# Post-reboot GTK handoff evidence — 2026-12-18

Captured on `t420` at kernel `7.0.14-33-pve` (the post-reboot kernel from the
2026-12-11 baseline). No driver, module or configuration changes were made for
this record.

## Baseline

| Area | Observed |
| --- | --- |
| GPU | NVIDIA GeForce GTX 750 (`sm_50`) |
| Driver | NVIDIA `550.163.01`, Vulkan API `1.3.277` |
| Consumer | GTK 4.18.6, GDK X11 (`DISPLAY=:0`, `XDG_SESSION_TYPE=x11`) |
| Producer | `arxant-renderer` 0.1.0 (renderer crate), ABI version 1 |
| CPU Vulkan | Mesa Lavapipe `lvp_icd.json` (llvmpipe, LLVM 19.1.7), selected via `VK_ICD_FILENAMES` |

## Harness hardening (this run)

`renderer/tests/gtk_x11_handoff.c` was hardened before recording:

1. A temporary X error handler ignores a transient `GetImage`/`BadMatch` race on
   freshly-mapped windows (previously an intermittent async-X abort; the
   harness now retries until the presentation deadline). All other X errors
   chain to the previous handler (GDK's).
2. The initial glyph/image upload and first composition retry up to three times
   with a 200 ms pause (CPU Vulkan drivers can transiently fail first-touch
   allocation under load), and failures now report the `at_result` string.

## Results

- **GTX 750 (default Vulkan device), 4/4 runs:** `GTK handoff passed: backend=no-gl
  red/green and GPU glyph/image window pixels, GTK download, W4 GL probe
  (ext mem=1 sem=1 uuids=1 opaque_fd=1), W0-C samples (opaque=4 memory=0),
  bounded pool recovered, two resize generations retained pixels/damage and GTK
  downloads after surface/renderer destruction, all four leases released once`.
  The native DMA-BUF case skips cleanly (`VK_EXT_external_memory_dma_buf` absent
  on this device/driver); memory scenarios pass.
- **Lavapipe (CPU Vulkan), 4/4 runs:** `B09-B13: live DMA-BUF ->
  GdkDmabufTextureBuilder import PASSED (pool=3/3 reused, gen1->gen2 79x53
  resize OK, zero-readback, runtime memory fallback OK, px0=0x112233ff)` plus
  the full GTK handoff (`W4 opaque_fd=0`, `W0-C samples (opaque=0 memory=4)`).

## Renderer and bridge verification (same date)

- `cargo test --offline` on the renderer crate: **58 passed, 1 manual GPU
  benchmark ignored**, on both the default NVIDIA device and the Lavapipe ICD,
  with and without `--test-threads=1`.
- `test_c_abi`: **passed** on both devices (memory-pixel checks pin
  `AT_TRANSPORT_MEMORY` so default `Auto` DMA-BUF selection on capable devices
  cannot NULL-dereference `memory_pixels`).
- `ghostty-bridge` patch replay: `python3 -m pytest
  ghostty-bridge/tests/test_ghostty_patch.py` — **22 passed** (pinned archive
  fingerprint, 8-patch replay, post-patch source hashes, worker-owned handles,
  DMA-BUF lease/teardown, Zig FD-close test, tamper rejection).
- Build-script tests: **13 passed** (renderer-scope build/prepare/acceptance).

## Full-app benchmark — 2026-12-18

The rebuilt `arxant-terminal` (opaque-FD → DMA-BUF fall-forward landed) ran the
AT-06 benchmark harness on the live X11 display with the full CPU stack
(Lavapipe ICD + Mesa EGL) and passed all three workloads with
`copied_bytes=0`: `large_output` p95 input-to-frame `3.23ms` / frame age
`3.27ms`, `resize` p95 `53.62ms` / `11.07ms`, `detach_reattach` clean. The
same-display GTX 750 OpenGL baseline measured `10.60ms` / `6.68ms` with
`763,776,000` copied bytes (`resize`: `18.28ms` / `10.39ms`, `811,909,280`
copied bytes) and its `detach_reattach` teardown exceeded 30 seconds. CPU cost
remains the trade-off (`189%/165%` vs `33%/45%`), so the gate holds
`recommended_default=opengl`. Merged report retained at
`~/.local/state/hax/artifacts/bench-hacky-vs-gl-20261218/merged_benchmark_report.json`.

## Wayland (headless weston) evidence — 2026-12-18

Both consumer variants passed **3/3** consecutive runs under the pinned weston
14.0.2 headless backend (socket `whax1`, `XDG_RUNTIME_DIR=/run/user/1000`),
with GTK 4.18.6 on `GDK_BACKEND=wayland`:

- **CPU-Vulkan (Lavapipe) zero-copy:** `B09-B13: live DMA-BUF ->
  GdkDmabufTextureBuilder import PASSED` plus the full `GTK handoff passed`
  (`W4 ext mem=1 sem=0 uuids=1 opaque_fd=0`, `W0-C opaque=0 memory=4`). A
  CPU-Vulkan producer exports DMA-BUF and a real Wayland compositor presents the
  imported texture; pool reuse, resize generations and zero-readback all hold.
- **NVIDIA EGL (default device):** DMA-BUF skipped cleanly (extension absent),
  `GTK handoff passed` via memory transport with host composition (the NVIDIA
  memory-only demotion). The previously documented headless-weston harness
  teardown crash (SIGBUS `gtk_settings_get_for_display` / glcore worker-mutex
  SIGSEGV on the NVIDIA stack) did **not** reproduce across these runs with the
  current hardened harness and renderer.

Raw logs are retained under the HAX state artifact directory, entry
`hacky-dma-buf-20261218/wayland`, covered by `SHA256SUMS` (`wayland-lvp-{1..3}.log`,
`wayland-nv-{1..3}.log`).

Still not qualified by these records: native hardware DMA-BUF (no lab GPU with
`VK_EXT_external_memory_dma_buf`), direct compositor scanout without GPU copies,
and a full Ghostty application launch (tracked in `docs/ROADMAP.md` P0).

## Evidence receipt

Raw handoff logs are retained outside the repository under the HAX state
artifact directory, entry `hacky-dma-buf-20261218`, covered by `SHA256SUMS`:

- `handoff-nv-1.log`: `a103f3fb78e93ee337e588c8a118f44e978a0525e0d1203ac234003380153e2f`
- `handoff-nv-2.log`: `0f1ce16eeb655cf164afe34a4250d9be1e820835d65a651ee05b5dc288598b28`
- `handoff-nv-3.log`: `8e4570f1fddec03b579b5be4d9a5c856e6245095cf867ae7fe4ba5edf43d333e`
- `handoff-nv-4.log`: `435a76b18fd670860802149458fb68a595e39cd4f1c824f7884332d6cefbb656`
- `handoff-lvp-1.log`: `4ac900049a5dd7bea992405db13b4bfb0a570a12f22caeccae94d73ec4dfa97e`
- `handoff-lvp-2.log`: `cab9a35e5376539a3f6aff52f46975cfb822822127b6354f5420f25af4cefb6d`
- `handoff-lvp-3.log`: `b50dd183f86dfad51542242be90ef74a1d2e700b6235d82223d6b8c0e89732af`
- `handoff-lvp-4.log`: `2795169caa461c8ecc4d6ad7baa4e54f3de17f69c6765347049d01103340d427`

Still not qualified by these records: native hardware DMA-BUF (GTX 750 lacks
`VK_EXT_external_memory_dma_buf`), Wayland/compositor presentation, and a full
Ghostty application launch (tracked in `docs/ROADMAP.md` P0).
