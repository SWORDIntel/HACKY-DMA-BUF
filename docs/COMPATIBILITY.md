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

## Existing observation

`gtx750-gtk-x11-20261117.json` records the documented standalone Vulkan-to-
GTK X11 handoff with pixel/resize/lease checks. It is **not** a COSMIC,
Wayland, full Ghostty or end-to-end zero-copy certification. Review the
referenced historical reports rather than extending the observation by
inference.
