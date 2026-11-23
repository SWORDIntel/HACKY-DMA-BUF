# Local terminal baseline (D0)

Observed in the shared ARXANT checkout and on this workstation; this is an inventory, not a
renderer implementation, a graphics benchmark, or a migration sign-off. The existing untracked
`docs/design/ARXANT_TERMINAL_LINUX_SPEC.md` is a proposal, not production source: its target and
release boundaries are in lines 1–44. Its ARXANT/Ghostty/Rio reference commits are documented at
lines 46–59, but their presence and revisions were **not** verified as local source checkouts here.
No `Ghostty`, `ghostty`, `Rio`, `rio`, `vendor/ghostty`, or `vendor/rio` directory was found at the
repository root in the local path probe; do not treat the specification's pins as installed inputs.

## Checkout inventory and ownership

| Class | Tracked/untracked inventory and evidence |
| --- | --- |
| Active WezTerm runtime | Tracked `src/terminal/wezterm.c:20-45` gates OSC status/progress on terminal identity, TTY and tmux; `src/agent/agent.c:2665,2761-2769` invokes turn-status updates. `src/tools/wezterm_tool.c:16-45` provides the guarded CLI pane tool, advertised in `src/agent/tool_metadata.c:71` and routed in `src/agent/tool_router.c:64`. `src/base/config.c:342-349` registers `wezterm` and `wezterm.control`. These are current production dependencies, not removable D0 leftovers. |
| Active launch and restore | Tracked `src/terminal/fork_launch.c:20-29,77-150` selects `wezterm cli spawn` in a pane or `wezterm start` outside one; `/fork` calls and user-facing tab/window choice appear in `src/ui/slash.c:994`. `src/store/terminal_restore.c:269` validates terminal adapters. `scripts/terminal_restore.py:22,285-326` has WezTerm and XFCE adapters and an explicit installer; `scripts/wezterm_restore.lua:2-13` is the dedicated WezTerm startup config, not the user's config. `src/tools/ops.py:2991-3022,3069-3085` and `src/tools/ops.c:1207-1209` expose optional workflow log panes. |
| Active build/install and tests | `meson.build:268-270,319` compiles the WezTerm status, fork and tool sources; `tests/meson.build:187-190,230` registers their C tests. Tracked `tests/terminal/test_wezterm.c`, `tests/terminal/test_fork_launch.c`, `tests/tools/test_wezterm_tool.c`, `tests/test_terminal_restore.c`, `tests/test_terminal_restore.py`, `tests/test_terminal_restore_adapters.py`, `tests/tools/test_ops.py`, and `tests/e2e/test_fork_detached.py` cover distinct status, launch, restore and workflow behaviors (for example `tests/tools/test_ops.py:1104-1118`). `scripts/install.sh:1-7,20-30` builds ARXANT but describes terminal integration as runtime-only; the terminal is not an install prerequisite. |
| Transitional docs/config | `docs/wezterm.md:3-30` documents the optional runtime host and user-owned config; `docs/wezterm.md:32-90` describes opt-in exact-session recovery and explicitly says a real reboot/login test is outstanding. `docs/configuration.md:375-376` exposes the current settings. `docs/session-continuity-spec.md:377-418` contains recovery requirements, not proof of completed desktop integration. `ROADMAP.md:1125-1165` defines D0–D6 migration gates; the untracked design specification proposes a replacement but does not cut over production. Preserve these contracts until replacement tests pass. |
| Historical Contour | `CHANGELOG.md:654-656` records replacing Contour with optional WezTerm. Older `CHANGELOG.md:888,911,923-930,993-999` mentions former Contour send/event/install/tool behavior; these are historical records, not an active build or install contract. A bounded source/scripts/tests/docs/build inventory found no Contour production source, adapter, test, or tracked `docs/contour.md` / `scripts/install_contour.sh`; do not resurrect old references as dependencies or rewrite history. |
| User-owned / out of checkout | `$HOME/.config/wezterm/wezterm.lua` exists; `$HOME/.wezterm.lua`, `$HOME/.config/contour/contour.yml`, and `$HOME/.config/contour/contour.yaml` were absent in the checked locations. Their contents were not inspected or modified. `docs/wezterm.md:29-30` and `scripts/terminal_restore.py:305-326` distinguish managed adapter copies from user terminal config/autostart. Other user config locations were not exhaustively searched. |

The checkout was already dirty before D0: many tracked changes (including `CHANGELOG.md`,
`ROADMAP.md`, terminal-adjacent `src/agent/agent.c`, and tests) and untracked design work were
present. This inventory did not attribute those edits to D0 or modify them. Source citations refer
to the working checkout, not a clean commit. The CodeGraph index was stale, so the inventory used
current source/registration and a bounded `git ls-files`/untracked-file listing instead.

## Local host capability snapshot

- Active `loginctl` session: `Type=x11`, `Desktop=KDE`, `State=active`; environment:
  `XDG_SESSION_TYPE=x11`, `DISPLAY=:0`, `XDG_CURRENT_DESKTOP=KDE`, no
  `WAYLAND_DISPLAY`. `xdpyinfo` connected to X.Org 21.1.16. `plasmashell`, `kwin_x11`,
  and `Xorg` were on PATH. This verifies an accessible X11 session, not Wayland qualification.
- `vulkaninfo --summary` enumerated NVIDIA GeForce GTX 750, NVIDIA 550.163.01,
  Vulkan API 1.3.277, and software llvmpipe (Mesa 25.0.7, API 1.4.305). Instance
  version was 1.4.309. Enumeration alone does not prove required extensions, DMA-BUF export/import,
  synchronization, GTK presentation, or usable offscreen rendering.
- `glxinfo -B` reported direct rendering, NVIDIA GeForce GTX 750, NVIDIA 550.163.01,
  OpenGL core 4.6 and OpenGL ES 3.2. No rendering workload or latency measurements ran.
- GTK runtime `libgtk-4-1:amd64` 4.18.6+ds-2 was installed; `pkg-config gtk4` failed
  (development `.pc` unavailable). `pkg-config gtk+-3.0` returned 3.24.49.
  `rustc --version` and `cargo --version` returned 1.99.1, although Debian's
  `dpkg-query` listed 1.85.1 packages; the PATH toolchain takes precedence. `zig` and
  `contour` were absent on PATH, with no matching Debian packages in the checked package query.
  `wezterm` on PATH was `$HOME/.local/bin/wezterm`, version `20261026-082628-e68a8ec2`;
  the Debian package query found no `wezterm` package. No compiler/GTK application build was tried.

## Validation boundary

The assignment reports an earlier **331/331 CLI tests passing and lint passing**; that is
prior-run evidence supplied with the task, **not independently re-run or verified at this D0
snapshot**. The checkout is changing concurrently, so that count must not be presented as a
current baseline guarantee. No graphics benchmarks were run. The existing `build` and
`build-asan` directories were observed but not rebuilt, and no other file was changed for this
inventory. D0 documentation validation should check this file's whitespace and cited paths;
full CLI tests/lint and desktop integration gates remain for an isolated, coordinated validation
run after the moving checkout settles (`ROADMAP.md:1160-1165`).

## D1 upstream-build evidence

This later local build supersedes only D0's *host prerequisite / no upstream build* observation,
not its historical inventory or the ARXANT desktop integration gate. Zig 0.17.0 came from
<https://ziglang.org/download/0.17.0/zig-0.17.0.tar.xz> (SHA-256
`b6c7f1728f043700d6529bac980800792f824256a9d2f1839b3d62beed0b8abd`). A native
CMake stage3 build used Debian LLVM 22.1.8 and an explicit native libc configuration with
`sys_include_dir=/usr/include/x86_64-linux-gnu`. The installed
`/home/john/.local/opt/zig-0.17.0/bin/zig` reports `0.17.0`. GTK4 4.18.6,
libadwaita 1.7.6 and gtk4-layer-shell 1.0.4 were installed via apt.

The user-local Blueprint compiler was built from upstream tag `v0.20.0`, peeled commit
`aa5298cc1677cf855bd61f9671607362bd203f4f`, and reports `0.20.0`. With its bin directory
prepended to `PATH`, the ignored Ghostty v1.4.0 source tree built with:

```sh
cd desktop/vendor/ghostty
env -u CMAKE_PREFIX_PATH -u PKG_CONFIG_PATH \
  PATH="/home/john/.local/opt/blueprint-compiler-0.20.0/bin:$PATH" \
  ZIG_GLOBAL_CACHE_DIR=/home/john/.local/build/ghostty-v1.4.0/global-cache \
  /home/john/.local/opt/zig-0.17.0/bin/zig build -j4 \
  -Doptimize=Debug -Dcpu=baseline -Dapp-runtime=gtk -Dversion-string=1.4.0 \
  --libc /home/john/.local/build/zig-0.17.0/native-libc.txt \
  --prefix /home/john/.local/build/ghostty-v1.4.0/out \
  --cache-dir /home/john/.local/build/ghostty-v1.4.0/cache
```

Inherited stale `CMAKE_PREFIX_PATH` and `PKG_CONFIG_PATH` entries were omitted so CMake and
pkg-config used the intended installed dependencies. The explicit Zig `--libc` file was needed
because Zig autodetected `sys_include_dir` incorrectly. The installed
`/home/john/.local/build/ghostty-v1.4.0/out/bin/ghostty --version` reports a GTK runtime,
OpenGL renderer and X11/Wayland enabled. Compilation does **not** prove the ignored source tree
matches the pinned Ghostty commit. It does not establish ARXANT GTK/Vulkan integration, an
ARXANT desktop executable, or launch acceptance; `scripts/build_terminal.sh build` remains a
nonzero, explicit integration gate.
