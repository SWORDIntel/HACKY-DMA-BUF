"""The optional terminal path is explicit, offline when building, and never installs."""

import json
import os
import shutil
import subprocess
from pathlib import Path

import pytest

ROOT = Path(__file__).resolve().parents[1]
PIN = "83fb95624b0439ee660c2679b43b38c8b63769cd"


def executable(path, body):
    path.write_text("#!/bin/sh\nset -eu\n" + body)
    path.chmod(0o755)


@pytest.fixture
def terminal(tmp_path):
    root = tmp_path / "project"
    (root / "scripts").mkdir(parents=True)
    (root / "src").mkdir()
    shutil.copyfile(ROOT / "scripts/build_terminal.sh", root / "scripts/build_terminal.sh")
    executable(root / "scripts" / "build_terminal_host.sh", '''
printf 'host archive %s\\n' "$BUILD_DIR" >> "$CALLS"
mkdir -p "$BUILD_DIR"
: > "$BUILD_DIR/libterminal_host.a"
''')
    (root / "desktop" / "vendor" / "ghostty").mkdir(parents=True)
    (root / "desktop" / "vendor" / "rio" / "sugarloaf").mkdir(parents=True)
    (root / "desktop" / "renderer").mkdir(parents=True)
    (root / "desktop" / "theme").mkdir(parents=True)
    (root / "desktop" / "theme" / "report-red.css").write_text("/* red */\n")
    (root / "desktop" / "theme" / "report-steel.css").write_text("/* steel */\n")
    (root / "desktop" / "vendor" / "ghostty" / "build.zig").write_text("vendor sentinel\n")
    (root / "desktop" / "vendor" / "rio" / "sugarloaf" / "Cargo.toml").touch()
    (root / "desktop" / "renderer" / "Cargo.toml").touch()
    (root / "desktop" / "renderer" / "arxant_renderer.zig").touch()
    (root / "desktop" / "upstream.lock.json").write_text(json.dumps({
        "schema_version": 1,
        "sources": {"ghostty": {
            "url": "https://github.com/ghostty-org/ghostty.git", "commit": PIN
        }},
    }))
    bin_dir = tmp_path / "bin"
    bin_dir.mkdir()
    log = tmp_path / "calls"
    executable(bin_dir / "cargo", '''printf 'cargo %s\\n' "$*" >> "$CALLS"
if [ "${1:-}" = build ]; then
    [ "${FAIL_CARGO_BUILD:-0}" = 0 ] || exit 17
    mkdir -p "$CARGO_TARGET_DIR/release"
    : > "$CARGO_TARGET_DIR/release/libarxant_renderer.a"
fi
''')
    (root / "scripts" / "stage_ghostty.py").write_text('''#!/usr/bin/env python3
import os
from pathlib import Path
import sys

with open(os.environ["CALLS"], "a") as calls:
    calls.write("stage " + " ".join(sys.argv[1:]) + "\\n")
if os.environ.get("FAIL_STAGE") == "1":
    sys.exit(20)
output = Path(sys.argv[sys.argv.index("--output") + 1])
output.mkdir()
(output / "build.zig").touch()
''')
    executable(bin_dir / "zig", '''[ -f "$PWD/build.zig" ]
printf 'zig cwd=%s global-cache=%s %s\\n' "$PWD" "$ZIG_GLOBAL_CACHE_DIR" "$*" >> "$CALLS"
case " $* " in
*' --fetch=all '*)
    mkdir -p "$ZIG_GLOBAL_CACHE_DIR"
    printf 'prepared dependency' > "$ZIG_GLOBAL_CACHE_DIR/prepared-marker"
    while [ "$#" -gt 0 ]; do
        if [ "$1" = --cache-dir ]; then
            mkdir -p "$2"
            printf 'prepared dependency' > "$2/prepared-marker"
            break
        fi
        shift
    done
    exit 0
    ;;
esac
for arg in "$@"; do
    case $arg in
    -Darxant-renderer-lib=?*)
        renderer_lib=${arg#-Darxant-renderer-lib=}
        [ -f "$renderer_lib" ] || {
            printf 'zig: renderer library missing from cwd %s: %s\\n' "$PWD" "$renderer_lib" >&2
            exit 21
        }
        ;;
    esac
done
[ "${FAIL_ZIG:-0}" = 0 ] || exit 18
[ "${SKIP_ZIG_OUTPUT:-0}" = 0 ] || exit 0
while [ "$#" -gt 0 ]; do
    if [ "$1" = --prefix ]; then
        mkdir -p "$2/bin"
        : > "$2/bin/ghostty"
        chmod 0755 "$2/bin/ghostty"
        break
    fi
    shift
done
''')
    executable(bin_dir / "unshare", '''printf 'unshare %s\\n' "$*" >> "$CALLS"
[ "${FAIL_UNSHARE:-0}" = 0 ] || exit 19
shift
if [ "${1:-}" = -- ]; then shift; fi
"$@"
''')
    executable(bin_dir / "rustc", '''printf 'host: x86_64-unknown-linux-gnu\\n'
''')
    executable(bin_dir / "blueprint-compiler", '''printf 'blueprint-compiler 0.20.0\\n'
''')
    executable(bin_dir / "git", '''printf 'git %s\\n' "$*" >> "$CALLS"
case " $* " in *' fetch '*) exit 19 ;; esac
''')
    env = os.environ.copy()
    env.update({
        "PATH": str(bin_dir) + os.pathsep + env["PATH"],
        "HOME": str(tmp_path / "home"),
        "BUILD_DIR": str(tmp_path / "build"),
        "CALLS": str(log),
        "ZIG_BIN": str(bin_dir / "zig"),
        "BLUEPRINT_COMPILER": str(bin_dir / "blueprint-compiler"),
        "GHOSTTY_OBJECTS": str(tmp_path / "objects"),
    })

    (tmp_path / "objects" / "objects").mkdir(parents=True)
    (tmp_path / "objects" / "HEAD").write_text("ref: refs/heads/main\n")

    def run(*args, **overrides):
        return subprocess.run(["sh", str(root / "scripts/build_terminal.sh"), *args],
                              env={**env, **overrides}, capture_output=True, text=True,
                              timeout=20, check=False)

    return root, log, run


def test_prepare_only_fetches_locked_dependencies(terminal):
    root, log, run = terminal
    result = run("prepare")
    assert result.returncode == 0, result.stderr
    calls = log.read_text()
    assert "cargo fetch" in calls and "--locked" in calls
    assert "--target x86_64-unknown-linux-gnu" in calls
    assert "zig cwd=" in calls and " build " in calls and "--fetch=all" in calls
    assert calls.index("stage ") < calls.index("cargo fetch") < calls.index("zig cwd=")
    assert "--objects " + str(root.parent / "objects") in calls
    assert "--build-dir " + str(root.parent / "build") in calls
    assert "zig cwd=" + str(root.parent / "build" / ".ghostty-run.") in calls
    assert "global-cache=" + str(root.parent / "build" / "zig-global-cache") in calls
    assert not list((root.parent / "build").glob(".ghostty-run.*"))
    assert (root / "desktop" / "vendor" / "ghostty" / "build.zig").read_text() == "vendor sentinel\n"
    assert "-Drenderer=arxant" in calls
    assert "-Darxant-renderer-module=" + str(root / "desktop/renderer/arxant_renderer.zig") in calls
    assert "unshare" not in calls and "cargo build" not in calls
    assert not (root.parent / "build" / "out" / "bin" / "arxant-terminal").exists()


@pytest.mark.parametrize("path_kind", ["relative", "absolute", "default"])
def test_prepared_zig_caches_survive_stage_cleanup(terminal, path_kind):
    root, log, run = terminal
    global_cache = root / "zig caches" / "global"
    local_cache = root / "zig caches" / "local"
    if path_kind == "relative":
        global_value = str(global_cache.relative_to(root))
        local_value = str(local_cache.relative_to(root))
    elif path_kind == "absolute":
        global_value, local_value = str(global_cache), str(local_cache)
    else:
        global_value = local_value = ""
        global_cache = root.parent / "build" / "zig-global-cache"
        local_cache = root.parent / "build" / "zig-cache"
    result = run("prepare", ZIG_GLOBAL_CACHE_DIR=global_value, ZIG_CACHE_DIR=local_value)
    assert result.returncode == 0, result.stderr
    assert not list((root.parent / "build").glob(".ghostty-run.*"))
    for cache in (global_cache, local_cache):
        assert (cache / "prepared-marker").read_text() == "prepared dependency"
    calls = log.read_text()
    assert "global-cache=" + str(global_cache) in calls
    assert "--cache-dir " + str(local_cache) in calls


@pytest.mark.parametrize("relative", [True, False])
def test_explicit_zig_libc_path_is_absolute(terminal, relative):
    root, log, run = terminal
    libc = root / "zig config" / "native-libc.txt"
    libc.parent.mkdir()
    libc.touch()
    value = str(libc.relative_to(root)) if relative else str(libc)
    result = run("prepare", ZIG_LIBC_FILE=value)
    assert result.returncode == 0, result.stderr
    assert "--libc " + str(libc) + " --prefix " in log.read_text()
    assert not list((root.parent / "build").glob(".ghostty-run.*"))


def test_build_is_offline_and_stages_wrapper_unverified(terminal):
    root, log, run = terminal
    result = run("build")
    assert result.returncode == 0, result.stderr
    assert "runtime GTK X11/Wayland acceptance: UNVERIFIED" in result.stdout
    calls = log.read_text()
    assert "unshare -Urn true" in calls
    assert "git " not in calls and "cargo fetch" not in calls
    assert "global-cache=" + str(root.parent / "build" / "zig-global-cache") in calls
    assert "--cache-dir " + str(root.parent / "build" / "zig-cache") in calls
    assert "--prefix " + str(root.parent / "build" / "out") in calls
    assert "unshare -Urn -- env" in calls
    assert "cargo build" in calls and "--frozen" in calls
    assert "zig cwd=" in calls and " build " in calls and "--fetch=all" not in calls
    assert calls.index("stage ") < calls.index("cargo build") < calls.index("zig cwd=")
    assert "zig cwd=" + str(root.parent / "build" / ".ghostty-run.") in calls
    assert not list((root.parent / "build").glob(".ghostty-run.*"))
    assert (root / "desktop" / "vendor" / "ghostty" / "build.zig").read_text() == "vendor sentinel\n"
    assert (root.parent / "build" / "out" / "bin" / "ghostty").exists()
    wrapper = root.parent / "build" / "out" / "bin" / "arxant-terminal"
    assert wrapper.exists() and not wrapper.is_symlink()
    assert (root.parent / "build" / "out" / "share" / "arxant-terminal" / "themes" / "report-red.css").exists()
    assert (root.parent / "build" / "out" / "share" / "arxant-terminal" / "themes" / "report-steel.css").exists()


def test_missing_theme_fails_build(terminal):
    root, _, run = terminal
    (root / "desktop" / "theme" / "report-red.css").unlink()
    result = run("build")
    assert result.returncode != 0
    assert "missing theme file" in result.stderr
    assert not (root.parent / "build" / "out" / "bin" / "arxant-terminal").exists()


def test_relative_cargo_target_dir_is_anchored_from_project_root(terminal):
    root, log, run = terminal
    result = run("build", CARGO_TARGET_DIR="relative-target")
    assert result.returncode == 0, result.stderr
    assert "renderer library missing" not in result.stderr
    calls = log.read_text()
    anchored = root / "relative-target" / "release" / "libarxant_renderer.a"
    assert anchored.exists()
    assert "-Darxant-renderer-lib=" + str(anchored) in calls
    assert (root.parent / "build" / "out" / "bin" / "ghostty").exists()
    assert (root.parent / "build" / "out" / "bin" / "arxant-terminal").exists()
    assert not list((root.parent / "build").glob(".ghostty-run.*"))


def test_absolute_cargo_target_dir_reaches_zig_verbatim(terminal):
    root, log, run = terminal
    target = root / "absolute-target"
    result = run("build", CARGO_TARGET_DIR=str(target))
    assert result.returncode == 0, result.stderr
    assert "renderer library missing" not in result.stderr
    assert "-Darxant-renderer-lib=" + str(target / "release" / "libarxant_renderer.a") in log.read_text()


@pytest.mark.parametrize("action", ["prepare", "build"])
def test_vendor_ghostty_is_not_required(terminal, action):
    root, log, run = terminal
    shutil.rmtree(root / "desktop" / "vendor" / "ghostty")
    result = run(action)
    assert result.returncode == 0, result.stderr
    assert "zig cwd=" + str(root.parent / "build" / ".ghostty-run.") in log.read_text()
    assert not list((root.parent / "build").glob(".ghostty-run.*"))


def test_default_ghostty_objects_location(terminal):
    root, log, run = terminal
    default = root.parent / "home" / ".cache" / "terminal-provenance" / "ghostty.git"
    shutil.copytree(root.parent / "objects", default)
    result = run("prepare", GHOSTTY_OBJECTS="")
    assert result.returncode == 0, result.stderr
    assert "--objects " + str(default) in log.read_text()


def test_each_invocation_uses_a_new_stage(terminal):
    root, log, run = terminal
    for _ in range(2):
        result = run("prepare")
        assert result.returncode == 0, result.stderr
        assert not list((root.parent / "build").glob(".ghostty-run.*"))
    stages = [line.split("--output ", 1)[1] for line in log.read_text().splitlines()
              if line.startswith("stage ")]
    assert len(stages) == 2 and stages[0] != stages[1]


def test_failed_offline_cargo_stops_before_zig(terminal):
    _, log, run = terminal
    result = run("build", FAIL_CARGO_BUILD="1")
    assert result.returncode != 0
    assert "--frozen" in log.read_text()
    assert "zig cwd=" not in log.read_text()
    assert not list((log.parent / "build").glob(".ghostty-run.*"))


def test_unavailable_network_isolation_stops_before_cargo(terminal):
    _, log, run = terminal
    result = run("build", FAIL_UNSHARE="1")
    assert result.returncode != 0
    assert "network namespace" in result.stderr
    assert "cargo build" not in log.read_text()
    assert "zig cwd=" not in log.read_text()
    assert not list((log.parent / "build").glob(".ghostty-run.*"))


def test_failed_zig_stops_without_alias(terminal):
    root, log, run = terminal
    result = run("build", FAIL_ZIG="1")
    assert result.returncode != 0
    assert "zig cwd=" in log.read_text()
    assert not list((root.parent / "build").glob(".ghostty-run.*"))
    assert not (root.parent / "build" / "out" / "bin" / "arxant-terminal").exists()


def test_successful_zig_without_ghostty_executable_fails(terminal):
    root, log, run = terminal
    result = run("build", SKIP_ZIG_OUTPUT="1")
    assert result.returncode != 0
    assert "without a Ghostty GTK executable" in result.stderr
    assert "zig cwd=" in log.read_text()
    assert not list((root.parent / "build").glob(".ghostty-run.*"))
    assert not (root.parent / "build" / "out" / "bin" / "arxant-terminal").exists()


def test_incompatible_explicit_blueprint_stops_before_build(terminal):
    root, log, run = terminal
    compiler = root.parent / "bin" / "blueprint-compiler"
    executable(compiler, "printf 'blueprint-compiler 0.16.0\\n'\n")
    result = run("build", BLUEPRINT_COMPILER=str(compiler))
    assert result.returncode != 0
    assert "incompatible blueprint-compiler" in result.stderr
    assert not log.exists()


@pytest.mark.parametrize("action", ["prepare", "build"])
def test_missing_arxant_module_stops_before_staging(terminal, action):
    root, log, run = terminal
    (root / "desktop/renderer/arxant_renderer.zig").unlink()
    result = run(action)
    assert result.returncode != 0
    assert "ARXANT renderer module not found" in result.stderr
    assert not log.exists()
    assert not list((root.parent / "build").glob(".ghostty-run.*"))


def test_missing_source_stops_before_tools(terminal):
    root, log, run = terminal
    (root / "desktop" / "vendor" / "rio" / "sugarloaf" / "Cargo.toml").unlink()
    result = run("build")
    assert result.returncode != 0
    assert "sources rio" in result.stderr
    assert not log.exists()


@pytest.mark.parametrize("action", ["prepare", "build"])
def test_missing_local_objects_stops_before_staging_or_build(terminal, action):
    root, log, run = terminal
    result = run(action, GHOSTTY_OBJECTS=str(root.parent / "missing"))
    assert result.returncode != 0
    assert "local bare Ghostty object store missing" in result.stderr
    assert not log.exists()
    assert not list((root.parent / "build").glob(".ghostty-run.*"))


@pytest.mark.parametrize("action", ["prepare", "build"])
def test_failed_staging_stops_before_cargo_or_zig(terminal, action):
    root, log, run = terminal
    result = run(action, FAIL_STAGE="1")
    assert result.returncode != 0
    assert "stage " in log.read_text()
    assert "cargo " not in log.read_text() and "zig cwd=" not in log.read_text()
    assert not list((root.parent / "build").glob(".ghostty-run.*"))
    assert (root / "desktop" / "vendor" / "ghostty" / "build.zig").read_text() == "vendor sentinel\n"


def test_existing_vendor_is_never_overwritten(terminal):
    root, log, run = terminal
    result = run("sources", "ghostty")
    assert result.returncode != 0
    assert "refusing to overwrite" in result.stderr
    assert (root / "desktop" / "vendor" / "ghostty" / "build.zig").exists()
    assert not log.exists() or "fetch" not in log.read_text()


def test_source_fetch_uses_only_locked_commit(terminal):
    root, log, run = terminal
    shutil.rmtree(root / "desktop" / "vendor" / "ghostty")
    result = run("sources", "ghostty")
    assert result.returncode != 0
    calls = log.read_text()
    assert "--no-tags --depth=1 https://github.com/ghostty-org/ghostty.git " + PIN in calls
    assert "v1.4.0" not in calls
    assert not (root / "desktop" / "vendor" / "ghostty").exists()


def test_build_never_installs_into_prefix_or_home(terminal, tmp_path):
    _, _, run = terminal
    prefix = tmp_path / "prefix"
    home_local = tmp_path / "home" / ".local"
    result = run("build", PREFIX=str(prefix))
    assert result.returncode == 0, result.stderr
    assert not prefix.exists()
    assert not home_local.exists()


def test_install_requires_staged_build(terminal, tmp_path):
    _, _, run = terminal
    prefix = tmp_path / "prefix"
    result = run("install", "--prefix", str(prefix))
    assert result.returncode != 0
    assert "staged terminal binary missing" in result.stderr
    assert not prefix.exists()


def test_install_and_uninstall_with_manifest_and_untouched_defaults(terminal, tmp_path):
    root, _, run = terminal
    assert run("build").returncode == 0

    home = tmp_path / "home"
    xdg_config = home / ".config"
    xdg_data = home / ".local" / "share"
    (xdg_config / "wezterm").mkdir(parents=True)
    (xdg_data / "applications").mkdir(parents=True)
    wezterm_cfg = xdg_config / "wezterm" / "wezterm.lua"
    xdg_terminals = xdg_config / "xdg-terminals.list"
    mimeapps = xdg_config / "mimeapps.list"
    desktop_entry = xdg_data / "applications" / "org.example.Terminal.desktop"
    wezterm_cfg.write_text("-- existing wezterm config\n")
    xdg_terminals.write_text("Alacritty.desktop\n")
    mimeapps.write_text("[Default Applications]\n")
    desktop_entry.write_text("[Desktop Entry]\nName=Existing\n")

    prefix = tmp_path / "prefix"
    (prefix / "bin").mkdir(parents=True)
    unrelated_bin = prefix / "bin" / "keep-me"
    unrelated_bin.write_text("#!/bin/sh\n")

    res = run("install", "--prefix", str(prefix), XDG_CONFIG_HOME=str(xdg_config),
              XDG_DATA_HOME=str(xdg_data))
    assert res.returncode == 0, res.stderr

    installed_wrapper = prefix / "bin" / "arxant-terminal"
    installed_bin = prefix / "libexec" / "arxant-terminal-bin"
    theme_red = prefix / "share" / "arxant-terminal" / "themes" / "report-red.css"
    theme_steel = prefix / "share" / "arxant-terminal" / "themes" / "report-steel.css"
    manifest_path = prefix / "share" / "arxant-terminal" / ".install-manifest.json"

    for path in (installed_wrapper, installed_bin, theme_red, theme_steel, manifest_path):
        assert path.is_file(), f"missing installed artifact: {path}"
    assert os.access(installed_wrapper, os.X_OK)
    assert os.access(installed_bin, os.X_OK)
    assert 'exec "$prefix/libexec/arxant-terminal-bin"' in installed_wrapper.read_text()
    assert theme_red.read_text() == "/* red */\n"
    assert theme_steel.read_text() == "/* steel */\n"

    manifest = json.loads(manifest_path.read_text())
    assert manifest["schema_version"] == 1
    assert [f["path"] for f in manifest["files"]] == [
        "libexec/arxant-terminal-bin",
        "bin/arxant-terminal",
        "share/arxant-terminal/themes/report-red.css",
        "share/arxant-terminal/themes/report-steel.css",
    ]
    assert all(f["backup"] is None for f in manifest["files"])

    # Default terminal configs and unrelated files remain completely untouched.
    assert wezterm_cfg.read_text() == "-- existing wezterm config\n"
    assert xdg_terminals.read_text() == "Alacritty.desktop\n"
    assert mimeapps.read_text() == "[Default Applications]\n"
    assert desktop_entry.read_text() == "[Desktop Entry]\nName=Existing\n"
    assert not (xdg_data / "applications" / "arxant-terminal.desktop").exists()
    assert unrelated_bin.read_text() == "#!/bin/sh\n"

    # Uninstall removes only manifest-recorded files and empty directories it created.
    un = run("uninstall", "--prefix", str(prefix))
    assert un.returncode == 0, un.stderr
    for path in (installed_wrapper, installed_bin, theme_red, theme_steel, manifest_path):
        assert not path.exists()
    assert not (prefix / "libexec").exists()
    assert not (prefix / "share").exists()
    assert (prefix / "bin").is_dir()
    assert unrelated_bin.read_text() == "#!/bin/sh\n"

    # Default uninstall fails cleanly when no manifest is present; --if-installed succeeds.
    un_again = run("uninstall", "--prefix", str(prefix))
    assert un_again.returncode != 0
    assert "no install manifest found" in un_again.stderr
    un_idem = run("uninstall", "--prefix", str(prefix), "--if-installed")
    assert un_idem.returncode == 0, un_idem.stderr


def test_install_honors_prefix_env_and_destdir(terminal, tmp_path):
    _, _, run = terminal
    assert run("build").returncode == 0

    destdir = tmp_path / "destdir"
    prefix = "/opt/arxant"
    res = run("install", PREFIX=prefix, DESTDIR=str(destdir))
    assert res.returncode == 0, res.stderr

    staged_root = destdir / "opt" / "arxant"
    assert (staged_root / "bin" / "arxant-terminal").is_file()
    assert (staged_root / "libexec" / "arxant-terminal-bin").is_file()
    assert (staged_root / "share" / "arxant-terminal" / "themes" / "report-red.css").is_file()
    manifest = json.loads(
        (staged_root / "share" / "arxant-terminal" / ".install-manifest.json").read_text()
    )
    assert manifest["prefix"] == prefix
    assert manifest["destdir"] == str(destdir)

    un = run("uninstall", PREFIX=prefix, DESTDIR=str(destdir))
    assert un.returncode == 0, un.stderr
    assert not (staged_root / "bin" / "arxant-terminal").exists()
    assert not (staged_root / "libexec" / "arxant-terminal-bin").exists()


def test_install_backs_up_and_restores_preexisting_files(terminal, tmp_path):
    _, _, run = terminal
    assert run("build").returncode == 0

    prefix = tmp_path / "prefix"
    (prefix / "bin").mkdir(parents=True)
    (prefix / "share" / "arxant-terminal" / "themes").mkdir(parents=True)
    old_wrapper = prefix / "bin" / "arxant-terminal"
    old_wrapper.write_text("#!/bin/sh\necho old wrapper\n")
    old_wrapper.chmod(0o750)
    old_theme = prefix / "share" / "arxant-terminal" / "themes" / "report-red.css"
    old_theme.write_text("/* user custom red */\n")
    old_theme.chmod(0o640)

    assert run("install", "--prefix", str(prefix)).returncode == 0
    assert 'exec "$prefix/libexec/arxant-terminal-bin"' in old_wrapper.read_text()
    assert old_theme.read_text() == "/* red */\n"

    # Reinstalling over an active install preserves the original pre-install backup.
    assert run("install", "--prefix", str(prefix)).returncode == 0

    assert run("uninstall", "--prefix", str(prefix)).returncode == 0
    assert old_wrapper.read_text() == "#!/bin/sh\necho old wrapper\n"
    assert (old_wrapper.stat().st_mode & 0o777) == 0o750
    assert old_theme.read_text() == "/* user custom red */\n"
    assert (old_theme.stat().st_mode & 0o777) == 0o640
    assert not (prefix / "libexec" / "arxant-terminal-bin").exists()
    assert not (prefix / "share" / "arxant-terminal" / ".install-manifest.json").exists()
    assert not (prefix / "share" / "arxant-terminal" / ".install-backup").exists()


def test_mid_install_failure_rolls_back_to_preinstall_state(terminal, tmp_path):
    _, _, run = terminal
    assert run("build").returncode == 0

    prefix = tmp_path / "prefix"
    (prefix / "bin").mkdir(parents=True)
    old_wrapper = prefix / "bin" / "arxant-terminal"
    old_wrapper.write_text("#!/bin/sh\necho keep-preinstall\n")
    old_wrapper.chmod(0o700)

    # Shadow chmod in PATH so the 3rd staged file chmod fails mid-install.
    shim_bin = tmp_path / "shim-bin"
    shim_bin.mkdir()
    real_chmod = shutil.which("chmod")
    assert real_chmod is not None
    count_file = tmp_path / "chmod-count"
    executable(
        shim_bin / "chmod",
        f"""count=0
if [ -f "{count_file}" ]; then
    count=$(cat "{count_file}")
fi
count=$((count + 1))
printf '%s\\n' "$count" > "{count_file}"
if [ "$count" -eq 3 ]; then
    exit 42
fi
exec "{real_chmod}" "$@"
""",
    )

    res = run(
        "install",
        "--prefix",
        str(prefix),
        PATH=str(shim_bin) + os.pathsep + os.environ["PATH"],
    )
    assert res.returncode != 0
    assert "rolled back to pre-install state" in res.stderr

    # Pre-existing file is restored intact; newly staged files, manifest, and backups are gone.
    assert old_wrapper.read_text() == "#!/bin/sh\necho keep-preinstall\n"
    assert (old_wrapper.stat().st_mode & 0o777) == 0o700
    assert not (prefix / "libexec").exists()
    assert not (prefix / "share").exists()
    assert not list((prefix / "bin").glob(".arxant-stage.*"))


if __name__ == "__main__":
    raise SystemExit(pytest.main([__file__, "-q"]))
