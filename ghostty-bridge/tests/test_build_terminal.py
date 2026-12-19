"""The interop renderer build is explicit, offline, and never installs anything.

This reference repository builds the renderer static library and runs the GTK
handoff acceptance; the Ghostty application build/install lives in ARXANT.
"""

import os
import shutil
import subprocess
from pathlib import Path

import pytest

ROOT = Path(__file__).resolve().parents[1]


def executable(path, body):
    path.write_text("#!/bin/sh\nset -eu\n" + body)
    path.chmod(0o755)


@pytest.fixture
def terminal(tmp_path):
    root = tmp_path / "project"
    (root / "ghostty-bridge" / "scripts").mkdir(parents=True)
    shutil.copyfile(ROOT / "scripts/build_terminal.sh", root / "ghostty-bridge" / "scripts/build_terminal.sh")
    executable(root / "ghostty-bridge" / "scripts" / "test_terminal_handoff.sh", '''
printf 'handoff BUILD_DIR=%s DISPLAY=%s\\n' "$BUILD_DIR" "${DISPLAY:-}" >> "$CALLS"
''')
    (root / "renderer").mkdir(parents=True)
    (root / "vendor" / "rio" / "sugarloaf").mkdir(parents=True)
    (root / "renderer" / "Cargo.toml").touch()
    (root / "renderer" / "arxant_renderer.zig").touch()
    (root / "vendor" / "rio" / "sugarloaf" / "Cargo.toml").touch()

    bin_dir = tmp_path / "bin"
    bin_dir.mkdir()
    log = tmp_path / "calls"
    executable(bin_dir / "cargo", '''printf 'cargo %s\\n' "$*" >> "$CALLS"
case " $* " in *" fetch "*) : ;; esac
if [ "${1:-}" = build ]; then
    [ "${FAIL_CARGO_BUILD:-0}" = 0 ] || exit 17
    mkdir -p "$CARGO_TARGET_DIR/release"
    : > "$CARGO_TARGET_DIR/release/libarxant_renderer.a"
fi
''')
    executable(bin_dir / "rustc", "printf 'host: x86_64-unknown-linux-gnu\\n'\n")

    env = os.environ.copy()
    env.update({
        "PATH": str(bin_dir) + os.pathsep + env["PATH"],
        "HOME": str(tmp_path / "home"),
        "BUILD_DIR": str(tmp_path / "build"),
        "CALLS": str(log),
    })

    def run(*args, **overrides):
        return subprocess.run(["sh", str(root / "ghostty-bridge" / "scripts/build_terminal.sh"), *args],
                              env={**env, **overrides}, capture_output=True, text=True,
                              timeout=20, check=False)

    return root, log, run


def test_prepare_fetches_locked_dependencies(terminal):
    _, log, run = terminal
    result = run("prepare")
    assert result.returncode == 0, result.stderr
    calls = log.read_text()
    assert "cargo fetch" in calls and "--locked" in calls
    assert "--target x86_64-unknown-linux-gnu" in calls
    assert "cargo build" not in calls


def test_build_is_frozen_and_reports_the_library(terminal):
    root, log, run = terminal
    result = run("build")
    assert result.returncode == 0, result.stderr
    assert "built interop renderer static library at" in result.stdout
    assert (root.parent / "build" / "cargo-target" / "release" / "libarxant_renderer.a").exists()
    calls = log.read_text()
    assert "cargo build" in calls and "--release" in calls and "--frozen" in calls
    assert "cargo fetch" not in calls


@pytest.mark.parametrize("relative", [True, False])
def test_cargo_target_dir_is_anchored(terminal, relative):
    root, log, run = terminal
    target = root / "custom-target"
    value = "custom-target" if relative else str(target)
    result = run("build", CARGO_TARGET_DIR=value)
    assert result.returncode == 0, result.stderr
    assert (target / "release" / "libarxant_renderer.a").exists()
    assert f"built interop renderer static library at {target / 'release' / 'libarxant_renderer.a'}" in result.stdout


def test_missing_rio_vendor_stops_before_cargo(terminal):
    root, log, run = terminal
    (root / "vendor" / "rio" / "sugarloaf" / "Cargo.toml").unlink()
    result = run("build")
    assert result.returncode != 0
    assert "vendor/rio/sugarloaf is missing" in result.stderr
    assert not log.exists()


@pytest.mark.parametrize("action", ["prepare", "build"])
def test_missing_renderer_manifest_stops(terminal, action):
    root, log, run = terminal
    (root / "renderer" / "Cargo.toml").unlink()
    result = run(action)
    assert result.returncode != 0
    assert "missing renderer/Cargo.toml" in result.stderr
    assert not log.exists()


@pytest.mark.parametrize("action", ["prepare", "build"])
def test_missing_arxant_module_stops(terminal, action):
    root, log, run = terminal
    (root / "renderer" / "arxant_renderer.zig").unlink()
    result = run(action)
    assert result.returncode != 0
    assert "ARXANT renderer module not found" in result.stderr
    assert not log.exists()


def test_failed_cargo_build_stops_before_library_check(terminal):
    _, log, run = terminal
    result = run("build", FAIL_CARGO_BUILD="1")
    assert result.returncode != 0
    assert "cargo build" in log.read_text()
    assert "built interop renderer static library" not in result.stdout


def test_build_never_installs_into_prefix_or_home(terminal, tmp_path):
    _, _, run = terminal
    prefix = tmp_path / "prefix"
    home_local = tmp_path / "home" / ".local"
    result = run("build", PREFIX=str(prefix))
    assert result.returncode == 0, result.stderr
    assert not prefix.exists()
    assert not home_local.exists()


def test_verify_acceptance_requires_a_display(terminal):
    _, log, run = terminal
    result = run("verify-acceptance", DISPLAY="", WAYLAND_DISPLAY="")
    assert result.returncode != 0
    assert "requires WAYLAND_DISPLAY or DISPLAY" in result.stderr
    assert not log.exists()


def test_verify_acceptance_builds_then_runs_handoff(terminal):
    root, log, run = terminal
    result = run("verify-acceptance", DISPLAY=":0", WAYLAND_DISPLAY="")
    assert result.returncode == 0, result.stderr
    calls = log.read_text()
    assert calls.index("cargo build") < calls.index("handoff BUILD_DIR=")
    assert f"handoff BUILD_DIR={root.parent / 'build'} DISPLAY=:0" in calls


if __name__ == "__main__":
    raise SystemExit(pytest.main([__file__, "-q"]))
