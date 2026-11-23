# ARXANT Terminal source foundation

This directory contains an **experimental downstream Ghostty integration**, including
renderer/host patchsets, materialized Zig sources, staging scripts and tests.
It is **not an accepted complete desktop application**: the standalone
Vulkan-to-GTK handoff has a recorded X11 success, but a full integrated Ghostty
launch and COSMIC/Wayland compositor presentation remain unverified.
See [the Linux terminal specification](../docs/ARXANT_TERMINAL_LINUX_SPEC.md)
and [the portability contract](../docs/PORTABILITY.md). The ordinary
`make` and install paths remain unchanged.

`upstream.lock.json` records exact source commits: ARXANT `9514eba5052dcb6bc11f476a79986d53d7708570`,
Ghostty v1.4.0 `83fb95624b0439ee660c2679b43b38c8b63769cd`, and Rio v0.5.30
`72e05649327a941373bf61eda587a6ac8f80209d`. The version tags are labels for the pinned
commits, **not** floating fetch targets. The local checkout may differ from the ARXANT baseline.

To materialize all three snapshots explicitly, run:

```sh
scripts/build_terminal.sh sources
```

Or select one with `scripts/build_terminal.sh sources ghostty` (also `arxant` or `rio`). This requires
`git`, `python3`, `tar` and network access to the locked GitHub repositories. The script fetches
**only an exact commit ID** without tags, verifies the fetched commit ID, then creates an archive
locally from the verified Git object. It does not download a remote archive, so there is no remote
archive hash to pin; Git validates the transferred objects against their object IDs. The unpacked
snapshots go under ignored `desktop/vendor/`, without `.git` metadata or populated submodules.
Existing destinations are never overwritten; remove them manually if you intentionally need to
rematerialize. Review upstream licenses and dependency requirements before redistributing or
building derivative software.

> **Standalone export note:** historical command examples below were copied
> from an ARXANT checkout, where paths start with `desktop/` or
> `docs/design/`. In this repository those items live under
> `renderer/`, `ghostty-bridge/`, and `docs/`. Do not execute the
> historical commands unmodified from this repository's root.
> The working reference commands here are in the root README and
> [compatibility guide](../docs/COMPATIBILITY.md).

## Offline checks of materialized trees

The lock also records **observed local snapshot fingerprints** (`snapshot_sha256`), not upstream
archive hashes or proofs of Git commit identity. Run this from the repository root; it reads the
vendor trees and lock without changing them. It hashes each regular file's bytes, executable bit,
relative UTF-8 path and each symlink's path and target. Entries are sorted by path bytes; empty
directories are ignored (Git does not track them). The resulting SHA-256 checks for changes relative
to this lock, but a lockfile and copied files alone cannot authenticate an upstream commit.

```sh
verify_tree() {
    python3 - "$1" "$2" <<'PY'
import hashlib
import json
import os
from pathlib import Path
import sys

name, root = sys.argv[1], Path(sys.argv[2])
with open("desktop/upstream.lock.json", encoding="utf-8") as stream:
    lock = json.load(stream)
assert lock["snapshot_hash_algorithm"] == "sha256-path-mode-content-v1"
assert root.is_dir() and not root.is_symlink(), root
entries = sorted(
    (p for p in root.rglob("*") if not p.is_dir() or p.is_symlink()),
    key=lambda p: p.relative_to(root).as_posix().encode("utf-8"),
)
manifest = hashlib.sha256()
for path in entries:
    rel = path.relative_to(root).as_posix().encode("utf-8")
    if path.is_symlink():
        record = b"link\0" + rel + b"\0" + os.readlink(path).encode("utf-8") + b"\n"
    elif path.is_file():
        blob = hashlib.sha256()
        with path.open("rb") as stream:
            for chunk in iter(lambda: stream.read(1024 * 1024), b""):
                blob.update(chunk)
        mode = b"x" if path.stat().st_mode & 0o111 else b"-"
        record = b"file\0" + rel + b"\0" + mode + b"\0" + blob.hexdigest().encode() + b"\n"
    else:
        raise ValueError(f"unsupported entry: {path}")
    manifest.update(record)
actual = manifest.hexdigest()
expected = lock["sources"][name]["snapshot_sha256"]
print(f"{name}: {actual} ({'match' if actual == expected else 'MISMATCH'})")
if actual != expected:
    sys.exit(1)
PY
}
for name in arxant ghostty rio; do
    verify_tree "$name" "desktop/vendor/$name" || exit
done
```

To establish **commit identity** offline, you additionally need a trusted local Git object store
containing the pinned commit. In the same shell session as `verify_tree` above, set `repo` to the
checkout containing the commit and run (example for ARXANT):

```bash
set -o pipefail
repo=.
name=arxant
commit=9514eba5052dcb6bc11f476a79986d53d7708570
git -C "$repo" cat-file -e "$commit^{commit}" || exit
tmp=$(mktemp -d) || exit
(git -C "$repo" archive --format=tar "$commit" | tar -xf - -C "$tmp") &&
    verify_tree "$name" "$tmp"
result=$?
rm -rf -- "$tmp"
test "$result" -eq 0
```

The archive fingerprint must match the materialized tree's fingerprint. Do not infer commit
identity from the fingerprints alone. At the baseline inspection, the ARXANT commit object
was available and its archive matched the vendor tree (1,165 files and 3 symlinks). Ghostty
and Rio commit objects were unavailable then, so only their local fingerprints (5,930 and 622
files respectively) were checked. Later local object and archive checks are recorded in
`docs/design/terminal-at01-provenance.md`; neither check independently authenticates upstream
authorship.

## Explicit offline Ghostty source staging

From the repository root, with the pinned Ghostty commit present in a **local** Git object store:

```sh
BUILD_DIR="$PWD/build-terminal"
python3 scripts/stage_ghostty.py \
    --objects "$HOME/.cache/terminal-provenance/ghostty.git" \
    --build-dir "$BUILD_DIR" --output "$BUILD_DIR/ghostty-staged"
```

The staging script uses only local Git objects, the tracked `desktop/upstream.lock.json`,
`desktop/patches/ghostty/PATCHSET.json` and `0001-arxant-renderer.patch`; it never fetches or reads
`desktop/vendor/ghostty`. It verifies the pinned commit type, full archive snapshot fingerprint,
patch digest and paths, clean patch application, and each changed source's before/after SHA-256.
A sibling temporary tree is removed on failure and published only after all checks pass; an
existing output is never overwritten. The output must be below the explicit `BUILD_DIR` and
outside `desktop/vendor/`; the optional `--lock`, `--manifest` and `--patch` overrides inspect
alternate local inputs, not assert that they are trusted. A matching lock and patch demonstrate
internal consistency with these local inputs, **not** upstream authenticity, signature validity,
or complete build provenance. The optional `scripts/build_terminal.sh prepare|build` path
independently stages fresh source under `BUILD_DIR` for each invocation and removes that tree when
the command exits. The manual staging command above leaves its explicit output intact for
inspection. AT-01 and the integrated desktop executable remain open.

D1 verified a **local upstream Ghostty v1.4.0 GTK build**, not an ARXANT desktop build.
Zig 0.17.0 was built from the SHA-256-pinned upstream source tarball; Debian packages provide
GTK4 4.18.6, libadwaita 1.7.6 and gtk4-layer-shell 1.0.4. The resulting Ghostty binary reports
GTK runtime, OpenGL renderer and X11/Wayland enabled. See
[`terminal-local-baseline.md`](../docs/design/terminal-local-baseline.md#d1-upstream-build-evidence)
for toolchain provenance, build flags and environment details. Successful compilation does not
prove the Ghostty source tree's pinned commit identity or validate ARXANT's missing GTK/Vulkan
integration or launch acceptance.

`scripts/build_terminal.sh build` runs offline Linux source hygiene checks (rejecting Apple, Metal,
Objective-C, and Rio-VT dependencies/sources in the ARXANT renderer and staged Ghostty sources),
builds `libarxant_renderer.a`, `libterminal_host.a`, and the patched Ghostty GTK binary into
`BUILD_DIR/out/bin/ghostty`, and stages the POSIX launcher `BUILD_DIR/out/bin/arxant-terminal`
plus `BUILD_DIR/out/share/arxant-terminal/themes/{report-red,report-steel}.css`. Runtime GTK
X11/Wayland acceptance remains separate and explicitly reported as unverified until
`scripts/build_terminal.sh build --verify-acceptance` or
`scripts/build_terminal.sh verify-acceptance` passes against a live `WAYLAND_DISPLAY` or `DISPLAY`.

`scripts/test_terminal_handoff.sh` requires Vulkan and a live Wayland (`WAYLAND_DISPLAY`) or X11
(`DISPLAY`) display, renders a solid-color Vulkan clear through the Rust C ABI, then presents the
returned frame in GTK4 and checks pixel output, stats, and consumer release callbacks. This
validates the bounded Vulkan-to-GTK handoff path only; it does not prove full Ghostty producer
integration. A 2026-11-17 X11 run in `build/at02-handoff-real-20261117` passed red/green pixel
checks, bounded pool recovery, two resize generations and four single-release GTK leases.

The deterministic AT-03 visual workload is available with
`python3 desktop/tests/terminal_visual_corpus.py --list` and
`python3 desktop/tests/terminal_visual_corpus.py --case graphics/kitty-png` (other cases cover
Unicode width/combining, emoji, shaping, bidi, and cursor/selection colors). Run it only in a
terminal selected for inspection; `--reset` restores attributes. The Meson
`terminal/visual_corpus` test verifies fixture bytes and protocol framing, **not** visual parity,
GTK theme accessibility, or an accepted screenshot oracle.

## Optional dependency preparation and offline build attempt

Only run this path deliberately; neither ordinary `make` nor installation invokes Zig, Rust or a
GPU. The Rio vendor source is needed by the Rust crate; materialize it with `sources rio` if
missing. `prepare` and `build` do **not** read `desktop/vendor/ghostty`: each invocation replays
the pinned Ghostty commit and tracked patch from a local bare Git object store into a new private
`BUILD_DIR` staging tree. Use `GHOSTTY_OBJECTS` to supply that store or use the default
`$HOME/.cache/terminal-provenance/ghostty.git` (it must already contain the pinned commit).
Neither command fetches Ghostty source objects. The ignored vendor trees in this checkout include
local ARXANT patches, so the upstream lock's snapshot fingerprints do **not** authenticate
those modified trees or identify a patch revision.
The Rust crate uses `Cargo.lock` and Rio's vendored Sugarloaf; Zig resolves package hashes from
Ghostty's `build.zig.zon`. Review their licenses and transitive dependencies before redistribution.

```sh
# Supply a local bare Ghostty Git store, or omit this export to use the documented default.
export GHOSTTY_OBJECTS="$HOME/.cache/terminal-provenance/ghostty.git"
# Prepare dependencies, stage the Linux build, and optionally run live display acceptance:
BUILD_DIR="$PWD/build-terminal" scripts/build_terminal.sh prepare
BUILD_DIR="$PWD/build-terminal" scripts/build_terminal.sh build
# Or combine build staging with runtime GTK X11/Wayland acceptance:
BUILD_DIR="$PWD/build-terminal" scripts/build_terminal.sh build --verify-acceptance
```

Before Cargo or Zig runs, both commands verify and stage the local Ghostty archive and tracked
patch; missing objects or failed verification stop the command before either dependency step. The
staged tree is cleaned up on success or failure, without overwriting `desktop/vendor/ghostty`.
`prepare` is an explicit network-capable operation (`cargo fetch --locked --target <native-host>`
and Zig `--fetch=all`, including lazy dependencies); it does not build or install a terminal.
Limiting Cargo fetch to the native Linux target avoids fetching macOS-only crates. `build` uses
`cargo build --frozen` and runs Zig in an unprivileged network namespace (`unshare -Urn`),
failing closed when that isolation is unavailable. Keep the same `BUILD_DIR` and any explicit
`ZIG_GLOBAL_CACHE_DIR` for both commands; Zig caches and Rust build output default to
`BUILD_DIR`, not the vendor snapshot. Cargo's dependency cache remains under `CARGO_HOME`.
The pinned Ghostty source declares Zig >= 0.17.0; a compatible Blueprint compiler (>= 0.20.0),
GTK development dependencies and local Linux user namespace support are required. The script checks
both the system and an explicitly supplied Blueprint compiler version, and can select a local 0.20.0
compiler when the system version is older. If Zig cannot autodetect native libc paths, set
`ZIG_LIBC_FILE` to an explicit native libc configuration.
An absent/offline-unavailable dependency is an error, never an implicit network fetch during
`build`.

Historical evidence from a vendor-based build (before fresh staging was wired into this script):
a local, network-isolated attempt with previously cached dependencies built the Rust release
library and a Ghostty GTK binary at `BUILD_DIR/out/bin/ghostty`; its `--version` reported
`renderer.generic.Renderer(renderer.Arxant)` with Zig 0.17.0. This verifies compile-time renderer
selection, **not** GTK frame handoff, launch acceptance, pinned identity of the patched source, or
an ARXANT desktop executable. The earlier unrestricted cached `cargo fetch` failed on an uncached
macOS-only crate (`core-text`); the native-target fetch subsequently succeeded without networking.
`build` stages `BUILD_DIR/out/bin/arxant-terminal` (exporting `ARXANT_TERMINAL_THEME_DIR` and
defaulting `ARXANT_TERMINAL_THEME=report-red`, without overriding `GDK_BACKEND` or `GDK_DISABLE`)
and installs `report-red.css` / `report-steel.css` into `BUILD_DIR/out/share/arxant-terminal/themes/`.
It reports runtime GTK X11/Wayland acceptance as unverified unless `--verify-acceptance` is passed
or `scripts/build_terminal.sh verify-acceptance` is executed under a live display session.

Another historical vendor-based attempt on 17 November 2026 used fresh `BUILD_DIR` and
`CARGO_TARGET_DIR` under `/tmp/at01-offline-H9VA11`, a private copy of the existing Zig global cache
in that directory, `BUILD_JOBS=2`, and `timeout 240 sh scripts/build_terminal.sh build`. Cargo
`--frozen` finished the Rust release library in 41.19 seconds. Zig then emitted no diagnostic
before the 240-second timeout: the wrapper returned status **124**; the renderer library was
present, but neither a Ghostty nor an ARXANT executable existed in this isolated output. This is a
timeout, not proof of a Zig error or a completed offline rebuild. The earlier successful
compilation above used different cached artifacts.

With fresh staging wired in, a separate offline attempt using private `BUILD_DIR`, Cargo target,
and Zig global cache rebuilt the Rust library, then Zig refused two uncached packages (`uucode`
and `translate_c`) under network isolation. Explicit `prepare` populated the missing cache and
succeeded. A subsequent offline retry stopped before Zig: concurrent AT-02 edits to
`desktop/renderer/src/vulkan.rs` caused a Rust argument-type error at line 673; a focused Cargo
recheck during the same edits found the corresponding caller at line 1311 still changing. These
are observed shared-tree compilation races, not evidence that the staged Ghostty source failed
Zig compilation after preparation. Zig 0.17's `--fetch=needed` left lazy GTK dependencies uncached;
`prepare` now uses `--fetch=all`, which completed against the private cache in 58 seconds. Its
subsequent offline retry stopped before Zig on another concurrent renderer signature change
(`desktop/renderer/src/vulkan.rs:1399`, Rust E0061). A later prepared, isolated run reached
Zig but failed because the tracked Ghostty patch resolves `../../renderer/arxant_renderer.zig`
relative to a source staged under `BUILD_DIR`, not `desktop/vendor/ghostty`. A disposable
path-corrected copy built a Ghostty 1.4.0 diagnostic executable, but Xvfb startup then showed
`at_surface_resize` returning `Invalid Argument` on every draw: the ARXANT surface was created
before Ghostty's renderer worker started, while Rust requires its creator thread for mutation.
See `docs/design/terminal-at01-provenance.md` for the artifact hash and call chain. Neither this
untracked diagnostic edit nor its non-rendering GTK launch closes AT-01 or AT-02.

Runtime GTK X11/Wayland acceptance is gated separately behind `--verify-acceptance` and
`verify-acceptance`, so offline staging succeeds without overclaiming display verification when no
live display session or runtime test run has executed.
