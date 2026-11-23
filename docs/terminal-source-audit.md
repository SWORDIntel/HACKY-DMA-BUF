# Terminal source-build and audit record

This records local upstream builds and a defensive source review of the pinned materialized trees in
`desktop/vendor/ghostty` and `desktop/vendor/rio`, plus the current untracked ARXANT
`src/terminal/host.c`. It is not a runtime exploit reproduction, a desktop integration test, or a
migration gate. The shared checkout has unrelated concurrent edits; citations refer to the local
snapshot inspected here.

## Provenance and build evidence

- `desktop/upstream.lock.json` pins Ghostty v1.4.0 to
  `83fb95624b0439ee660c2679b43b38c8b63769cd` and Rio v0.5.30 to
  `72e05649327a941373bf61eda587a6ac8f80209d`. The Ghostty tag is annotated and peels to
  its lock commit; the Rio tag points directly to its lock commit. This establishes the checked tag
  objects' targets, not identity of every current vendor-tree entry.
- Ghostty built locally with Zig 0.17.0, GTK runtime and OpenGL renderer, using separate
  `/home/john/.local/build/ghostty-v1.4.0/out` and cache directories. Its `--version` reports
  Ghostty 1.4.0, GTK4 4.18.6, OpenGL, and X11/Wayland support. Toolchain and flags are recorded in
  [the D1 baseline](terminal-local-baseline.md#d1-upstream-build-evidence). A pinned-commit archive
  comparison found matching Ghostty **source paths**, but the built vendor tree contains 20,086
  extra generated `zig-pkg` entries. Its full snapshot fingerprint now differs from the pinned
  archive: do not claim full vendor-tree identity or silently remove the generated entries.
  The Rio archive and vendor tree match in all 622 entries, including file content and mode.
- `cargo --locked -p rioterm` built Rio under
  `/home/john/.local/build/rio-v0.5.30/target`; `./rio --version` reported `rioterm 0.5.30`.
  `cargo --locked -p sugarloaf -p rio-vt -p rio-graphics` also built. Focused Cargo tests
  initially **failed** when run without the `rio-window` feature: its `compile_error!(...)`
  requires an X11 or Wayland backend. The retry including
  `-p rio-window --features rio-window/x11` passed; that does not erase the first failure or
  establish Wayland behavior.
- Ghostty's upstream `zig build test` finished with 4,098 passed, 46 skipped, and two failures
  in fontconfig-dependent tests: `font.discovery.test.fontconfig codepoint` and
  `font.DeferredFace.test.fontconfig`. The first assumes the selected font for `A` also has `B`
  (`src/font/discovery.zig:1260-1267`); the local font environment needs investigation. These
  failures are recorded, not silently treated as a pass.
- ARXANT `make BUILD_DIR=build-terminal-token-sec` passed. `make lint` failed in the unrelated
  current `src/tools/coding.c:124` and `src/tools/code_context.c:297` (both locations checked in
  source). `git diff --check` passed. These results do not validate a combined desktop binary:
  Ghostty GTK/OpenGL and Rio Vulkan were built separately, and the proposed ARXANT integration is
  not implemented.

## Source-review findings (not confirmed runtime vulnerabilities)

Paths below are relative to the named vendor root; `src/terminal/host.c` is ARXANT.

- **High — blocking file medium:** Ghostty
  `src/terminal/kitty/graphics_image.zig:374-383` opens a PTY-supplied path before the regular-file
  check at `:425-433`; a FIFO open may block the feeding thread. Test a Kitty file transfer with a
  FIFO under a bounded timeout; reject non-regular paths without a blocking open while preserving
  handle/path validation.
- **High — shared-memory truncation:** Ghostty
  `src/terminal/kitty/graphics_image.zig:250-280` stats, maps, then copies shared memory; concurrent
  truncation may SIGBUS. Rio `rio-vt/src/ansi/kitty_graphics_protocol.rs:1721-1756` has the same
  stat/mmap/copy window. In subprocess tests, truncate between map and read; copy from a stable,
  bounded source or otherwise contain truncation.
- **High — GPU resource lifetime:** Rio `sugarloaf/src/renderer/mod.rs:1659-1662` evicts a texture;
  its Drop destroys a Vulkan descriptor pool in `src/renderer/vulkan.rs:1509-1516` while a frame
  submitted at `src/context/vulkan.rs:459-461` may still use it. Test immediate post-submit eviction
  with validation layers and frames in flight; retire resources only after the relevant fence.
- **Medium — oversized reservation:** Rio
  `rio-vt/src/ansi/kitty_graphics_protocol.rs:512-515` reserves untrusted declared size `S` on the
  first chunk before the later `MAX_SIZE` append guard at `:536-545`. This was reproduced and fixed
  as a versioned patch (`desktop/patches/rio/0001-bound-kitty-first-chunk-reservation.patch` and
  `desktop/patches/rio/README.md`) against a plain source copy, leaving `desktop/vendor/rio`
  pristine. The bounded baseline reproduction safely failed with abort (child exit 101 attempting a
  536,870,912-byte reservation). With the patch, four `first_chunk` tests passed (bounded refusal,
  boundary values, and completion preservation) and the full `rio-vt` suite passed (605/605 with
  X11 feature enabled).
- **Medium — failed DMA-BUF import:** Ghostty `src/apprt/gtk/class/render_surface.zig:345-360`
  allocates a plane holder before transferring FDs; allocation failure may strand plane FDs, and
  failed import logs but does not visibly release its `GError`. Inject allocator/import failures;
  verify each plane FD and error object has exactly one owner and is released.
- **Medium — native host boundary:** ARXANT `src/terminal/host.c:160-200` checks path inode and
  same-UID peer, not unique host identity; `:279-288` serializes JSON before enforcing its size cap.
  `:379-383` and `:425-430` return on null outputs without setting errno, leaving a stale value.
  Test same-UID socket impersonation against the intended trust model, bound serialization work
  before allocation, and assert `EINVAL` for null outputs.

These reproduction and ownership tests are proposals, not tests reported as run. No exploitation or
combined GTK/Vulkan runtime behavior has been confirmed.
