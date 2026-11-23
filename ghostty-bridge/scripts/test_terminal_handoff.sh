#!/bin/sh
# Verify the renderer C ABI frame lease through a real GTK4 Wayland or X11 texture consumer.
set -eu

cd "$(dirname "$0")/.."

if [ -z "${WAYLAND_DISPLAY:-}" ] && [ -z "${DISPLAY:-}" ]; then
    printf '%s\n' 'error: WAYLAND_DISPLAY or DISPLAY is required for the GTK handoff test' >&2
    exit 1
fi

# The control and renderer interfaces are display-neutral (AT-07); only presentation picks a
# backend here. Honour an explicit ARXANT_HANDOFF_BACKEND override (or GDK_BACKEND), validate
# that the selected backend matches a live WAYLAND_DISPLAY or DISPLAY path, and otherwise prefer
# a display server whose socket actually exists instead of handing GTK a stale Wayland name.
wayland_reachable() {
    case ${WAYLAND_DISPLAY:-} in
        '') return 1 ;;
        /*) [ -S "$WAYLAND_DISPLAY" ] ;;
        *) [ -S "${XDG_RUNTIME_DIR:-}/$WAYLAND_DISPLAY" ] ;;
    esac
}

validate_backend() {
    var_name=$1
    var_val=$2
    case $var_val in
        '' | x11 | wayland) ;;
        *)
            printf 'error: %s=%s is neither x11 nor wayland\n' "$var_name" "$var_val" >&2
            exit 1
            ;;
    esac
}

validate_backend ARXANT_HANDOFF_BACKEND "${ARXANT_HANDOFF_BACKEND:-}"
validate_backend GDK_BACKEND "${GDK_BACKEND:-}"

backend=
if [ -n "${ARXANT_HANDOFF_BACKEND:-}" ]; then
    backend=$ARXANT_HANDOFF_BACKEND
elif [ -n "${GDK_BACKEND:-}" ]; then
    backend=$GDK_BACKEND
elif wayland_reachable; then
    backend=wayland
elif [ -n "${DISPLAY:-}" ]; then
    backend=x11
else
    printf '%s\n' 'error: no live Wayland socket and no DISPLAY for the GTK handoff test' >&2
    exit 1
fi

case $backend in
    wayland)
        if [ -z "${WAYLAND_DISPLAY:-}" ]; then
            printf '%s\n' 'error: wayland backend requested, but WAYLAND_DISPLAY is unset' >&2
            exit 1
        fi
        if ! wayland_reachable; then
            printf 'error: wayland backend requested, but WAYLAND_DISPLAY=%s is not reachable\n' \
                "$WAYLAND_DISPLAY" >&2
            exit 1
        fi
        ;;
    x11)
        if [ -z "${DISPLAY:-}" ]; then
            printf '%s\n' 'error: x11 backend requested, but DISPLAY is unset' >&2
            exit 1
        fi
        ;;
esac

for pkg in gtk4 epoxy; do
    if ! pkg-config --exists "$pkg"; then
        printf 'error: %s development files unavailable via pkg-config\n' "$pkg" >&2
        exit 1
    fi
done

pkg_list="gtk4 epoxy"
if pkg-config --exists x11; then
    pkg_list="$pkg_list x11"
fi

build_dir=${BUILD_DIR:-"${TMPDIR:-/tmp}/arxant-terminal-handoff"}
case $build_dir in
    /*) ;;
    *) build_dir="$(pwd)/$build_dir" ;;
esac
# Honour CARGO_TARGET_DIR for Cargo build isolation (used by concurrent test lanes); it
# otherwise defaults to a cargo subdirectory of the build directory.
if [ -n "${CARGO_TARGET_DIR:-}" ]; then
    cargo_target=$CARGO_TARGET_DIR
else
    cargo_target="$build_dir/cargo"
fi
case $cargo_target in
    /*) ;;
    *) cargo_target="$(pwd)/$cargo_target" ;;
esac
cc=${CC:-cc}
mkdir -p "$build_dir"

cargo build --offline --manifest-path desktop/renderer/Cargo.toml --target-dir "$cargo_target"
# pkg-config emits compiler arguments; intentional splitting preserves them as arguments.
# shellcheck disable=SC2046,SC2086
"$cc" -std=c11 -Wall -Wextra -Werror -Wno-error=deprecated-declarations \
    $(pkg-config --cflags $pkg_list) \
    -Idesktop/renderer/include \
    desktop/renderer/tests/gtk_x11_handoff.c \
    "$cargo_target/debug/libarxant_renderer.a" \
    $(pkg-config --libs $pkg_list) -ldl -lpthread -lm \
    -o "$build_dir/gtk_x11_handoff"

printf 'terminal handoff: GDK_BACKEND=%s (WAYLAND_DISPLAY=%s DISPLAY=%s)\n' \
    "$backend" "${WAYLAND_DISPLAY:-unset}" "${DISPLAY:-unset}" >&2
GDK_BACKEND=$backend exec "$build_dir/gtk_x11_handoff"
