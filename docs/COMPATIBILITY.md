# Hardware compatibility and evidence records

This repository records **observed results at a particular test scope**, not
vendor certifications or a list of GPUs that are guaranteed to work.

Each `docs/compatibility/*.json` file holds a single evidence-scoped run.
A reported `pass` requires at least one human-reviewable evidence reference
(log, source document, screenshots with provenance, test transcript, etc.).
The matrix generator checks record structure, **not** the truth of those
references or the GPU itself. Do not create hypothetical successes.

## Workflow

From the repository root:

```sh
python3 -m unittest discover -s tests -v
python3 tools/interop_matrix.py --check docs/compatibility/*.json
python3 tools/interop_matrix.py docs/compatibility/*.json
python3 tools/interop_matrix.py --format json docs/compatibility/*.json
```

The utility is Python standard-library only. It reads supplied files and prints
to stdout; it does not access the GPU, contact the network, or modify reports.
Save the Markdown output yourself when a static matrix is wanted.

## Required record fields

- `schema_version`: integer `1`
- `id`: unique, stable record identifier
- `date`: date of the actual observation, `YYYY-MM-DD`
- `gpu`, `driver`, `consumer`: exact reported hardware and software baseline;
  use `unknown` when not measured rather than guessing
- `session`: `x11`, `wayland`, `headless` or `unknown`
- `compositor`: named compositor/version or `unknown`
- `transport`: `dmabuf`, `opaque_fd_gl`, `memory` or `unknown`
- `scope`: `capability-probe`, `gtk-handoff`, `terminal-launch`, or
  `compositor-presentation`
- `outcome`: `pass`, `fail`, `inconclusive` or `untested`
- `evidence`: references (mandatory for pass/fail)
- `notes` (optional): caveats, commands, workload, failure mode, provenance

Do **not** interpret a passing `capability-probe` or `gtk-handoff` as a
passing `terminal-launch` or `compositor-presentation`. `opaque_fd_gl`
does not indicate direct DRM DMA-BUF export. GTK importing a texture does not
prove compositor scanout without GPU copies.

For performance work, keep command lines, GPU and driver identity, GTK/GDK
version, environment flags, session/compositor, format/modifier, frame size,
warm-up, sample count, CPU utilisation, GPU utilisation and frame times with
the raw measurements. Separate CPU readback avoidance, GPU-to-GPU copies, and
direct scanout claims.

Avoid committing hostnames, user paths, serial numbers, environment dumps,
unredacted debug logs or other sensitive machine identifiers. Raw evidence
may be retained privately with its digest and a sanitised summary here.

## Driver and reboot records

- [2026-12-11 pre-reboot driver baseline](compatibility/2026-12-11-pre-reboot-driver-baseline.md): CUDA initialization, UVM resolution, kernel driver warnings, and the post-reboot comparison checklist. This operational note is outside the graphics compatibility matrix.

## Recorded GTK/X11 observations

The [November handoff](compatibility/gtx750-gtk-x11-20261117.json) and
[December pre-reboot handoff](compatibility/gtx750-gtk-x11-20261211.json) record
standalone Vulkan-to-GTK X11 pixel, resize and lease checks using opaque-FD GL.
The [Lavapipe comparison](compatibility/lavapipe-gtk-x11-20261211.json) separately
records an actual GTK DMA-BUF import from a CPU Vulkan producer.

The [2026-12-18 post-reboot re-runs](compatibility/2026-12-18-post-reboot-handoff.md)
re-record both routes against the current renderer slot lifecycle with a
hardened harness (transient GetImage/BadMatch tolerance, bounded first-touch
upload retries): [GTX 750 opaque-FD GL](compatibility/gtx750-gtk-x11-20261218.json)
4/4 and [Lavapipe production DMA-BUF](compatibility/lavapipe-gtk-x11-20261218.json)
4/4 (bounded 3-slot pool reuse, resize-generation handoff, zero-readback,
runtime memory fallback). The same harness then qualified the **Wayland**
consumer under headless weston: [Lavapipe DMA-BUF](compatibility/lavapipe-weston-headless-20261218.json)
3/3 and [NVIDIA EGL memory](compatibility/gtx750-weston-headless-20261218.json)
3/3. None of these observations qualifies native NVIDIA DMA-BUF, native desktop
compositor sessions, a full Ghostty launch or direct compositor scanout.
