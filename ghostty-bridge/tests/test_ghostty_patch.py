"""Replay the captured Ghostty renderer source slice using only pinned local Git objects."""

import hashlib
import importlib.util
import json
import os
import shutil
import subprocess
import sys
from pathlib import Path

import pytest

ROOT = Path(__file__).resolve().parents[1]
SCRIPT = ROOT / "scripts/stage_ghostty.py"
SPEC = importlib.util.spec_from_file_location("stage_ghostty", SCRIPT)
stage_ghostty = importlib.util.module_from_spec(SPEC)
SPEC.loader.exec_module(stage_ghostty)
PATCH = ROOT / "patches/0001-arxant-renderer.patch"
MANIFEST = ROOT / "patches/PATCHSET.json"
OBJECTS = Path.home() / ".cache/terminal-provenance/ghostty.git"
VENDOR = ROOT.parent / "vendor/ghostty"
MATERIALIZED = ROOT / "changed-zig-sources"


def sha256(data):
    return hashlib.sha256(data).hexdigest()


def replay(destination, *, patch=PATCH, manifest=MANIFEST, objects=OBJECTS, commit=None,
           lock=ROOT / "upstream.lock.json"):
    return stage_ghostty.stage(objects=objects, build_dir=destination.parent, output=destination,
                               patch=patch, manifest=manifest, lock=lock, commit=commit)


def cli(build_dir, output, *extra):
    return subprocess.run([sys.executable, str(SCRIPT), "--objects", str(OBJECTS),
                           "--build-dir", str(build_dir), "--output", str(output), *extra],
                          cwd=build_dir, capture_output=True, text=True)

def test_replay_pinned_archive(tmp_path):
    pristine = tmp_path / "pristine"
    source = replay(pristine)
    assert len(source) == 25
    for entry in source:
        assert (pristine / entry["path"]).read_bytes() == (MATERIALIZED / entry["path"]).read_bytes()
    config = (pristine / "src/build/Config.zig").read_text()
    assert config.index("    config.arxant_terminal_host_lib =") < config.index("    // Feature Flags"), (
        "host options must remain inside Config.load before feature flags"
    )
    if VENDOR.is_dir():
        assert config.count("arxant-renderer-module") == 2
        assert ".root_source_file = b.graph.cwdRelativePath(cfg.arxant_renderer_module)" in (
            pristine / "src/build/SharedDeps.zig"
        ).read_text()
        for entry in source:
            assert sha256((VENDOR / entry["path"]).read_bytes()) == entry["sha256"], (
                "vendor differs from staged patch: " + entry["path"]
            )
        paths = {path.relative_to(tree).as_posix()
                 for tree in (pristine, VENDOR)
                 for path in (tree / "src").rglob("*.zig")}
        drift = {path for path in paths if
                 (not (pristine / path).is_file() or not (VENDOR / path).is_file() or
                  (pristine / path).read_bytes() != (VENDOR / path).read_bytes())}
        assert not drift, "vendor Zig source differs outside captured patch: " + repr(sorted(drift))
        assert (pristine / "build.zig").read_bytes() == (VENDOR / "build.zig").read_bytes()


def test_arxant_rust_handles_are_worker_owned(tmp_path):
    tree = VENDOR if VENDOR.is_dir() else tmp_path / "pristine"
    if not VENDOR.is_dir():
        replay(tree)
    device = (tree / "src/renderer/arxant/Device.zig").read_text()
    api = (tree / "src/renderer/Arxant.zig").read_text()
    generic = (tree / "src/renderer/generic.zig").read_text()
    thread = (tree / "src/renderer/Thread.zig").read_text()

    assert "at_renderer_create" not in device and "at_renderer_destroy" not in device
    assert "pub const worker_owned_resources = true;" in api
    assert "at_surface_create" not in api.split("pub fn threadEnter", 1)[0]
    enter = api.split("pub fn threadEnter", 1)[1].split("pub fn threadExit", 1)[0]
    exit_ = api.split("pub fn threadExit", 1)[1].split("pub fn deinit", 1)[0]
    deinit = api.split("pub fn deinit", 1)[1].split("pub fn surfaceSize", 1)[0]
    assert enter.index("at_renderer_create") < enter.index("at_surface_create")
    assert exit_.index("at_surface_destroy") < exit_.index("at_renderer_destroy")
    assert "at_surface_destroy" not in deinit and "at_renderer_destroy" not in deinit
    assert 'if (comptime @hasDecl(GraphicsAPI, "worker_owned_resources")) {\n' \
           '                self.latest_frame.deinit(global.io());' in generic
    assert generic.index("self.latest_frame.deinit(global.io());", generic.index("pub fn threadExit")) < \
           generic.index("self.api.threadExit();")
    assert "try self.renderer.threadEnter(self.surface);\n    defer self.renderer.threadExit();" in thread


def test_arxant_renderer_handles_stay_on_worker_thread(tmp_path):
    """Rust binds renderer/surface handles to their creating thread.

    Creating a surface before the renderer worker starts makes every later
    `at_surface_resize`/submit fail with AT_INVALID_ARGUMENT, so the handle
    lifecycle must live entirely inside threadEnter/threadExit, and the GTK
    thread may only touch consumer-safe frame calls.
    """
    tree = VENDOR if VENDOR.is_dir() else tmp_path / "pristine"
    if not VENDOR.is_dir():
        replay(tree)
    api = (tree / "src/renderer/Arxant.zig").read_text()
    gtk = (tree / "src/apprt/gtk/class/render_surface.zig").read_text()
    renderer = (tree / "src/renderer.zig").read_text()

    # Only the thread callbacks may create/mutate/destroy the Rust handles.
    handle_calls = (
        "at_renderer_create(",
        "at_renderer_destroy(",
        "at_surface_create(",
        "at_surface_destroy(",
    )
    enter = api.split("pub fn threadEnter", 1)[1].split("pub fn threadExit", 1)[0]
    exit_ = api.split("pub fn threadExit", 1)[1].split("pub fn deinit", 1)[0]
    for call in handle_calls:
        assert api.count(call) == enter.count(call) + exit_.count(call), (
            f"{call} must only appear inside threadEnter/threadExit"
        )

    # Renderer and its route policy precede surface creation on the way up.
    assert enter.index("at_renderer_create(") < enter.index("self.device.configure(")
    assert enter.index("self.device.configure(") < enter.index("at_surface_create(")
    # ... and surface precedes renderer on the way down.
    assert exit_.index("at_surface_destroy(") < exit_.index("at_renderer_destroy(")

    # The route policy is applied only through Device.configure, which the
    # worker calls after creating the renderer and before the surface exists.
    device = (tree / "src/renderer/arxant/Device.zig").read_text()
    assert "at_renderer_set_route_policy(" in device
    assert api.count("self.device.configure(") == 1
    assert api.count("at_renderer_set_route_policy(") == 0

    # The GTK snapshot path runs on the main thread: it may take frames and
    # report consumer completion, but never mutate a renderer/surface handle.
    for call in (*handle_calls, "at_renderer_set_route_policy("):
        assert call not in gtk
    assert "core.renderer.takeFrame()" in gtk
    assert "core.reportPresentationHealth(.unhealthy)" in gtk

    # Health changes are marshalled to the worker instead of applied inline.
    thread_src = (tree / "src/renderer/Thread.zig").read_text()
    assert ".presentation_health => |v| self.renderer.setPresentationHealth(v)" in thread_src

    # The runtime probe is a throwaway handle created and destroyed on the
    # caller's thread, never leaked into the real device.
    probe = renderer.split("fn probeVulkanAvailable", 1)[1].split("};\n\nconst RuntimeRenderer", 1)[0]
    assert probe.index("at_renderer_create(") < probe.index("defer arxant_abi.at_renderer_destroy(")


def test_arxant_dmabuf_lease_reaches_gdk_destroy(tmp_path):
    tree = VENDOR if VENDOR.is_dir() else tmp_path / "pristine"
    if not VENDOR.is_dir():
        replay(tree)
    api = (tree / "src/renderer/Arxant.zig").read_text()
    gtk = (tree / "src/apprt/gtk/class/render_surface.zig").read_text()
    generic = (tree / "src/renderer/generic.zig").read_text()
    rust = (ROOT.parent / "renderer/src/lib.rs").read_text()

    poll = rust.split("pub unsafe extern \"C\" fn at_surface_poll_frame(", 1)[1]
    poll = poll.split("pub unsafe extern \"C\" fn ", 1)[0]
    assert "kind: AtFrameKind::Memory as u32" in poll
    assert "num_planes: 0" in poll
    assert "kind: AtFrameKind::Dmabuf as u32" in poll
    assert "poll_dmabuf_frame" in poll

    dmabuf = api.split("if (af.kind == @backingInt(arxant.FrameKind.dmabuf)) {", 1)[1]
    dmabuf = dmabuf.split("if (af.kind == @backingInt(arxant.FrameKind.memory)) {", 1)[0]
    frame_type = api.split("pub const DmabufFrame = struct {", 1)[1].split("\n    };", 1)[0]
    assert "errdefer arxant.at_frame_release(&af);" in dmabuf
    assert "errdefer planes.deinit();" in dmabuf
    assert "std.posix.system.dup(src_fd)" in dmabuf
    assert ".arxant_frame = af" in dmabuf
    assert "arxant_frame: arxant.ExportedFrame" in frame_type
    assert frame_type.index("self.planes.deinit();") < frame_type.index("arxant.at_frame_release(&frame);")
    assert "if (self.latest) |*old| old.deinit();" in generic
    assert "if (self.latest) |*v| v.deinit();" in generic

    build = gtk.split("fn rebuildDmabufTexture(", 1)[1].split("const MemoryHolder", 1)[0]
    assert "frame: anytype" in build  # GL and ARXANT both use the generic holder
    assert "errdefer frame_mut.deinit();" in build  # allocation or build failure
    assert "frame: @TypeOf(frame)" in build
    assert ".frame = frame" in build
    assert "Holder.destroy," in build and "holder," in build
    assert build.index("holder.frame.deinit();") < build.index("holder.alloc.destroy(holder);")
    assert build.index("const texture = builder.build(") < build.index("priv.texture = texture;")
    assert "frame.deinit();" not in build.split("// Swap out the old texture.", 1)[1]


def test_arxant_dmabuf_deinit_closes_fds_before_releasing_lease(tmp_path):
    zig = os.environ.get("ZIG_BIN") or shutil.which("zig") or str(
        Path.home() / ".local/opt/zig-0.17.0/bin/zig"
    )
    if not (Path(zig).is_file() and os.access(zig, os.X_OK)):
        pytest.skip("Zig 0.17 is unavailable; static lease checks still run")
    tree = VENDOR if VENDOR.is_dir() else tmp_path / "pristine"
    if not VENDOR.is_dir():
        replay(tree)
    api = (tree / "src/renderer/Arxant.zig").read_text()
    body = api.split("pub const DmabufFrame = struct {", 1)[1].split("\n    };", 1)[0]
    (tmp_path / "Dmabuf.zig").write_bytes((tree / "src/renderer/Dmabuf.zig").read_bytes())
    (tmp_path / "lease_test.zig").write_text("""
const std = @import("std");
const Dmabuf = @import("Dmabuf.zig");
extern "c" fn pipe([*c]c_int) c_int;
extern "c" fn dup(c_int) c_int;
extern "c" fn fcntl(c_int, c_int) c_int;
extern "c" fn close(c_int) c_int;
var released: usize = 0;
var fd_at_release: c_int = -1;
const arxant = struct {
    pub const ExportedFrame = struct { fd: c_int };
    pub fn at_frame_release(frame: *ExportedFrame) void {
        released += 1;
        fd_at_release = fcntl(frame.fd, 1); // F_GETFD: -1 means already closed.
    }
};
const DmabufFrame = struct {
""" + body + "\n};\n" + """
test "DMA-BUF deinit closes the duplicated FD then releases one lease" {
    var fds: [2]c_int = undefined;
    try std.testing.expectEqual(@as(c_int, 0), pipe(&fds));
    defer _ = close(fds[1]);
    const leased_fd = dup(fds[0]);
    try std.testing.expect(leased_fd >= 0);
    try std.testing.expectEqual(@as(c_int, 0), close(fds[0]));
    try std.testing.expect(fcntl(leased_fd, 1) >= 0);
    var planes: Dmabuf.Planes = .{ .count = 1 };
    planes.fds[0] = leased_fd;
    const frame: DmabufFrame = .{
        .width = 1, .height = 1, .fourcc = 0, .modifier = 0,
        .premultiplied = false, .planes = planes,
        .arxant_frame = .{ .fd = leased_fd },
    };
    frame.deinit();
    try std.testing.expectEqual(@as(usize, 1), released);
    try std.testing.expectEqual(@as(c_int, -1), fd_at_release);
    try std.testing.expectEqual(@as(c_int, -1), fcntl(leased_fd, 1));
}
""")
    result = subprocess.run([zig, "test", "lease_test.zig", "-lc",
                             "--cache-dir", str(tmp_path / "cache"),
                             "--global-cache-dir", str(tmp_path / "global-cache")],
                            cwd=tmp_path, capture_output=True, text=True, timeout=120)
    assert result.returncode == 0, result.stdout + result.stderr


def test_arxant_renderer_route_and_opaque_fd_gl(tmp_path):
    tree = VENDOR if VENDOR.is_dir() else tmp_path / "pristine"
    if not VENDOR.is_dir():
        replay(tree)
    api = (tree / "src/renderer/Arxant.zig").read_text()
    device = (tree / "src/renderer/arxant/Device.zig").read_text()
    gtk = (tree / "src/apprt/gtk/class/render_surface.zig").read_text()
    surface = (tree / "src/apprt/gtk/class/surface.zig").read_text()
    header = (ROOT.parent / "renderer/include/arxant_renderer.h").read_text()

    # The route ABI is wired, not merely declared.
    assert "at_renderer_set_route_policy" in device
    assert "at_renderer_get_route_policy" in device
    assert "at_renderer_query_capabilities" in device
    assert 'pub const route_env = "ARXANT_TERMINAL_RENDERER";' in device
    configure = device.split("pub fn configure(", 1)[1].split("fn transportFromCapabilities", 1)[0]
    assert configure.index("at_renderer_set_route_policy") < \
        configure.index("at_renderer_get_route_policy") < \
        configure.index("at_renderer_query_capabilities")
    # Fix the producer's route to the probed consumer transport before surface creation.
    assert configure.index("self.transport = transportFromCapabilities(caps)") < configure.index(
        "selected_policy.preferred_transport = @intFromEnum(self.transport)"
    ) < configure.index("at_renderer_set_route_policy(renderer, &selected_policy)")
    assert "return mapResultError(pin_res);" in configure
    # The policy must be settled before the surface transport is fixed.
    enter = api.split("pub fn threadEnter", 1)[1].split("pub fn threadExit", 1)[0]
    assert enter.index("self.device.configure(") < enter.index("arxant.at_surface_create(")
    assert ".flags = self.device.surfaceFlags()" in enter
    assert "AT_SURFACE_FLAG_OPAQUE_FD_GL" in device and "AT_RENDERER_FLAG_ENABLE_OPAQUE_FD_GL" in device

    # Opaque-FD GL export/consumer lifecycle.
    assert "opaque_fd_gl: OpaqueFdGlFrame," in api
    assert "at_surface_poll_opaque_fd_frame" in api
    assert "at_opaque_fd_gl_desc_validate" in api
    assert "at_opaque_fd_frame_notify_consumer_done" in api
    assert "at_opaque_fd_frame_release" in api
    for symbol in ("at_surface_poll_opaque_fd_frame", "at_opaque_fd_frame_notify_consumer_done",
                   "at_opaque_fd_frame_release", "at_opaque_fd_gl_desc_validate"):
        assert symbol in header
    frame_type = api.split("pub const OpaqueFdGlFrame = struct {", 1)[1].split("\n    };", 1)[0]
    assert frame_type.index("pub fn notifyConsumerDone") < frame_type.index("pub fn deinit")
    assert "at_opaque_fd_frame_release(&frame);" in frame_type
    present = api.split("pub fn present(", 1)[1].split("fn pollOpaqueFdFrame", 1)[0]
    # Zero-copy first, then the always-available CPU frame.
    assert present.index("self.device.prefersOpaqueFdGl()") < present.index("at_surface_poll_frame")
    assert "return error.UnsupportedFrameKind" in api
    # Unhealthy presentation downgrades to CPU memory and stops polling opaque-FD.
    assert "presentation_health == .unhealthy" in present
    assert "self.downgradeToMemory()" in present
    assert "fn downgradeToMemory" in api and "fn downgradeToMemory" in device
    assert "preferred_transport = @intFromEnum(arxant.TransportKind.memory)" in device

    # The GTK consumer imports the FD, waits, fences, notifies once, releases.
    import_fn = gtk.split("fn rebuildOpaqueFdGlTexture", 1)[1].split("/// Build a `GdkDmabufTexture`", 1)[0]
    assert "glImportMemoryFdEXT" in import_fn
    assert "glImportSemaphoreFdEXT" in import_fn and "glWaitSemaphoreEXT" in import_fn
    assert "glFenceSync" in import_fn
    assert "gdk_gl_texture_builder_set_sync" in import_fn
    assert import_fn.index("notifyConsumerDone(false)") < import_fn.index("holder.frame.deinit();")
    assert "GL_EXT_memory_object_fd" in gtk and "GL_EXT_semaphore_fd" in gtk
    # Reverse semaphore signaling: import the consumer sync FD, signal before the
    # texture is deleted, and clear the GDK GL context on every exit path.
    assert "glSignalSemaphoreEXT" in import_fn
    assert "signal_semaphore" in import_fn
    assert "consumer_sync_fd" in import_fn and "glFlush" in import_fn
    # 0005: save/restore the previously-current GL context instead of
    # unconditionally clearing it (GLX dispatch is context-sensitive).
    assert "fn saveGlContext" in gtk and "fn restoreGlContext" in gtk
    assert "gdk_gl_context_clear_current()" in gtk
    assert import_fn.count("restoreGlContext") >= 2
    assert gtk.index("fn saveGlContext") < gtk.index("fn rebuildOpaqueFdGlTexture")
    # The GL probe is reported to the renderer before the transport is chosen.
    probe = surface.split("pub fn renderDeviceOptions", 1)[1].split("//---------------------------------------------------------------", 1)[0]
    assert "fillGlProbe(&probe)" in probe and "options.gl_probe = probe" in probe
    # Existing dmabuf/memory paths stay intact.
    assert "fn rebuildDmabufTexture" in gtk and "fn rebuildMemoryTexture" in gtk


def test_arxant_dmabuf_retries_zero_copy_route_and_telemetry(tmp_path):
    tree = VENDOR if VENDOR.is_dir() else tmp_path / "pristine"
    if not VENDOR.is_dir():
        replay(tree)
    opengl = (tree / "src/renderer/OpenGL.zig").read_text()
    gtk = (tree / "src/apprt/gtk/class/render_surface.zig").read_text()
    api = (tree / "src/renderer/Arxant.zig").read_text()
    renderer = (tree / "src/renderer.zig").read_text()
    surface = (tree / "src/Surface.zig").read_text()
    thread = (tree / "src/renderer/Thread.zig").read_text()
    generic = (tree / "src/renderer/generic.zig").read_text()

    # 0004: bounded DMA-BUF retries in the OpenGL consumer; failures degrade
    # the context instead of retrying forever.
    assert "const dmabuf_failure_limit = 3;" in opengl
    assert "dmabuf_failures: u8 = 0," in opengl
    assert "self.dmabuf_failures < dmabuf_failure_limit" in opengl

    # 0007: failed DmabufTextureBuilder GError values are freed.
    assert "defer err.free();" in gtk
    # 0007: unhealthy presentation downgrades to memory before any further
    # submit work, not after a GPU-only frame has been enqueued.
    submit = api.split("pub fn submitFrame", 1)[1]
    assert "r.presentationHealth() == .unhealthy" in submit
    assert submit.index("self.downgradeToMemory();") < submit.index("screen_w")

    # 0008: explicit .vulkan keeps the plain availability probe; .auto only
    # selects Vulkan when the negotiated transport is zero-copy.
    assert (
        "fn probeVulkanAvailable(options: Arxant.Device.Options, require_zero_copy: bool) bool"
        in renderer
    )
    assert "if (probeVulkanAvailable(options, false))" in renderer
    assert "if (probeVulkanAvailable(options, true))" in renderer
    assert "caps.selected_transport == @intFromEnum(arxant_abi.TransportKind.dmabuf) or" in renderer
    assert "caps.selected_transport == @intFromEnum(arxant_abi.TransportKind.opaque_fd_gl)" in renderer

    # 0006: frame latency telemetry is wired across the whole pipeline.
    for symbol in ("takeFrameProducedNs", "markInputTimestamp", "consumeInputTimestamp"):
        assert symbol in renderer and symbol in generic
    assert "t.renderer.markInputTimestamp();" in thread
    assert "self.renderer.markInputTimestamp();" in surface
    assert "input_to_frame_ms=" in gtk


def test_gtk_host_control_integration(tmp_path):
    tree = VENDOR if VENDOR.is_dir() else tmp_path / "pristine"
    if not VENDOR.is_dir():
        replay(tree)
    host = (tree / "src/apprt/gtk/arxant_host.zig").read_text()
    app = (tree / "src/apprt/gtk/class/application.zig").read_text()
    surface = (tree / "src/apprt/gtk/class/surface.zig").read_text()
    shared = (tree / "src/build/SharedDeps.zig").read_text()
    config = (tree / "src/build/Config.zig").read_text()
    manifest = json.loads(MANIFEST.read_text())

    # The host module ships in the patch set and owns real identity.
    assert "src/apprt/gtk/arxant_host.zig" in [entry["path"] for entry in manifest["changed_sources"]]
    assert "src/apprt/gtk/class/application.zig" in [
        entry["path"] for entry in manifest["changed_sources"]
    ]
    assert "terminal_host_grants_new" in host
    assert "terminal_host_launch_registry_new" in host
    assert "terminal_host_gtk_bridge_new" in host
    assert "terminal_host_dispatch_new" in host
    assert "terminal_host_server_start" in host
    assert "terminal_host_launch_set_foreground_group" in host
    assert "terminal_host_launch_child_exited" in host
    # Identity is random, never taken from the environment or a request.
    assert "std.Random.IoSource" in host
    assert 'getPosix("XDG_RUNTIME_DIR")' in host
    assert "mkdir(dir.ptr, 0o700)" in host and "chmod(dir.ptr, 0o700) != 0" in host

    # Every dispatch op the C dispatcher can advertise is implemented,
    # including bounded pane capture.
    assert ".capture = onCapture," in host
    assert '"capture",' in host
    for cb in ("onHello", "onCreatePane", "onControlPane", "onSendInput", "onCapture",
               "onSetStatus", "onQueryEvents", "onAttachLaunch", "onLaunchStatus",
               "onCancelActive"):
        assert f".{cb} = " in host or f"fn {cb}" in host, cb
    assert '.create_pane = onCreatePane,' in host
    assert 'surface_status", json.string("created")' in host
    assert 'attachment_status", json.string("pending")' in host
    assert '"nonce"' in host
    assert "hostCapturePane" in app
    assert "renderer_state.mutex.lockUncancelable" in app
    assert "ARXANT_TERMINAL_THEME_DIR" in app
    assert "ARXANT_TERMINAL_THEME" in app
    assert 'loadCustomCss' in app and app.index("loadArxantThemeCss") < app.index('config.@"gtk-custom-css"')

    # Child PTY identity is exported and inherited values are stripped.
    env_names = host.split("pub const env_names = [_][]const u8{", 1)[1].split("};", 1)[0]
    for name in ("env_socket", "env_instance", "env_generation", "env_session", "env_pane",
                 "env_token", "env_launch_id", "env_launch_nonce"):
        assert name in env_names, name
    for var in ("ARXANT_TERMINAL_SOCKET", "ARXANT_TERMINAL_INSTANCE", "ARXANT_TERMINAL_GENERATION",
                "ARXANT_TERMINAL_SESSION", "ARXANT_TERMINAL_PANE", "ARXANT_TERMINAL_TOKEN",
                "ARXANT_TERMINAL_LAUNCH_ID", "ARXANT_TERMINAL_LAUNCH_NONCE"):
        assert var in host, var
    env_fn = surface.split("pub fn defaultTermioEnv", 1)[1].split("fn applyArxantHostEnv", 1)[0]
    assert env_fn.index("arxant_host.Host.env_names") < env_fn.index("applyArxantHostEnv")
    assert "orderedRemove(name)" in env_fn
    assert "host.putEnv(env, binding)" in surface

    # GTK owns the host lifetime and fails a pending launch closed on child exit.
    startup = app.split("fn startup(", 1)[1].split("fn startupXev", 1)[0]
    assert "startupArxantHost" in startup
    deinit = app.split("pub fn deinit(self: *Self) void {", 1)[1].split("priv.config.unref();", 1)[0]
    assert "host.deinit()" in deinit
    assert "host.childExited" in surface
    assert "host.launchNeedsForegroundGroup" in surface

    # Build wiring ships the archive and every library it needs.
    for lib in ("glib-2.0", "jansson", "pthread", "epoxy"):
        assert f'linkSystemLibrary("{lib}"' in shared, lib
    assert "arxant_terminal_host_lib" in config
    assert "arxant_terminal_host_include_root" in config
    host_block = shared.split("self.config.arxant_terminal_host_lib.len > 0", 1)[1]
    assert "addObjectFile(host_lib_path)" in host_block
    assert "addIncludePath(host_include_path)" in host_block


def test_tampered_archive_fingerprint_rejected(tmp_path):
    locked = json.loads((ROOT / "upstream.lock.json").read_text())
    locked["sources"]["ghostty"]["snapshot_sha256"] = "0" * 64
    tampered = tmp_path / "lock.json"
    tampered.write_text(json.dumps(locked))
    with pytest.raises(ValueError, match="pinned Ghostty archive fingerprint mismatch"):
        replay(tmp_path / "pristine", lock=tampered)


def test_tampered_patch_rejected(tmp_path):
    tampered = tmp_path / "tampered.patch"
    tampered.write_bytes(PATCH.read_bytes() + b"\n# tampered\n")
    with pytest.raises(ValueError, match="patch digest mismatch"):
        replay(tmp_path / "pristine", patch=tampered)
    assert not (tmp_path / "pristine").exists()


def test_missing_base_rejected(tmp_path):
    with pytest.raises(ValueError, match="missing pinned Ghostty base object"):
        replay(tmp_path / "pristine", commit="0" * 40)
    assert not (tmp_path / "pristine").exists()


def test_tampered_post_patch_hash_rejected(tmp_path):
    record = json.loads(MANIFEST.read_text())
    record["changed_sources"][0]["sha256"] = "0" * 64
    tampered = tmp_path / "manifest.json"
    tampered.write_text(json.dumps(record))
    with pytest.raises(ValueError, match="replayed source hash mismatch"):
        replay(tmp_path / "pristine", manifest=tampered)


def test_cli_stages_explicit_output_without_vendor_changes(tmp_path):
    output = tmp_path / "build/ghostty"
    output.parent.mkdir()
    vendor_source = VENDOR / "src/renderer.zig"
    before = vendor_source.stat().st_mtime_ns if vendor_source.is_file() else None
    result = cli(output.parent, output)
    assert result.returncode == 0, result.stderr
    assert output.is_dir()
    assert sha256((output / "src/renderer.zig").read_bytes()) == next(
        entry["sha256"] for entry in json.loads(MANIFEST.read_text())["changed_sources"]
        if entry["path"] == "src/renderer.zig"
    )
    assert not list(output.parent.glob(".ghostty-stage-*"))
    assert (vendor_source.stat().st_mtime_ns if vendor_source.is_file() else None) == before


def test_cli_stages_beneath_enclosing_git_checkout(tmp_path, monkeypatch):
    subprocess.run(["git", "init", "-q", str(tmp_path)], check=True)
    monkeypatch.setenv("GIT_DIR", str(tmp_path / ".git"))
    build_dir = tmp_path / "build"
    build_dir.mkdir()
    result = cli(build_dir, build_dir / "ghostty")
    assert result.returncode == 0, result.stderr
    assert (build_dir / "ghostty/src/renderer.zig").is_file()
    assert not (tmp_path / "src").exists()


@pytest.mark.parametrize("kind, message", [
    ("lock", "pinned Ghostty archive fingerprint mismatch"),
    ("patch", "patch digest mismatch"),
    ("base", "pinned archive source hash mismatch"),
    ("after", "replayed source hash mismatch"),
])
def test_cli_rejects_corruption_without_publishing(tmp_path, kind, message):
    output = tmp_path / "ghostty"
    if kind == "lock":
        data = json.loads((ROOT / "upstream.lock.json").read_text())
        data["sources"]["ghostty"]["snapshot_sha256"] = "0" * 64
        override = tmp_path / "lock.json"
        override.write_text(json.dumps(data))
        args = ("--lock", str(override))
    elif kind == "patch":
        override = tmp_path / "tampered.patch"
        override.write_bytes(PATCH.read_bytes() + b"\n# tampered\n")
        args = ("--patch", str(override))
    else:
        data = json.loads(MANIFEST.read_text())
        data["changed_sources"][0]["base_sha256" if kind == "base" else "sha256"] = "0" * 64
        override = tmp_path / "manifest.json"
        override.write_text(json.dumps(data))
        args = ("--manifest", str(override))
    result = cli(tmp_path, output, *args)
    assert result.returncode != 0
    assert message in result.stderr
    assert not output.exists()
    assert not list(tmp_path.glob(".ghostty-stage-*"))


def test_cli_refuses_existing_output(tmp_path):
    output = tmp_path / "ghostty"
    output.mkdir()
    marker = output / "keep"
    marker.write_text("untouched")
    result = cli(tmp_path, output)
    assert result.returncode != 0
    assert "File exists" in result.stderr
    assert marker.read_text() == "untouched"
    assert list(output.iterdir()) == [marker]
    assert not list(tmp_path.glob(".ghostty-stage-*"))


def test_cli_refuses_output_outside_build_dir(tmp_path):
    build_dir = tmp_path / "build"
    build_dir.mkdir()
    output = tmp_path / "outside"
    result = cli(build_dir, output)
    assert result.returncode != 0
    assert "output must be beneath BUILD_DIR" in result.stderr
    assert not output.exists()


@pytest.mark.parametrize("source", ["vendor", "ghostty-bridge/changed-zig-sources"])
def test_stage_refuses_source_destination(tmp_path, monkeypatch, source):
    root = tmp_path / "ghostty-bridge"
    protected = tmp_path / source
    protected.mkdir(parents=True)
    monkeypatch.setattr(stage_ghostty, "ROOT", root)
    output = protected / "ghostty"
    with pytest.raises(ValueError, match=f"output must not be inside {protected.name}"):
        stage_ghostty.stage(objects=OBJECTS, build_dir=protected, output=output)
    assert not output.exists()


if __name__ == "__main__":
    raise SystemExit(pytest.main([__file__, "-q"]))
