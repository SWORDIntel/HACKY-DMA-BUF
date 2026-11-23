#!/bin/sh
# Optional, pinned source snapshots for the not-yet-integrated Linux desktop terminal.
set -eu

cd "$(dirname "$0")/.."

usage() {
    printf '%s\n' 'usage: scripts/build_terminal.sh sources [arxant|ghostty|rio]' \
        '       scripts/build_terminal.sh prepare' \
        '       scripts/build_terminal.sh build [--verify-acceptance]' \
        '       scripts/build_terminal.sh verify-acceptance' \
        '       scripts/build_terminal.sh install [--prefix <dir>]' \
        '       scripts/build_terminal.sh uninstall [--prefix <dir>] [--if-installed]' >&2
    exit 2
}

check_linux_source_hygiene() {
    python3 - "$PROJECT_ROOT" <<'PY'
import pathlib
import sys

root = pathlib.Path(sys.argv[1])
renderer_dir = root / "desktop/renderer"
cargo_toml = renderer_dir / "Cargo.toml"
src_dir = renderer_dir / "src"

if not cargo_toml.is_file():
    raise SystemExit(f"error: missing {cargo_toml}")

cargo_text = cargo_toml.read_text(encoding="utf-8")
disallowed_cargo = (
    "rio-backend",
    "teletypewriter",
    "crosswords",
    "objc",
    "metal",
    "core-graphics",
    "core-text",
    "appkit",
)
for token in disallowed_cargo:
    if token in cargo_text:
        raise SystemExit(f"error: disallowed Apple/Metal/Obj-C/Rio-VT dependency '{token}' in {cargo_toml}")

disallowed_rust = (
    "rio_backend",
    "rio-backend",
    "teletypewriter",
    "crosswords",
    "objc",
    "AppKit",
    "CoreFoundation",
    "CoreGraphics",
    "CoreText",
    "IOSurface",
    "CAMetalLayer",
    "MTLDevice",
    "NSView",
)
for path in sorted(renderer_dir.rglob("*")):
    if path.suffix in (".m", ".mm"):
        raise SystemExit(f"error: disallowed Objective-C source in Linux renderer: {path}")
if src_dir.is_dir():
    for path in sorted(src_dir.rglob("*.rs")):
        text = path.read_text(encoding="utf-8")
        for token in disallowed_rust:
            if token in text:
                raise SystemExit(f"error: disallowed Apple/Obj-C/Rio-VT token '{token}' in {path}")
PY
}

verify_acceptance() {
    PROJECT_ROOT=$(pwd)
    BUILD_DIR=${BUILD_DIR:-"$PROJECT_ROOT/build-terminal"}
    case $BUILD_DIR in
    /*) ;;
    *) BUILD_DIR="$PROJECT_ROOT/$BUILD_DIR" ;;
    esac
    if [ -z "${WAYLAND_DISPLAY:-}" ] && [ -z "${DISPLAY:-}" ]; then
        printf '%s\n' 'error: runtime GTK acceptance requires WAYLAND_DISPLAY or DISPLAY' >&2
        exit 1
    fi
    BUILD_DIR="$BUILD_DIR" "$PROJECT_ROOT/scripts/test_terminal_host_gtk_bridge.sh"
    BUILD_DIR="$BUILD_DIR" "$PROJECT_ROOT/scripts/test_terminal_handoff.sh"
    printf '%s\n' 'verified runtime GTK acceptance (host bridge and frame handoff)'
}

cleanup_stage() {
    result=$?
    trap - EXIT
    if [ "$stage_created" -eq 1 ]; then
        rm -rf -- "$stage_dir" || result=1
    fi
    rmdir -- "$stage_parent" || result=1
    exit "$result"
}

build_terminal() {
    action=$1
    verify_flag=${2:-0}
    PROJECT_ROOT=$(pwd)
    BUILD_DIR=${BUILD_DIR:-"$PROJECT_ROOT/build-terminal"}
    case $BUILD_DIR in
    /*) ;;
    *) BUILD_DIR="$PROJECT_ROOT/$BUILD_DIR" ;;
    esac

    command -v cargo >/dev/null 2>&1 || {
        printf '%s\n' 'error: cargo is required to build desktop/renderer' >&2
        exit 1
    }
    command -v python3 >/dev/null 2>&1 || {
        printf '%s\n' 'error: python3 is required for Linux terminal staging' >&2
        exit 1
    }

    check_linux_source_hygiene

    if [ ! -f "$PROJECT_ROOT/desktop/vendor/rio/sugarloaf/Cargo.toml" ]; then
        printf '%s\n' "error: desktop/vendor/rio is missing; run 'scripts/build_terminal.sh sources rio' first" >&2
        exit 1
    fi

    if [ -n "${ZIG_BIN:-}" ]; then
        zig_bin=$ZIG_BIN
        if ! command -v "$zig_bin" >/dev/null 2>&1 && [ ! -x "$zig_bin" ]; then
            printf 'error: ZIG_BIN is not executable: %s\n' "$zig_bin" >&2
            exit 1
        fi
    elif command -v zig >/dev/null 2>&1; then
        zig_bin=$(command -v zig)
    elif [ -n "${HOME:-}" ] && [ -x "${HOME}/.local/opt/zig-0.17.0/bin/zig" ]; then
        zig_bin="${HOME}/.local/opt/zig-0.17.0/bin/zig"
    else
        printf '%s\n' "error: Zig >= 0.17.0 is required by the pinned Ghostty source; set ZIG_BIN, add zig to PATH, or install under \$HOME/.local/opt/zig-0.17.0/bin/zig" >&2
        exit 1
    fi

    blueprint_compatible() {
        bp_version=$("$1" --version 2>/dev/null | awk 'NR == 1 {print $NF}')
        printf '%s\n' "$bp_version" | awk -F. '
            NF >= 2 && $1 ~ /^[0-9]+$/ && $2 ~ /^[0-9]+$/ &&
            ($1 + 0 > 0 || $2 + 0 >= 20) {compatible = 1}
            END {exit !compatible}
        '
    }
    if [ -n "${BLUEPRINT_COMPILER:-}" ]; then
        if ! command -v "$BLUEPRINT_COMPILER" >/dev/null 2>&1 && [ ! -x "$BLUEPRINT_COMPILER" ]; then
            printf 'error: BLUEPRINT_COMPILER is not executable: %s\n' "$BLUEPRINT_COMPILER" >&2
            exit 1
        fi
        bp_bin=$BLUEPRINT_COMPILER
    elif command -v blueprint-compiler >/dev/null 2>&1 && blueprint_compatible blueprint-compiler; then
        bp_bin=$(command -v blueprint-compiler)
    elif [ -n "${HOME:-}" ] &&
         [ -x "${HOME}/.local/opt/blueprint-compiler-0.20.0/bin/blueprint-compiler" ]; then
        bp_bin="${HOME}/.local/opt/blueprint-compiler-0.20.0/bin/blueprint-compiler"
    else
        printf '%s\n' 'error: blueprint-compiler >= 0.20.0 is required for Ghostty GTK' >&2
        exit 1
    fi
    if ! blueprint_compatible "$bp_bin"; then
        printf 'error: incompatible blueprint-compiler (need >= 0.20.0): %s\n' "$bp_bin" >&2
        exit 1
    fi
    bp_dir=$(dirname -- "$(command -v "$bp_bin")")
    PATH="$bp_dir:$PATH"
    export PATH

    if [ -n "${GHOSTTY_OBJECTS:-}" ]; then
        ghostty_objects=$GHOSTTY_OBJECTS
    elif [ -n "${HOME:-}" ]; then
        ghostty_objects="$HOME/.cache/terminal-provenance/ghostty.git"
    else
        printf '%s\n' 'error: set GHOSTTY_OBJECTS to a local bare Ghostty Git object store (HOME is unset)' >&2
        exit 1
    fi
    if [ ! -f "$ghostty_objects/HEAD" ] || [ ! -d "$ghostty_objects/objects" ]; then
        printf 'error: local bare Ghostty object store missing at %s; set GHOSTTY_OBJECTS\n' "$ghostty_objects" >&2
        exit 1
    fi
    command -v python3 >/dev/null 2>&1 || {
        printf '%s\n' 'error: python3 is required to stage Ghostty' >&2
        exit 1
    }
    arxant_module="$PROJECT_ROOT/desktop/renderer/arxant_renderer.zig"
    if [ ! -f "$arxant_module" ]; then
        printf 'error: ARXANT renderer module not found: %s\n' "$arxant_module" >&2
        exit 1
    fi
    mkdir -p "$BUILD_DIR"
    stage_parent=$(mktemp -d "$BUILD_DIR/.ghostty-run.XXXXXXXX")
    stage_dir="$stage_parent/ghostty"
    stage_created=0
    trap 'cleanup_stage' EXIT
    trap 'exit 129' HUP
    trap 'exit 130' INT
    trap 'exit 143' TERM
    python3 "$PROJECT_ROOT/scripts/stage_ghostty.py" \
        --objects "$ghostty_objects" --build-dir "$BUILD_DIR" --output "$stage_dir"
    stage_created=1

    cargo_target_dir=${CARGO_TARGET_DIR:-"$BUILD_DIR/cargo-target"}
    # Cargo resolves a relative CARGO_TARGET_DIR from the repository root, but Zig
    # runs inside the staged Ghostty tree; anchor it once, absolutely, for both.
    case $cargo_target_dir in
    /*) ;;
    *) cargo_target_dir="$PROJECT_ROOT/$cargo_target_dir" ;;
    esac
    arxant_lib="$cargo_target_dir/release/libarxant_renderer.a"
    if [ "$action" = prepare ]; then
        rust_target=$(rustc -vV | awk '$1 == "host:" {print $2}')
        if [ -z "$rust_target" ]; then
            printf '%s\n' 'error: rustc did not report a native host target' >&2
            exit 1
        fi
        cargo fetch --manifest-path "$PROJECT_ROOT/desktop/renderer/Cargo.toml" \
            --locked --target "$rust_target"
    else
        if ! command -v unshare >/dev/null 2>&1 || ! unshare -Urn true; then
            printf '%s\n' 'error: unprivileged network namespace (unshare -Urn) is required for offline Zig build' >&2
            exit 1
        fi
        CARGO_TARGET_DIR="$cargo_target_dir" cargo build \
            --manifest-path "$PROJECT_ROOT/desktop/renderer/Cargo.toml" --release --frozen
        if [ ! -f "$arxant_lib" ]; then
            printf 'error: expected static renderer library not found at %s\n' "$arxant_lib" >&2
            exit 1
        fi
        BUILD_DIR="$BUILD_DIR" "$PROJECT_ROOT/scripts/build_terminal_host.sh"
        arxant_host_lib="$BUILD_DIR/libterminal_host.a"
        if [ ! -f "$arxant_host_lib" ]; then
            printf 'error: expected static terminal host library not found at %s\n' "$arxant_host_lib" >&2
            exit 1
        fi
    fi

    ZIG_GLOBAL_CACHE_DIR=${ZIG_GLOBAL_CACHE_DIR:-"$BUILD_DIR/zig-global-cache"}
    # Keep explicit paths rooted in the checkout when Zig enters the temporary stage.
    case $ZIG_GLOBAL_CACHE_DIR in
    /*) ;;
    *) ZIG_GLOBAL_CACHE_DIR="$PROJECT_ROOT/$ZIG_GLOBAL_CACHE_DIR" ;;
    esac

    zig_libc=${ZIG_LIBC_FILE:-}
    case $zig_libc in
    '' | /*) ;;
    *) zig_libc="$PROJECT_ROOT/$zig_libc" ;;
    esac
    if [ -z "$zig_libc" ] && [ -n "${HOME:-}" ] && [ -f "${HOME}/.local/build/zig-0.17.0/native-libc.txt" ]; then
        zig_libc="${HOME}/.local/build/zig-0.17.0/native-libc.txt"
    fi

    zig_optimize=${ZIG_OPTIMIZE:-Debug}
    zig_cpu=${ZIG_CPU:-baseline}
    build_jobs=${BUILD_JOBS:-4}
    ghostty_version=${GHOSTTY_VERSION:-1.4.0}
    zig_cache_dir=${ZIG_CACHE_DIR:-"$BUILD_DIR/zig-cache"}
    case $zig_cache_dir in
    /*) ;;
    *) zig_cache_dir="$PROJECT_ROOT/$zig_cache_dir" ;;
    esac
    zig_prefix="$BUILD_DIR/out"

    mkdir -p "$BUILD_DIR" "$zig_cache_dir" "$ZIG_GLOBAL_CACHE_DIR" "$zig_prefix"

    set -- "$zig_bin" build "-j${build_jobs}" \
        "-Doptimize=${zig_optimize}" "-Dcpu=${zig_cpu}" \
        -Dapp-runtime=gtk -Drenderer=arxant \
        "-Darxant-renderer-lib=${arxant_lib}" \
        "-Darxant-renderer-module=${arxant_module}" \
        "-Dversion-string=${ghostty_version}"
    if [ "$action" = build ]; then
        host_include_root=${ARXANT_HOST_INCLUDE_ROOT:-"$PROJECT_ROOT/src"}
        case $host_include_root in
        /*) ;;
        *) host_include_root="$PROJECT_ROOT/$host_include_root" ;;
        esac
        set -- "$@" "-Darxant-terminal-host-lib=${arxant_host_lib}" \
            "-Darxant-terminal-host-include-root=${host_include_root}"
    fi
    if [ -n "$zig_libc" ]; then
        set -- "$@" --libc "$zig_libc"
    fi
    set -- "$@" --prefix "$zig_prefix" --cache-dir "$zig_cache_dir"
    (
        cd "$stage_dir"
        if [ "$action" = prepare ]; then
            exec env -u CMAKE_PREFIX_PATH -u PKG_CONFIG_PATH \
                PATH="$PATH" ZIG_GLOBAL_CACHE_DIR="$ZIG_GLOBAL_CACHE_DIR" "$@" --fetch=all
        fi
        exec unshare -Urn -- env -u CMAKE_PREFIX_PATH -u PKG_CONFIG_PATH \
            PATH="$PATH" ZIG_GLOBAL_CACHE_DIR="$ZIG_GLOBAL_CACHE_DIR" "$@"
    )
    if [ "$action" = prepare ]; then
        printf '%s\n' 'prepared locked Rust and Zig dependencies; no terminal executable was built'
        return 0
    fi

    if [ ! -x "$zig_prefix/bin/ghostty" ]; then
        printf '%s\n' 'error: Zig finished without a Ghostty GTK executable' >&2
        exit 1
    fi

    theme_dir="$zig_prefix/share/arxant-terminal/themes"
    mkdir -p "$theme_dir" "$zig_prefix/bin"
    for theme_name in report-red.css report-steel.css; do
        if [ ! -f "$PROJECT_ROOT/desktop/theme/$theme_name" ]; then
            printf 'error: missing theme file: %s\n' "$PROJECT_ROOT/desktop/theme/$theme_name" >&2
            exit 1
        fi
        cp -f "$PROJECT_ROOT/desktop/theme/$theme_name" "$theme_dir/$theme_name"
        chmod 0644 "$theme_dir/$theme_name"
    done

    wrapper_path="$zig_prefix/bin/arxant-terminal"
    cat > "$wrapper_path" <<'EOF'
#!/bin/sh
set -eu
self_dir=$(CDPATH='' cd -- "$(dirname -- "$0")" && pwd)
prefix=$(CDPATH='' cd -- "$self_dir/.." && pwd)
export ARXANT_TERMINAL_THEME_DIR="${ARXANT_TERMINAL_THEME_DIR:-$prefix/share/arxant-terminal/themes}"
export ARXANT_TERMINAL_THEME="${ARXANT_TERMINAL_THEME:-report-red}"
# Renderer route: auto|vulkan|opengl. `auto` negotiates the content backend and
# transport against the live GDK GL context; an explicit value pins the route for
# acceptance runs.
export ARXANT_TERMINAL_RENDERER="${ARXANT_TERMINAL_RENDERER:-auto}"
exec "$self_dir/ghostty" "$@"
EOF
    chmod 0755 "$wrapper_path"

    if [ "$verify_flag" -eq 1 ]; then
        verify_acceptance
    else
        printf 'staged Linux terminal package at %s (binary: %s, themes: %s)\n' \
            "$zig_prefix" "$wrapper_path" "$theme_dir"
        printf '%s\n' 'runtime GTK X11/Wayland acceptance: UNVERIFIED (run with --verify-acceptance or scripts/build_terminal.sh verify-acceptance under X11/Wayland)'
    fi
}

resolve_install_target() {
    prefix_arg=$1
    PROJECT_ROOT=$(pwd)
    if [ -n "$prefix_arg" ]; then
        prefix=$prefix_arg
    elif [ -n "${PREFIX:-}" ]; then
        prefix=$PREFIX
    elif [ -n "${HOME:-}" ]; then
        prefix="$HOME/.local"
    else
        printf '%s\n' 'error: set --prefix, PREFIX, or HOME for terminal install' >&2
        exit 1
    fi
    case $prefix in
    /*) ;;
    *) prefix="$PROJECT_ROOT/$prefix" ;;
    esac
    if [ "$prefix" != "/" ]; then
        prefix=${prefix%/}
    fi
    destdir=${DESTDIR:-}
    if [ -n "$destdir" ]; then
        case $destdir in
        /*) ;;
        *) destdir="$PROJECT_ROOT/$destdir" ;;
        esac
        if [ "$destdir" != "/" ]; then
            destdir=${destdir%/}
        fi
        target_prefix="${destdir}/${prefix#/}"
    else
        target_prefix=$prefix
    fi
    if [ "$target_prefix" != "/" ]; then
        target_prefix=${target_prefix%/}
    fi
}

install_atomic_file() {
    src=$1
    dest=$2
    mode=$3
    dest_dir=$(dirname -- "$dest")
    tmp=$(mktemp "$dest_dir/.arxant-stage.XXXXXXXX") || return 1
    if ! cp -f "$src" "$tmp"; then
        rm -f -- "$tmp"
        return 1
    fi
    if ! chmod "$mode" "$tmp"; then
        rm -f -- "$tmp"
        return 1
    fi
    if ! mv -f "$tmp" "$dest"; then
        rm -f -- "$tmp"
        return 1
    fi
    return 0
}

rollback_install() {
    txn_dir=$1
    target_prefix=$2
    python3 - "$txn_dir" "$target_prefix" <<'PY'
import json
import os
import pathlib
import shutil
import stat
import sys
import tempfile

txn_dir = pathlib.Path(sys.argv[1])
target = pathlib.Path(sys.argv[2])
txn_file = txn_dir / "txn.json"
if not txn_file.is_file():
    sys.exit(0)

txn = json.loads(txn_file.read_text(encoding="utf-8"))

def restore_entry(src_path: pathlib.Path, dest_path: pathlib.Path, meta: dict) -> None:
    dest_path.parent.mkdir(parents=True, exist_ok=True)
    fd, tmp_name = tempfile.mkstemp(prefix=".arxant-rollback.", dir=str(dest_path.parent))
    os.close(fd)
    os.unlink(tmp_name)
    tmp_path = pathlib.Path(tmp_name)
    try:
        if meta.get("is_symlink"):
            os.symlink(meta["link_target"], tmp_path)
        else:
            shutil.copyfile(src_path, tmp_path)
            if meta.get("mode") is not None:
                os.chmod(tmp_path, stat.S_IMODE(int(meta["mode"])))
        os.replace(tmp_path, dest_path)
    finally:
        if tmp_path.exists() or tmp_path.is_symlink():
            tmp_path.unlink()

for rel in txn.get("targets", []):
    dest = target / rel
    prev_meta = txn.get("prev", {}).get(rel)
    if prev_meta is not None:
        restore_entry(txn_dir / "prev" / rel, dest, prev_meta)
    elif dest.exists() or dest.is_symlink():
        dest.unlink()

manifest_path = target / "share/arxant-terminal/.install-manifest.json"
prior_manifest = txn_dir / "prior-manifest.json"
if prior_manifest.is_file():
    restore_entry(prior_manifest, manifest_path, {"is_symlink": False, "mode": 0o644})
elif manifest_path.exists() or manifest_path.is_symlink():
    manifest_path.unlink()

for rel in txn.get("new_backups", []):
    bpath = target / rel
    if bpath.exists() or bpath.is_symlink():
        bpath.unlink()

for rel in reversed(txn.get("created_dirs", [])):
    dpath = target / rel if rel else target
    try:
        dpath.rmdir()
    except OSError:
        pass
PY
}

install_terminal() {
    resolve_install_target "$1"
    BUILD_DIR=${BUILD_DIR:-"$PROJECT_ROOT/build-terminal"}
    case $BUILD_DIR in
    /*) ;;
    *) BUILD_DIR="$PROJECT_ROOT/$BUILD_DIR" ;;
    esac
    out_dir="$BUILD_DIR/out"

    command -v python3 >/dev/null 2>&1 || {
        printf '%s\n' 'error: python3 is required for terminal install' >&2
        exit 1
    }

    if [ -x "$out_dir/bin/ghostty" ]; then
        staged_bin="$out_dir/bin/ghostty"
    elif [ -x "$out_dir/libexec/arxant-terminal-bin" ]; then
        staged_bin="$out_dir/libexec/arxant-terminal-bin"
    else
        printf "error: staged terminal binary missing under %s; run 'scripts/build_terminal.sh build' first\n" "$out_dir" >&2
        exit 1
    fi

    theme_red="$out_dir/share/arxant-terminal/themes/report-red.css"
    theme_steel="$out_dir/share/arxant-terminal/themes/report-steel.css"
    if [ ! -f "$theme_red" ] || [ ! -f "$theme_steel" ]; then
        printf "error: staged themes missing under %s; run 'scripts/build_terminal.sh build' first\n" "$out_dir" >&2
        exit 1
    fi

    txn_dir=$(mktemp -d "${TMPDIR:-/tmp}/arxant-install-txn.XXXXXXXX")
    trap 'rm -rf -- "$txn_dir"' EXIT
    trap 'exit 129' HUP
    trap 'exit 130' INT
    trap 'exit 143' TERM

    cat > "$txn_dir/arxant-terminal.wrapper" <<'EOF'
#!/bin/sh
set -eu
self_dir=$(CDPATH='' cd -- "$(dirname -- "$0")" && pwd)
prefix=$(CDPATH='' cd -- "$self_dir/.." && pwd)
export ARXANT_TERMINAL_THEME_DIR="${ARXANT_TERMINAL_THEME_DIR:-$prefix/share/arxant-terminal/themes}"
export ARXANT_TERMINAL_THEME="${ARXANT_TERMINAL_THEME:-report-red}"
# Renderer route: auto|vulkan|opengl. `auto` negotiates the content backend and
# transport against the live GDK GL context; an explicit value pins the route for
# acceptance runs.
export ARXANT_TERMINAL_RENDERER="${ARXANT_TERMINAL_RENDERER:-auto}"
exec "$prefix/libexec/arxant-terminal-bin" "$@"
EOF

    if ! python3 - "$target_prefix" "$txn_dir" <<'PY'
import json
import os
import pathlib
import shutil
import stat
import sys

target = pathlib.Path(sys.argv[1])
txn_dir = pathlib.Path(sys.argv[2])

targets = [
    "libexec/arxant-terminal-bin",
    "bin/arxant-terminal",
    "share/arxant-terminal/themes/report-red.css",
    "share/arxant-terminal/themes/report-steel.css",
]

for rel in targets:
    dest = target / rel
    if dest.exists() and dest.is_dir() and not dest.is_symlink():
        raise SystemExit(f"error: install target is a directory: {dest}")

manifest_rel = "share/arxant-terminal/.install-manifest.json"
manifest_path = target / manifest_rel
backup_root_rel = "share/arxant-terminal/.install-backup"

prior_manifest = None
prior_files = {}
if manifest_path.is_file():
    prior_manifest = json.loads(manifest_path.read_text(encoding="utf-8"))
    if prior_manifest.get("schema_version") != 1:
        raise SystemExit(f"error: unsupported install manifest schema in {manifest_path}")
    shutil.copy2(manifest_path, txn_dir / "prior-manifest.json")
    for item in prior_manifest.get("files", []):
        prior_files[item["path"]] = item

created_dirs = []
def ensure_dir(rel: str) -> None:
    dpath = target / rel if rel else target
    missing = []
    cur = dpath
    while True:
        if cur.exists() or cur.is_symlink():
            if not cur.is_dir():
                raise SystemExit(f"error: expected directory at {cur}")
            break
        missing.append(cur)
        parent = cur.parent
        if parent == cur:
            break
        cur = parent
    for path in reversed(missing):
        path.mkdir()
        try:
            rel_created = "" if path == target else path.relative_to(target).as_posix()
        except ValueError:
            # Parent outside target_prefix; only track dirs inside or equal to target_prefix
            continue
        if rel_created not in created_dirs:
            created_dirs.append(rel_created)

for req in (
    "",
    "bin",
    "libexec",
    "share",
    "share/arxant-terminal",
    "share/arxant-terminal/themes",
):
    ensure_dir(req)

def snapshot_path(path: pathlib.Path, out_path: pathlib.Path) -> dict:
    out_path.parent.mkdir(parents=True, exist_ok=True)
    if path.is_symlink():
        return {"is_symlink": True, "link_target": os.readlink(path), "mode": None}
    st = path.stat()
    shutil.copy2(path, out_path)
    return {"is_symlink": False, "mode": stat.S_IMODE(st.st_mode)}

prev = {}
backups = {}
new_backups = []
for rel in targets:
    dest = target / rel
    if dest.exists() or dest.is_symlink():
        prev[rel] = snapshot_path(dest, txn_dir / "prev" / rel)
        if rel in prior_files:
            backups[rel] = {
                "backup": prior_files[rel].get("backup"),
                "backup_mode": prior_files[rel].get("backup_mode"),
                "backup_is_symlink": prior_files[rel].get("backup_is_symlink", False),
                "backup_link_target": prior_files[rel].get("backup_link_target"),
            }
        else:
            b_rel = f"{backup_root_rel}/{rel}"
            b_parent = pathlib.Path(b_rel).parent.as_posix()
            ensure_dir(b_parent)
            b_dest = target / b_rel
            b_meta = snapshot_path(dest, b_dest)
            if not b_meta["is_symlink"]:
                os.chmod(b_dest, 0o600)
            else:
                os.symlink(b_meta["link_target"], b_dest)
            new_backups.append(b_rel)
            backups[rel] = {
                "backup": b_rel,
                "backup_mode": b_meta["mode"],
                "backup_is_symlink": b_meta["is_symlink"],
                "backup_link_target": b_meta.get("link_target"),
            }
    else:
        backups[rel] = prior_files.get(rel, {
            "backup": None,
            "backup_mode": None,
            "backup_is_symlink": False,
            "backup_link_target": None,
        })

all_created = list(prior_manifest.get("created_dirs", [])) if prior_manifest else []
for d in created_dirs:
    if d not in all_created:
        all_created.append(d)

txn = {
    "targets": targets,
    "prev": prev,
    "backups": backups,
    "new_backups": new_backups,
    "created_dirs": created_dirs,
    "manifest_created_dirs": all_created,
}
(txn_dir / "txn.json").write_text(json.dumps(txn, indent=2) + "\n", encoding="utf-8")
PY
    then
        rollback_install "$txn_dir" "$target_prefix"
        exit 1
    fi

    if ! install_atomic_file "$staged_bin" "$target_prefix/libexec/arxant-terminal-bin" 0755 ||
       ! install_atomic_file "$txn_dir/arxant-terminal.wrapper" "$target_prefix/bin/arxant-terminal" 0755 ||
       ! install_atomic_file "$theme_red" "$target_prefix/share/arxant-terminal/themes/report-red.css" 0644 ||
       ! install_atomic_file "$theme_steel" "$target_prefix/share/arxant-terminal/themes/report-steel.css" 0644; then
        printf '%s\n' 'error: mid-install failure; rolled back to pre-install state' >&2
        rollback_install "$txn_dir" "$target_prefix"
        exit 1
    fi

    if ! python3 - "$target_prefix" "$txn_dir" "$prefix" "${DESTDIR:-}" <<'PY'
import hashlib
import json
import os
import pathlib
import sys
import tempfile

target = pathlib.Path(sys.argv[1])
txn_dir = pathlib.Path(sys.argv[2])
prefix = sys.argv[3]
destdir = sys.argv[4]
txn = json.loads((txn_dir / "txn.json").read_text(encoding="utf-8"))

modes = {
    "libexec/arxant-terminal-bin": "0755",
    "bin/arxant-terminal": "0755",
    "share/arxant-terminal/themes/report-red.css": "0644",
    "share/arxant-terminal/themes/report-steel.css": "0644",
}

files = []
for rel in txn["targets"]:
    fpath = target / rel
    digest = hashlib.sha256(fpath.read_bytes()).hexdigest()
    binfo = txn["backups"][rel]
    files.append({
        "path": rel,
        "mode": modes[rel],
        "sha256": digest,
        "backup": binfo["backup"],
        "backup_mode": binfo["backup_mode"],
        "backup_is_symlink": binfo["backup_is_symlink"],
        "backup_link_target": binfo.get("backup_link_target"),
    })

manifest = {
    "schema_version": 1,
    "prefix": prefix,
    "destdir": destdir,
    "files": files,
    "created_dirs": txn["manifest_created_dirs"],
}

manifest_path = target / "share/arxant-terminal/.install-manifest.json"
fd, tmp_name = tempfile.mkstemp(prefix=".arxant-manifest.", dir=str(manifest_path.parent))
try:
    with os.fdopen(fd, "w", encoding="utf-8") as stream:
        json.dump(manifest, stream, indent=2)
        stream.write("\n")
    os.chmod(tmp_name, 0o644)
    os.replace(tmp_name, manifest_path)
except Exception:
    if os.path.exists(tmp_name):
        os.unlink(tmp_name)
    raise
PY
    then
        printf '%s\n' 'error: failed to write install manifest; rolled back to pre-install state' >&2
        rollback_install "$txn_dir" "$target_prefix"
        exit 1
    fi

    rm -rf -- "$txn_dir"
    trap - EXIT HUP INT TERM
    printf 'installed arxant-terminal to %s (manifest: %s/share/arxant-terminal/.install-manifest.json)\n' \
        "$target_prefix" "$target_prefix"
}

uninstall_terminal() {
    resolve_install_target "$1"
    if_installed=$2
    command -v python3 >/dev/null 2>&1 || {
        printf '%s\n' 'error: python3 is required for terminal uninstall' >&2
        exit 1
    }
    manifest_path="$target_prefix/share/arxant-terminal/.install-manifest.json"
    if [ ! -f "$manifest_path" ]; then
        if [ "$if_installed" -eq 1 ]; then
            printf 'arxant-terminal is not installed at %s; nothing to remove\n' "$target_prefix"
            return 0
        fi
        printf 'error: no install manifest found at %s\n' "$manifest_path" >&2
        exit 1
    fi

    python3 - "$target_prefix" "$manifest_path" <<'PY'
import json
import os
import pathlib
import shutil
import stat
import sys
import tempfile

target = pathlib.Path(sys.argv[1]).resolve()
manifest_path = pathlib.Path(sys.argv[2])
manifest = json.loads(manifest_path.read_text(encoding="utf-8"))
if manifest.get("schema_version") != 1:
    raise SystemExit(f"error: unsupported install manifest schema in {manifest_path}")

def safe_rel(rel: str) -> pathlib.Path:
    if rel == "":
        return pathlib.Path(".")
    p = pathlib.PurePosixPath(rel)
    if p.is_absolute() or ".." in p.parts:
        raise SystemExit(f"error: unsafe relative path in manifest: {rel}")
    return pathlib.Path(*p.parts)

for entry in manifest.get("files", []):
    rel = safe_rel(entry["path"])
    dest = target / rel
    if dest.exists() or dest.is_symlink():
        if dest.is_dir() and not dest.is_symlink():
            raise SystemExit(f"error: refusing to unlink directory at {dest}")
        dest.unlink()
    backup_rel = entry.get("backup")
    if backup_rel:
        bpath = target / safe_rel(backup_rel)
        if bpath.exists() or bpath.is_symlink():
            dest.parent.mkdir(parents=True, exist_ok=True)
            fd, tmp_name = tempfile.mkstemp(prefix=".arxant-restore.", dir=str(dest.parent))
            os.close(fd)
            os.unlink(tmp_name)
            tmp_path = pathlib.Path(tmp_name)
            try:
                if entry.get("backup_is_symlink"):
                    os.symlink(entry["backup_link_target"], tmp_path)
                else:
                    shutil.copyfile(bpath, tmp_path)
                    if entry.get("backup_mode") is not None:
                        os.chmod(tmp_path, stat.S_IMODE(int(entry["backup_mode"])))
                os.replace(tmp_path, dest)
            finally:
                if tmp_path.exists() or tmp_path.is_symlink():
                    tmp_path.unlink()
            bpath.unlink()

manifest_path.unlink()

backup_root = target / "share/arxant-terminal/.install-backup"
if backup_root.is_dir():
    for root_dir, _, _ in os.walk(backup_root, topdown=False):
        try:
            os.rmdir(root_dir)
        except OSError:
            pass

for rel in reversed(manifest.get("created_dirs", [])):
    dpath = target if rel == "" else target / safe_rel(rel)
    try:
        dpath.rmdir()
    except OSError:
        pass
PY
    printf 'uninstalled arxant-terminal from %s\n' "$target_prefix"
}

if [ $# -lt 1 ]; then
    usage
fi
case $1 in
prepare)
    [ $# -eq 1 ] || usage
    build_terminal prepare 0
    exit 0
    ;;
build)
    if [ $# -eq 1 ]; then
        build_terminal build 0
    elif [ $# -eq 2 ] && [ "$2" = --verify-acceptance ]; then
        build_terminal build 1
    else
        usage
    fi
    exit 0
    ;;
verify-acceptance | --verify-acceptance)
    [ $# -eq 1 ] || usage
    verify_acceptance
    exit 0
    ;;
install)
    shift
    prefix_opt=
    while [ $# -gt 0 ]; do
        case $1 in
        --prefix)
            if [ $# -lt 2 ] || [ -z "$2" ]; then usage; fi
            prefix_opt=$2
            shift 2
            ;;
        --prefix=*)
            prefix_opt=${1#--prefix=}
            [ -n "$prefix_opt" ] || usage
            shift
            ;;
        *) usage ;;
        esac
    done
    install_terminal "$prefix_opt"
    exit 0
    ;;
uninstall)
    shift
    prefix_opt=
    if_installed=0
    while [ $# -gt 0 ]; do
        case $1 in
        --prefix)
            if [ $# -lt 2 ] || [ -z "$2" ]; then usage; fi
            prefix_opt=$2
            shift 2
            ;;
        --prefix=*)
            prefix_opt=${1#--prefix=}
            [ -n "$prefix_opt" ] || usage
            shift
            ;;
        --if-installed)
            if_installed=1
            shift
            ;;
        *) usage ;;
        esac
    done
    uninstall_terminal "$prefix_opt" "$if_installed"
    exit 0
    ;;
sources)
    if [ $# -eq 1 ]; then
        :
    elif [ $# -eq 2 ]; then
        case $2 in arxant | ghostty | rio) ;; *) usage ;; esac
    else
        usage
    fi
    ;;
*) usage ;;
esac

command -v git >/dev/null 2>&1 || { printf '%s\n' 'error: git is required' >&2; exit 1; }
command -v python3 >/dev/null 2>&1 || { printf '%s\n' 'error: python3 is required' >&2; exit 1; }
command -v tar >/dev/null 2>&1 || { printf '%s\n' 'error: tar is required' >&2; exit 1; }

materialize() {
    name=$1
    # The lock file is data, not shell code. Require exactly the expected GitHub URL and a full ID.
    fields=$(python3 - desktop/upstream.lock.json "$name" <<'PY'
import json
import re
import sys

urls = {
    "arxant": "https://github.com/SWORDIntel/ARXANT.git",
    "ghostty": "https://github.com/ghostty-org/ghostty.git",
    "rio": "https://github.com/raphamorim/rio.git",
}
with open(sys.argv[1], encoding="utf-8") as stream:
    lock = json.load(stream)
if lock["schema_version"] != 1:
    raise ValueError("unsupported lock schema")
source = lock["sources"][sys.argv[2]]
if source["url"] != urls[sys.argv[2]] or not re.fullmatch(r"[0-9a-f]{40}", source["commit"]):
    raise ValueError("invalid locked source")
print(source["url"], source["commit"])
PY
    ) || { printf 'error: invalid lock entry for %s\n' "$name" >&2; exit 1; }
    # The validated URL and commit contain no whitespace or glob characters.
    # shellcheck disable=SC2086
    set -- $fields
    url=$1
    commit=$2
    dest=desktop/vendor/$name
    if [ -e "$dest" ] || [ -L "$dest" ]; then
        printf 'error: %s already exists; refusing to overwrite it\n' "$dest" >&2
        exit 1
    fi
    mkdir -p desktop/vendor
    stage=$(mktemp -d desktop/vendor/.stage.XXXXXXXX)
    trap 'rm -rf "$stage"' EXIT HUP INT TERM
    git init --bare -q "$stage/repo"
    git -C "$stage/repo" fetch -q --no-tags --depth=1 "$url" "$commit"
    actual=$(git -C "$stage/repo" rev-parse --verify 'FETCH_HEAD^{commit}')
    [ "$actual" = "$commit" ] || {
        printf 'error: fetched %s, expected %s\n' "$actual" "$commit" >&2
        exit 1
    }
    mkdir "$stage/source"
    # The archive is created locally from the verified Git object; no remote archive is downloaded.
    git -C "$stage/repo" archive --format=tar "$commit" | tar -xf - -C "$stage/source"
    mv "$stage/source" "$dest"
    rm -rf "$stage"
    trap - EXIT HUP INT TERM
    printf 'materialized %s at %s (%s)\n' "$name" "$dest" "$commit"
}

if [ $# -eq 2 ]; then
    materialize "$2"
else
    for component in arxant ghostty rio; do
        materialize "$component"
    done
fi
