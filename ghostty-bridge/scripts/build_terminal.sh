#!/bin/sh
# Build and accept the HACKY-DMA-BUF interop renderer (no Ghostty application).
# The full Ghostty GTK application build/install lives in the ARXANT repository;
# this reference repository verifies the renderer crate and the GTK handoff.
set -eu

cd "$(dirname "$0")/../.."

usage() {
    printf '%s\n' 'usage: scripts/build_terminal.sh prepare' \
        '       scripts/build_terminal.sh build' \
        '       scripts/build_terminal.sh verify-acceptance' >&2
    exit 2
}

PROJECT_ROOT=$(pwd)
BUILD_DIR=${BUILD_DIR:-"$PROJECT_ROOT/build-terminal"}
case $BUILD_DIR in
    /*) ;;
    *) BUILD_DIR="$PROJECT_ROOT/$BUILD_DIR" ;;
esac
CARGO_TARGET_DIR=${CARGO_TARGET_DIR:-"$BUILD_DIR/cargo-target"}
case $CARGO_TARGET_DIR in
    /*) ;;
    *) CARGO_TARGET_DIR="$PROJECT_ROOT/$CARGO_TARGET_DIR" ;;
esac

check_renderer_tree() {
    [ -f "$PROJECT_ROOT/renderer/Cargo.toml" ] || {
        printf 'error: missing renderer/Cargo.toml\n' >&2
        exit 1
    }
    [ -f "$PROJECT_ROOT/vendor/rio/sugarloaf/Cargo.toml" ] || {
        printf 'error: vendor/rio/sugarloaf is missing; restore the pinned Rio vendor tree\n' >&2
        exit 1
    }
    [ -f "$PROJECT_ROOT/renderer/arxant_renderer.zig" ] || {
        printf 'error: ARXANT renderer module not found: renderer/arxant_renderer.zig\n' >&2
        exit 1
    }
}

prepare() {
    check_renderer_tree
    rust_target=$(rustc -vV | awk '$1 == "host:" {print $2}')
    if [ -z "$rust_target" ]; then
        printf 'error: rustc did not report a native host target\n' >&2
        exit 1
    fi
    CARGO_TARGET_DIR="$CARGO_TARGET_DIR" cargo fetch \
        --manifest-path "$PROJECT_ROOT/renderer/Cargo.toml" \
        --locked --target "$rust_target"
    printf 'prepared locked Rust dependencies for renderer/Cargo.toml\n'
}

build() {
    check_renderer_tree
    CARGO_TARGET_DIR="$CARGO_TARGET_DIR" cargo build \
        --manifest-path "$PROJECT_ROOT/renderer/Cargo.toml" --release --frozen
    arxant_lib="$CARGO_TARGET_DIR/release/libarxant_renderer.a"
    if [ ! -f "$arxant_lib" ]; then
        printf 'error: expected static renderer library not found at %s\n' "$arxant_lib" >&2
        exit 1
    fi
    printf 'built interop renderer static library at %s\n' "$arxant_lib"
}

verify_acceptance() {
    if [ -z "${WAYLAND_DISPLAY:-}" ] && [ -z "${DISPLAY:-}" ]; then
        printf 'error: runtime GTK acceptance requires WAYLAND_DISPLAY or DISPLAY\n' >&2
        exit 1
    fi
    build
    BUILD_DIR="$BUILD_DIR" "$PROJECT_ROOT/ghostty-bridge/scripts/test_terminal_handoff.sh"
    printf 'verified runtime GTK acceptance (renderer ABI frame handoff)\n'
}

if [ $# -lt 1 ]; then
    usage
fi
case $1 in
prepare)
    [ $# -eq 1 ] || usage
    prepare
    ;;
build)
    [ $# -eq 1 ] || usage
    build
    ;;
verify-acceptance | --verify-acceptance)
    [ $# -eq 1 ] || usage
    verify_acceptance
    ;;
*)
    usage
    ;;
esac
