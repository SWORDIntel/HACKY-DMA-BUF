# AT-01 local source provenance (offline evidence)

This records local observations of optional source inputs and dated build evidence, not completion
of AT-01 or an accepted desktop executable. `ROADMAP.md:1146-1150` still requires an integrated
Linux build, licensed sources, locked dependencies and an offline rebuild. The initial inventory
below is historical; the 2026-11-17 tracked replay follows separately. The optional build path
is documented in `desktop/README.md`. The ordinary CLI build is not part of this gate.

## Lock, object and snapshot boundaries

`desktop/upstream.lock.json` pins commit IDs and fingerprints using
`sha256-path-mode-content-v1`. For each sorted UTF-8 relative path, the fingerprint hashes a
`file\0PATH\0EXECUTABLE_BIT\0SHA256(CONTENT)\n` or `link\0PATH\0TARGET\n` record. It includes
regular-file bytes, executable bits and symlink targets, but not empty directories or ownership.
The lock fingerprints describe the **pinned commit archives**, not necessarily the current ignored
vendor trees. They are not Git object IDs, upstream-hosted archive digests, signatures or patch IDs.

| Source | Locked commit / tag label | Locally archived entries | Archive SHA-256 | Vendor SHA-256 at initial inspection |
| --- | --- | --- | --- | --- |
| ARXANT | `9514eba5052dcb6bc11f476a79986d53d7708570` | 1,165 files, 3 links | `8283eeaf69d6168dd1084f079508505ce81600fd51b5ccfa968a9f08d71bd479` | same as archive |
| Ghostty | `83fb95624b0439ee660c2679b43b38c8b63769cd` (`v1.4.0`) | 5,930 files | `d2c8ed62d5f36bf29829b1496d4876c1844a038a0185e2cc5fcad1ecdc7ffa40` | `bf32a0de10f3bce951f122fe3124dba9007b62ef118353f012485be1b2adf4d7` (**mismatch**) |
| Rio | `72e05649327a941373bf61eda587a6ac8f80209d` (`v0.5.30`) | 622 files | `e317906980a088fd3afcea479a9cb4c8c9a56b812949e75a02ffde62f8ac63c1` | same as archive |

These historical values were calculated locally from fresh `git archive` output of the pinned
objects and `desktop/vendor/{arxant,ghostty,rio}` at the initial inspection. Ghostty's vendor
tree had 26,109 regular files and 2 symlinks; relative to the local pinned archive, it had
**seven modified source files**, 20,181 additional entries and no missing paths. The modified
paths were
`src/apprt/gtk/class/{render_surface,surface}.zig`, `src/build/{Config,SharedDeps}.zig`,
`src/renderer.zig` and `src/renderer/{backend,generic}.zig`; extra paths included `.zig-cache/`
and `zig-pkg/` build/dependency material. This ignored patched/generated tree is **not** an
upstream byte-identical snapshot. Its then-current fingerprint was an observation, not a new lock
pin; a later build may change it again. Rio's 622 entries matched its archive by path, content, mode
and symlink target at the time of inspection. ARXANT's checkout was dirty and distinct
from the ignored locked ARXANT vendor snapshot.

## Reproduce without network access

Use the existing `desktop/README.md:38-81` `verify_tree` shell function (copy the complete
function into the same shell session). It checks the lock's schema and hashes the requested tree;
for the patched Ghostty vendor tree observed at the initial inspection a **nonzero mismatch**
was expected (recheck the tree before relying on this result):

```sh
for name in arxant ghostty rio; do
    verify_tree "$name" "desktop/vendor/$name" || printf '%s differs from lock\n' "$name"
done
```

The following object checks use only the available local repositories. The Ghostty and Rio bare
stores observed here are under `$HOME/.cache/terminal-provenance/`; a different machine needs its
own local object stores. No network fetch or remote attestation is implied by these commands:

```sh
git -C . cat-file -t 9514eba5052dcb6bc11f476a79986d53d7708570
git -C "$HOME/.cache/terminal-provenance/ghostty.git" cat-file -t 83fb95624b0439ee660c2679b43b38c8b63769cd
git -C "$HOME/.cache/terminal-provenance/rio.git" cat-file -t 72e05649327a941373bf61eda587a6ac8f80209d
git -C "$HOME/.cache/terminal-provenance/ghostty.git" cat-file -t refs/tags/v1.4.0
git -C "$HOME/.cache/terminal-provenance/ghostty.git" rev-parse 'refs/tags/v1.4.0^{commit}'
git -C "$HOME/.cache/terminal-provenance/rio.git" cat-file -t refs/tags/v0.5.30
git -C "$HOME/.cache/terminal-provenance/rio.git" rev-parse 'refs/tags/v0.5.30^{commit}'
```

The first three commands returned `commit`; Ghostty's tag object returned `tag` and peeled to
`83fb95624b0439ee660c2679b43b38c8b63769cd`; Rio's lightweight tag returned `commit` and
peeled to `72e05649327a941373bf61eda587a6ac8f80209d`. `git fsck --no-reflogs
--connectivity-only --no-progress --unreachable` on both bare caches exited successfully (apart
from the expected notice about their unborn `HEAD`). Ghostty's annotated tag contains a PGP
signature, **not verified here**: no trusted signing key or independent remote publication was
established. A tag target check is not signature validation or proof of who published these
objects. The lock URLs are asserted fetch destinations, not independently authenticated origin.

To recreate and hash the three archives, from the checkout root in a shell where `verify_tree`
from `desktop/README.md` has been defined:

```sh
set -e -o pipefail
tmp=$(mktemp -d)
for entry in \
    "arxant . 9514eba5052dcb6bc11f476a79986d53d7708570" \
    "ghostty $HOME/.cache/terminal-provenance/ghostty.git 83fb95624b0439ee660c2679b43b38c8b63769cd" \
    "rio $HOME/.cache/terminal-provenance/rio.git 72e05649327a941373bf61eda587a6ac8f80209d"; do
    set -- $entry
    mkdir "$tmp/$1"
    git -C "$2" cat-file -e "$3^{commit}"
    git -C "$2" archive --format=tar "$3" | tar -xf - -C "$tmp/$1"
    verify_tree "$1" "$tmp/$1"
done
# Inspect output, then delete only this newly created temporary directory.
```

Run the loop in a scratch shell: `set --` replaces its positional parameters. Preserve pipeline
failure detection (`pipefail`); a missing object, archive failure or mismatch must not be accepted
as provenance. The recorded archive hashes matched all three lock entries. The lock records the
source archive inputs even when the current vendor tree has been patched; to attest the patched
build input, separately record and review the patch set and generated material.

## Downstream Ghostty source capture (pending AT-02 freeze)

Earlier diagnostic (historical): the initial patch replay passed locally, but a bounded offline
build failed because staged `src/build/SharedDeps.zig` resolved the renderer module relative to
`BUILD_DIR`, not the checkout. A **disposable diagnostic copy only** with an absolute module-path
edit compiled Ghostty 1.4.0 (`build/at01-replay-smoke-20261117/out-diagnostic/bin/ghostty`,
SHA-256 `d4d4099f422965d8563553424dd81ece00cea752c2017fbe80429e77175a55e8`). This
was not a tracked-patch build. Its Xvfb launch of `/usr/bin/true` also hit `at_surface_resize`
`Invalid Argument`: the renderer worker mutates a surface created on another thread, which the
Rust ABI rejects (`desktop/renderer/src/lib.rs:144-154`). This history is not the current build
result or acceptance evidence.

### 2026-11-17 tracked replay follow-up

`desktop/patches/ghostty/PATCHSET.json` now pins ordered `0001` renderer and `0002` host-control
patches. Their SHA-256 hashes match the manifest; replay from the pinned local Git archive
succeeded, and all 17 changed Zig sources matched the ignored vendor sources byte-for-byte.
`tests/test_build_terminal.py` and `tests/test_ghostty_patch.py` passed 41/41. With an explicit
`-Darxant-renderer-module=` absolute path to the checkout's
`desktop/renderer/arxant_renderer.zig`, a network-isolated Zig build-graph `--help` accepted the
option. These are source/option checks, not runtime acceptance.

A real `scripts/build_terminal.sh build` using private `build/at02-path-replay-20261117` and a
prepared cache compiled `out/bin/ghostty` (167,650,056 bytes, SHA-256
`4bd4a4dab11287bf8be01fc2143d6b90b7cf7745050ac3dd9bede5bfd15e9bc1`). `--version`
reported Ghostty 1.4.0, Zig 0.17.0, GTK, Arxant renderer. The wrapper **intentionally exited 1**
after compilation: no accepted ARXANT terminal executable was produced.

The tracked binary's Xvfb `-e /usr/bin/true` launch exited 0, but
`build/at02-path-replay-20261117/tracked-xvfb.log:132,136,142` reports `at_surface_resize`
`Invalid Argument` and lines 133, 137, 143 report renderer-thread drawing errors.
`debug_session ds-869bbef5-17ac-49e9-8a3e-c8a05015b3df` records visible frame **UNKNOWN**:
no screenshot/pixel evidence or successful rendering was observed. Surface/thread ownership and
frame handoff remain unresolved; neither AT-01 nor AT-02 is complete.

## License locations and outstanding gates

The snapshot contains `desktop/vendor/arxant/LICENSE` (SRSL-1.1), `NOTICE` and
`LICENSES/LicenseRef-SRSL-1.1.txt`; `desktop/vendor/ghostty/LICENSE` and
`desktop/vendor/rio/LICENSE` are MIT. Rio also has component licenses including
`desktop/vendor/rio/sugarloaf/LICENSE`; Ghostty has `vendor/nerd-fonts/LICENSE` and licenses in
fetched `zig-pkg/` dependencies. These are file locations, **not** a completed transitive-license
or redistribution review. Before distributing an integrated terminal, audit all bundled/generated
and locked Rust/Zig dependencies and any applicable notices. Pinned commit objects, matching
archive fingerprints and tag references alone do not establish vendor patch provenance, a trusted
author signature, successful offline dependency rebuild, or AT-01 completion.
