# AT-00 current terminal evidence inventory (D0; not cutover)

Snapshot: shared working checkout at `66420ee9776b364f08e42b195dbc82b60fbc7707` on `master`,
inspected 2026-11-17T07:20Z with 61 `git status --porcelain` entries (41 tracked files changed,
4,854 insertions and 441 deletions by `git diff --stat`, before this document's own edit). Source
citations below refer to its
**dirty working files**, not necessarily that commit. This is an inventory of evidence for
`ROADMAP.md:1142-1145`, not a renderer benchmark, accepted host migration, or completion of AT-00.
No production source, user configuration, or roadmap box was changed here. The CodeGraph query
reported a stale published index; current-file reads, registration and bounded Git lists supply the
source evidence instead.

**Latest CLI suite: 345/345 passed** in a fresh isolated build directory on 2026-11-17;
this is a bounded result from a moving shared checkout, not a frozen release baseline.
Earlier failing and interrupted runs remain recorded under
[validation](#reproducible-validation-and-remaining-gates).

## Current checkout and ownership boundary

At inspection, tracked changes included `CHANGELOG.md`, `desktop/renderer/src/lib.rs`,
`desktop/renderer/src/surface.rs`, `desktop/renderer/src/vulkan.rs`,
`desktop/renderer/tests/{abi_tests.rs,gtk_x11_handoff.c,vulkan_tests.rs}` and
`scripts/build_terminal.sh`, `src/agent/agent_core.c`, `src/agent/bus.c`,
`src/agent/coord_registry.c`, `src/providers/agy.c`,
`src/terminal/{host.h,host_dispatch.c,host_dispatch.h,host_server.c,host_server.h}`,
`src/tools/{agent_coord.c,ops.c,ops.py,wezterm_tool.c}`, `src/ui/slash.c`, and their tests.
`KP15-SUITE` was modified as a nested entry. `git rev-parse HEAD` returned the commit above. The
bounded `git ls-files --cached --others --exclude-standard -- 'desktop/**' 'src/terminal/**'
 'tests/terminal/**' 'scripts/*terminal*' 'scripts/*wezterm*' 'docs/*terminal*'
 'docs/*wezterm*' 'docs/design/*terminal*'` found tracked `desktop/renderer/`,
`desktop/upstream.lock.json`, source patches and theme assets, as well as the production files
below. It does **not** enumerate ignored vendor files or all other untracked repository paths.
All three of `desktop/vendor/{arxant,ghostty,rio}` exist and `git check-ignore -v` reports
`desktop/.gitignore:2:/vendor/` for each; none carries `.git` metadata, so `git -C` cannot establish
its commit from that materialization. Preserve all concurrent edits and these ignored trees.
`AGENTS.md` requires disjoint shared-checkout edits and separate build directories; ordinary
`make`/install do not build desktop sources (`Makefile:9-25`).

| Class | Evidence and disposition |
| --- | --- |
| Production WezTerm compatibility | `src/terminal/wezterm.c:35-40` gates on WezTerm host detection (`wezterm_active()`, no-op otherwise per `src/terminal/wezterm.h:13`), `:42` and `:27-33` implement native attachment and capability caching with OSC fallback; `src/agent/agent.c:2672,2779-2787` drives working/idle/waiting/clear status. `src/base/config.c:343-349` registers settings. `src/agent/agent_core.c:189`, `src/agent/tool_metadata.c:71`, `src/agent/tool_router.c:64`, `src/tool.h:179` and `src/tools/wezterm_tool.c` keep the pane tool operational; it is not a historical-only reference. `src/terminal/notify.c:23-33` detects WezTerm for notifications. |
| Active launch and restore | `/fork` is registered at `src/ui/slash.c:220-224` and handled from `:852` onward. `src/terminal/fork_launch.c:26` and `:173` prefer a native socket when `ARXANT_TERMINAL_SOCKET` is set, `:211` issues a correlated `create_tab` request and reports uncertain outcomes; `:272-280` retain WezTerm `cli spawn` fallback messages. Native host sources are compiled (`meson.build:270-277` covers `clipboard`, `fork_launch`, `host`, `host_grants`, `host_dispatch`, `host_server`, `host_status`, `wezterm`), but compilation is not a host operation, and no native launch or attachment was exercised here. `scripts/terminal_restore.py:22` still lists `wezterm` and `xfce4-terminal` adapters and `:287-288` installs `scripts/wezterm_restore.lua` as the managed adapter, not the user's config; bounded search for `terminal_restore_open` under `src` found only its definition and header. |
| Build and tests | `meson.build:270-277` compiles fork, host (including `host_grants`/`host_status`) and WezTerm. `tests/meson.build:86-90` registers `test_terminal_host{,{_grants,_dispatch,_server,_status}}`; `:193-205` registers terminal unit tests including `terminal/test_fork_launch.c` and `terminal/test_wezterm.c`; `:237` registers `tools/test_wezterm_tool.c`; `:606-618` register `terminal/build_optional` (`tests/test_build_terminal.py`) and `terminal/ghostty_patch` (`tests/test_ghostty_patch.py`). `tests/test_terminal_restore*.{c,py}` and `tests/e2e/test_fork_detached.py` cover separate paths, and `tests/tools/test_ops.py` fakes WezTerm pane orchestration. These fixtures are not real X11 or reboot acceptance. `scripts/test_terminal_handoff.sh:12` is a live GTK X11 memory-frame handoff, not a performance benchmark or DMA-BUF qualification. |
| Transitional assets and documentation | `desktop/renderer/Cargo.toml`, `desktop/renderer/include/arxant_renderer.h`, `desktop/renderer/src/{abi,surface,vulkan}.rs`, `desktop/renderer/arxant_renderer.zig`, renderer tests and `scripts/build_terminal.sh` are tracked optional desktop work. That script is no longer the old nonzero stub and no longer compiles `desktop/vendor/ghostty`: it stages the pinned archive plus tracked patches (`scripts/build_terminal.sh:112-114` via `scripts/stage_ghostty.py`), requires Zig >= 0.17.0 (`:42-55`) and blueprint-compiler >= 0.20.0 (`:57-86`), builds the Rust static renderer library and `scripts/build_terminal_host.sh` host library, passes `-Drenderer=arxant` with both library inputs (`:161-181`), and exits **nonzero by design** after a Zig success because no accepted ARXANT terminal exists (`:187-192`). `desktop/README.md:1-7` still calls this an unimplemented optional source foundation; `:109-130` documents offline staging, and a bounded real offline attempt is recorded at `:149-200`. |
| Historical Contour | `CHANGELOG.md:710-712` records replacement by optional WezTerm; older entries at `:944-985,1049-1063,1104-1108` describe retired Contour tool/install/status behavior. Bounded `rg -ni contour src tests` returned no hits; current build registrations above have no Contour source. Design/spec references are migration requirements, not live code. Do not revive `docs/contour.md` or `scripts/install_contour.sh` as current dependencies. |
| User-owned files (presence only) | `test -e` again reported **absent** for `$HOME/.config/wezterm/wezterm.lua`, `$HOME/.wezterm.lua`, `$HOME/.config/contour/contour.yml` and `$HOME/.config/contour/contour.yaml`. `command -v wezterm` and `command -v contour` also reported absent from this process's PATH. Other config paths and installation locations were not searched; no config contents or secrets were read. |

## Pins, prerequisites and verification limits

`desktop/upstream.lock.json:1-22` pins ARXANT
`9514eba5052dcb6bc11f476a79986d53d7708570`, Ghostty v1.4.0
`83fb95624b0439ee660c2679b43b38c8b63769cd`, Rio v0.5.30
`72e05649327a941373bf61eda587a6ac8f80209d`, plus local snapshot hashes.
`git cat-file -e "$id^{commit}"` found the ARXANT object, **not** either Ghostty or Rio object in
this checkout. Their pinned objects are reported as present in the local bare stores at
`$HOME/.cache/terminal-provenance/{ghostty,rio}.git` by
`docs/design/terminal-at01-provenance.md:48-69`; that observation was not re-run here. The offline
`sha256-path-mode-content-v1` procedure in
`desktop/README.md:29-105`, run read-only for the ARXANT materialization, previously returned 1,165
files, 3 symlinks and
`8283eeaf69d6168dd1084f079508505ce81600fd51b5ccfa968a9f08d71bd479`, matching its lock value; a lock
match by itself does not prove upstream identity. Ghostty's current ignored tree is a patched and
generated snapshot whose fingerprint differs from its pinned archive (seven modified source files,
20,181 additional entries; `terminal-at01-provenance.md:18-34`), so neither current vendor hash was
re-verified here. Do not equate the labels in the lock, a successful upstream build, or archive-path
agreement with authenticated present-tree commit IDs.

Read-only host commands and observed results (bounded, re-run this session):

- `rustc --version` and `cargo --version`: both 1.99.1 on PATH. `command -v zig` is absent, while
  `$HOME/.local/opt/zig-0.17.0/bin/zig version` returns `0.17.0`. `command -v blueprint-compiler`
  resolves `/usr/bin/blueprint-compiler` at **0.16.0**, below the `>= 0.20.0` the optional build
  requires (`scripts/build_terminal.sh:57-86`); the versioned
  `$HOME/.local/opt/blueprint-compiler-0.20.0/bin/blueprint-compiler` reports `0.20.0` and is the
  path that build would select. `pkg-config --modversion gtk4 gtk+-3.0
  vulkan` returned 4.18.6, 3.24.49 and 1.4.309. This checks available development metadata, not
  link or runtime integration.
- Environment **presence/non-secret values**: `XDG_SESSION_TYPE=x11`, `XDG_CURRENT_DESKTOP=KDE`,
  `DISPLAY` set, `WAYLAND_DISPLAY` unset. Bounded `timeout 15s vulkaninfo --summary` enumerated
  Vulkan instance 1.4.309 with two identical `0x10de:0x1381` NVIDIA GeForce GTX 750 entries
  (driver 550.163.01, API 1.3.277, shared device UUID) plus llvmpipe
  (Mesa 25.0.7-2+deb13u1, LLVM 19.1.7, API 1.4.305). `timeout 15s glxinfo -B` connected to `:0`,
  reported direct rendering, NVIDIA GeForce GTX 750/PCIe/SSE2 and OpenGL core 4.6.0 (550.163.01).
  These enumerate devices and contexts only: no offscreen-frame latency, extension/export-import,
  DMA-BUF, fence, loss recovery, Wayland or visual parity was measured.

## Reproducible validation and remaining gates

Two bounded build directories from earlier work exist and are **not** interchangeable with a
current result:

- `build-at00-evidence-66420ee` (`meson-logs` timestamped 2026-11-16T22:46Z): `meson setup`
  succeeded (264 targets) and a separate-dir `make BUILD_DIR=... tests` built, then exited **2**
  with **335 passed, 1 failed, 336 total**, no skipped or timed-out tests. The failure was
  `e2e/aimem_capture` (`tests/e2e/test_aimem_capture.py:314-330`): the requested UTF-8 memory page
  was not returned and the tool result said `QIHSE memory is not available`. No retry was used to
  erase it, and its root cause was not established: the fixture drives a mock QIHSE server
  (`capture_fixture`), so the failure is an ARXANT memory-client/config regression candidate rather
  than proof that a live QIHSE service was down. It is distinct from graphics qualification. This
  number is **historical**; the tree has changed since.
- `build-at00-recheck-20260630` (Meson logs 2026-11-17T06:54-06:58Z), planned **338** tests at that
  configuration. Its `testlog.json` holds **330** records (329 exit-0, 1 `FAIL`), and
  `testlog.txt` stops at **163/338** with **no** final summary line, so the run was interrupted and
  produced **no** complete suite verdict. The single recorded failure was
  `tools/code_mode_baseline` (`tests/meson.build:633`, `tests/tools/test_bench_code_mode.py:29`):
  `PermissionError: [Errno 13] ... build/arxant` while that hardcoded default binary was being
  relinked (`build/arxant` mtime 06:58, mode `0700` and executable now). That points at a concurrent
  `build/` rebuild rather than a source defect, but no source-linked cause was established and the
  failure was not re-run. This interrupted run provided no complete-suite verdict.
- A later full `make tests BUILD_DIR=build-at00-recheck-20260630` completed after 8m42s against a
  changed shared source tree: build passed, **338/340 tests passed**, with one failure and one
  timeout (`meson-logs/testlog.txt`). `e2e/repl_smoke` failed its scoped memory-forget case:
  two `AIMEM CAPABILITIES` probes and two `FORGET-SCOPED-RECEIPT` calls were observed where one
  was expected; this is separate from desktop graphics. `terminal/fork_launch` timed out after
  30s during concurrent host-control work: `tests/terminal/test_fork_launch.c:294` compared a
  corrupted expected launch ID with the actual receipt, `:317` failed to send a status response,
  and `:330` found an unsuccessful child exit. After an owner-side fix preserved the launch ID,
  focused `terminal/fork_launch` passed 1/1 in 6.05s from the same isolated build directory;
  no full-suite rerun followed at that point. The scoped memory-forget failure was
  nondeterministic and its ownership race remains unresolved; non-mocked host acceptance is still
  required.
- A subsequent fresh `meson setup build-at00-sub2-20261117 -Dremote_host=enabled` and
  `make tests BUILD_DIR=build-at00-sub2-20261117` built and passed **345/345** registered tests
  (0 failures, skips or timeouts; 9m18s total) on 2026-11-17. This does not prove that the earlier
  double-send race was fixed: the shared tree was changing, and a passing interleaving is not an
  idempotency guarantee. The test logs inherited credential-bearing environment variables; only
  this newly created build directory and its log directory were restricted to mode `0700`, and
  `testlog.{txt,json}` to `0600`. Do not quote their environment header in disclosures.

The old `docs/design/terminal-local-baseline.md:3-9,20,40-46,89-93` cites 331/331 CLI tests as
*prior* task reports, not a present result, and states that the vendor trees were absent, WezTerm
config present, `zig`/GTK4 dev unavailable and the desktop build a nonzero stub. Those claims are
stale or contradicted by the bounded current observations above (vendor trees present, WezTerm
config absent, `zig` available locally, GTK4.18 dev metadata available); do not silently promote its
prior numbers. `docs/terminal-migration.md:42-48` still describes a missing `--restore-generation`
parser and attachment: rechecked now, `src/base/cli.c` parses only `--restore-tab` (`:51,387,548`)
and `terminal_restore_open` has no caller outside its definition
(`src/store/terminal_restore.c:220`), so the same gap stands and the concurrent checkout should be
rechecked at acceptance.

No graphics timing benchmark or native terminal launch was run: the renderer source and X11 handoff
test are concurrently dirty, and a shared output or GUI result would not establish a reproducible
pinned benchmark. Keep graphics performance **unknown**, with device enumeration and the prior
Ghostty/Rio build and GTK handoff reports (`docs/design/terminal-source-audit.md:11-40`,
`desktop/README.md:79-105,116-124`) explicitly separate. AT-00 still needs a settled source
snapshot, current Ghostty/Rio content/commit provenance, a repeatable CLI suite from that settled
source snapshot, an isolated graphics measurement protocol, and non-mocked host/restore acceptance
before any AT-04/AT-06 cutover. `ROADMAP.md:1146-1174` and `docs/terminal-migration.md:90-125`
define later gates; this document checks none of their boxes.
