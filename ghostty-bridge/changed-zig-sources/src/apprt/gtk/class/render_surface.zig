const std = @import("std");

const glib = @import("glib");
const gobject = @import("gobject");
const gdk = @import("gdk");
const gtk = @import("gtk");

const global = @import("../../../global.zig");
const Application = @import("application.zig").Application;
const Common = @import("../class.zig").Common;
const scale_util = @import("../scale.zig");
const CoreSurface = @import("../../../Surface.zig");
const rendererpkg = @import("../../../renderer.zig");
const ExportedFrame = rendererpkg.Renderer.ExportedFrame;

const log = std.log.scoped(.gtk_render_surface);

fn telemetryEnabled() bool {
    const val = std.c.getenv("ARXANT_TERMINAL_TELEMETRY") orelse return false;
    return std.mem.eql(u8, std.mem.span(val), "1");
}

/// OpenGL entry points for the opaque-FD interop path. The GTK build links
/// libepoxy, which provides the GL dispatch that the GDK GL context resolves,
/// so these are declared directly instead of through a binding layer.
const gl = struct {
    const GLenum = c_uint;
    const GLuint = c_uint;
    const GLint = c_int;
    const GLsizei = c_int;
    const GLbitfield = c_uint;
    const GLsync = ?*anyopaque;

    const NO_ERROR: GLenum = 0;
    const TEXTURE_2D: GLenum = 0x0DE1;
    const TEXTURE_MIN_FILTER: GLenum = 0x2801;
    const TEXTURE_MAG_FILTER: GLenum = 0x2800;
    const TEXTURE_WRAP_S: GLenum = 0x2802;
    const TEXTURE_WRAP_T: GLenum = 0x2803;
    const NEAREST: GLint = 0x2600;
    const CLAMP_TO_EDGE: GLint = 0x812F;
    const SYNC_GPU_COMMANDS_COMPLETE: GLenum = 0x9117;
    const HANDLE_TYPE_OPAQUE_FD_EXT: GLenum = 0x9586;
    const DEDICATED_MEMORY_OBJECT_EXT: GLenum = 0x9581;
    const LAYOUT_GENERAL_EXT: GLenum = 0x958D;
    const NUM_DEVICE_UUIDS_EXT: GLenum = 0x9596;
    const DEVICE_UUID_EXT: GLenum = 0x9597;

    extern const epoxy_glGetError: *const fn () callconv(.c) GLenum;
    extern const epoxy_glFlush: *const fn () callconv(.c) void;
    extern const epoxy_glGetIntegerv: *const fn (pname: GLenum, data: *GLint) callconv(.c) void;
    extern const epoxy_glCreateMemoryObjectsEXT: *const fn (count: GLsizei, objects: *GLuint) callconv(.c) void;
    extern const epoxy_glDeleteMemoryObjectsEXT: *const fn (count: GLsizei, objects: *const GLuint) callconv(.c) void;
    extern const epoxy_glMemoryObjectParameterivEXT: *const fn (
        object: GLuint,
        pname: GLenum,
        value: *const GLint,
    ) callconv(.c) void;
    extern const epoxy_glImportMemoryFdEXT: *const fn (
        object: GLuint,
        size: u64,
        handle_type: GLenum,
        fd: c_int,
    ) callconv(.c) void;
    extern const epoxy_glGenTextures: *const fn (count: GLsizei, textures: *GLuint) callconv(.c) void;
    extern const epoxy_glDeleteTextures: *const fn (count: GLsizei, textures: *const GLuint) callconv(.c) void;
    extern const epoxy_glBindTexture: *const fn (target: GLenum, texture: GLuint) callconv(.c) void;
    extern const epoxy_glTexParameteri: *const fn (target: GLenum, pname: GLenum, value: GLint) callconv(.c) void;
    extern const epoxy_glTexStorageMem2DEXT: *const fn (
        target: GLenum,
        levels: GLsizei,
        internal_format: GLenum,
        width: GLsizei,
        height: GLsizei,
        memory: GLuint,
        offset: u64,
    ) callconv(.c) void;
    extern const epoxy_glGenSemaphoresEXT: *const fn (count: GLsizei, semaphores: *GLuint) callconv(.c) void;
    extern const epoxy_glDeleteSemaphoresEXT: *const fn (count: GLsizei, semaphores: *const GLuint) callconv(.c) void;
    extern const epoxy_glImportSemaphoreFdEXT: *const fn (
        semaphore: GLuint,
        handle_type: GLenum,
        fd: c_int,
    ) callconv(.c) void;
    extern const epoxy_glWaitSemaphoreEXT: *const fn (
        semaphore: GLuint,
        num_buffer_barriers: GLuint,
        buffers: ?[*]const GLuint,
        num_texture_barriers: GLuint,
        textures: [*]const GLuint,
        src_layouts: [*]const GLenum,
    ) callconv(.c) void;
    extern const epoxy_glSignalSemaphoreEXT: *const fn (
        semaphore: GLuint,
        num_buffer_barriers: GLuint,
        buffers: ?[*]const GLuint,
        num_texture_barriers: GLuint,
        textures: [*]const GLuint,
        dst_layouts: [*]const GLenum,
    ) callconv(.c) void;
    extern const epoxy_glFenceSync: *const fn (condition: GLenum, flags: GLbitfield) callconv(.c) GLsync;
    extern const epoxy_glDeleteSync: *const fn (sync: GLsync) callconv(.c) void;
    extern const epoxy_glGetUnsignedBytei_vEXT: *const fn (
        target: GLenum,
        index: GLuint,
        data: [*]u8,
    ) callconv(.c) void;
    extern fn epoxy_has_gl_extension(name: [*:0]const u8) callconv(.c) bool;

    inline fn glGetError() GLenum {
        return epoxy_glGetError();
    }
    inline fn glFlush() void {
        epoxy_glFlush();
    }
    inline fn glGetIntegerv(pname: GLenum, data: *GLint) void {
        epoxy_glGetIntegerv(pname, data);
    }
    inline fn glCreateMemoryObjectsEXT(count: GLsizei, objects: *GLuint) void {
        epoxy_glCreateMemoryObjectsEXT(count, objects);
    }
    inline fn glDeleteMemoryObjectsEXT(count: GLsizei, objects: *const GLuint) void {
        epoxy_glDeleteMemoryObjectsEXT(count, objects);
    }
    inline fn glMemoryObjectParameterivEXT(object: GLuint, pname: GLenum, value: *const GLint) void {
        epoxy_glMemoryObjectParameterivEXT(object, pname, value);
    }
    inline fn glImportMemoryFdEXT(object: GLuint, size: u64, handle_type: GLenum, fd: c_int) void {
        epoxy_glImportMemoryFdEXT(object, size, handle_type, fd);
    }
    inline fn glGenTextures(count: GLsizei, textures: *GLuint) void {
        epoxy_glGenTextures(count, textures);
    }
    inline fn glDeleteTextures(count: GLsizei, textures: *const GLuint) void {
        epoxy_glDeleteTextures(count, textures);
    }
    inline fn glBindTexture(target: GLenum, texture: GLuint) void {
        epoxy_glBindTexture(target, texture);
    }
    inline fn glTexParameteri(target: GLenum, pname: GLenum, value: GLint) void {
        epoxy_glTexParameteri(target, pname, value);
    }
    inline fn glTexStorageMem2DEXT(
        target: GLenum,
        levels: GLsizei,
        internal_format: GLenum,
        width: GLsizei,
        height: GLsizei,
        memory: GLuint,
        offset: u64,
    ) void {
        epoxy_glTexStorageMem2DEXT(target, levels, internal_format, width, height, memory, offset);
    }
    inline fn glGenSemaphoresEXT(count: GLsizei, semaphores: *GLuint) void {
        epoxy_glGenSemaphoresEXT(count, semaphores);
    }
    inline fn glDeleteSemaphoresEXT(count: GLsizei, semaphores: *const GLuint) void {
        epoxy_glDeleteSemaphoresEXT(count, semaphores);
    }
    inline fn glImportSemaphoreFdEXT(semaphore: GLuint, handle_type: GLenum, fd: c_int) void {
        epoxy_glImportSemaphoreFdEXT(semaphore, handle_type, fd);
    }
    inline fn glWaitSemaphoreEXT(
        semaphore: GLuint,
        num_buffer_barriers: GLuint,
        buffers: ?[*]const GLuint,
        num_texture_barriers: GLuint,
        textures: [*]const GLuint,
        src_layouts: [*]const GLenum,
    ) void {
        epoxy_glWaitSemaphoreEXT(
            semaphore,
            num_buffer_barriers,
            buffers,
            num_texture_barriers,
            textures,
            src_layouts,
        );
    }
    inline fn glSignalSemaphoreEXT(
        semaphore: GLuint,
        num_buffer_barriers: GLuint,
        buffers: ?[*]const GLuint,
        num_texture_barriers: GLuint,
        textures: [*]const GLuint,
        dst_layouts: [*]const GLenum,
    ) void {
        epoxy_glSignalSemaphoreEXT(
            semaphore,
            num_buffer_barriers,
            buffers,
            num_texture_barriers,
            textures,
            dst_layouts,
        );
    }
    inline fn glFenceSync(condition: GLenum, flags: GLbitfield) GLsync {
        return epoxy_glFenceSync(condition, flags);
    }
    inline fn glDeleteSync(sync: GLsync) void {
        epoxy_glDeleteSync(sync);
    }
    inline fn glGetUnsignedBytei_vEXT(target: GLenum, index: GLuint, data: [*]u8) void {
        epoxy_glGetUnsignedBytei_vEXT(target, index, data);
    }
};

/// GDK/GLib C entry points for the opaque-FD path. Declared directly rather
/// than through the generated bindings so the interop path only needs the
/// `GdkGLContext` type; the GTK minimum version guarantees
/// GdkGLTextureBuilder and GdkGLContext exist, while the GL extensions this
/// path imports are probed at runtime.
const gdk_c = struct {
    const DestroyNotify = ?*const fn (?*anyopaque) callconv(.c) void;

    extern fn gdk_surface_create_gl_context(
        surface: *gdk.Surface,
        err: ?*?*anyopaque,
    ) callconv(.c) ?*gdk.GLContext;
    extern fn gdk_gl_context_realize(
        context: *gdk.GLContext,
        err: ?*?*anyopaque,
    ) callconv(.c) c_int;
    extern fn gdk_gl_context_make_current(context: *gdk.GLContext) callconv(.c) void;
    extern fn gdk_gl_context_clear_current() callconv(.c) void;
    extern fn gdk_gl_context_get_current() callconv(.c) ?*gdk.GLContext;
    extern fn gdk_gl_context_get_version(
        context: *gdk.GLContext,
        major: *c_int,
        minor: *c_int,
    ) callconv(.c) void;

    extern fn gdk_gl_texture_builder_new() callconv(.c) ?*anyopaque;
    extern fn gdk_gl_texture_builder_set_context(
        builder: *anyopaque,
        context: *gdk.GLContext,
    ) callconv(.c) void;
    extern fn gdk_gl_texture_builder_set_id(builder: *anyopaque, id: c_uint) callconv(.c) void;
    extern fn gdk_gl_texture_builder_set_width(builder: *anyopaque, width: c_int) callconv(.c) void;
    extern fn gdk_gl_texture_builder_set_height(
        builder: *anyopaque,
        height: c_int,
    ) callconv(.c) void;
    extern fn gdk_gl_texture_builder_set_format(builder: *anyopaque, format: c_int) callconv(.c) void;
    extern fn gdk_gl_texture_builder_set_sync(
        builder: *anyopaque,
        sync: ?*anyopaque,
    ) callconv(.c) void;
    extern fn gdk_gl_texture_builder_build(
        builder: *anyopaque,
        destroy: DestroyNotify,
        data: ?*anyopaque,
    ) callconv(.c) ?*gdk.Texture;
    extern fn g_object_unref(object: ?*anyopaque) callconv(.c) void;
};

/// A widget that displays the rendered output of the Ghostty renderer.
///
/// In the past, Ghostty relied on GTK's builtin `GLArea` to display the
/// rendered output within the GTK-based UI, but this had numerous
/// debilitating limitations.
///
/// Its most significant limitation is that GTK's render lifecycle lives
/// **exclusively on the main UI thread**, from initialization to drawing the
/// rendered framebuffers. This is not only inefficient but also error-prone,
/// as we offload our render work to a dedicated render thread which has
/// to be careful not to access the renderer at the same time as the main
/// thread. Initialization is also far more complex as we had to wait for
/// GTK's OpenGL context to initialize, then we can proceed with initializing
/// the renderer and then the core surface. (The GTK surface widget could not
/// assume it always has a valid core surface, which is obviously absurd!)
/// It was a messy, chicken-and-egg relationship that held us back a lot.
///
/// With our custom `RenderSurface`, the renderer instead renders frames,
/// exports them into DMABUFs, then pushes them into a queue that this widget
/// can consume at its own pace on the main thread, whenever GTK calls for it
/// to be snapshotted. This also allowed us to do triple-buffering and should
/// greatly reduce tearing. Initialization is done on the render thread and
/// always completes before the core surface is created. Furthermore, this
/// surface is actually OpenGL-agnostic, since it operates exclusively on
/// DMABUFs which can also be produced by other graphics APIs like Vulkan.
pub const RenderSurface = extern struct {
    const Self = @This();
    parent_instance: Parent,
    pub const Parent = gtk.Widget;
    pub const getGObjectType = gobject.ext.defineClass(Self, .{
        .name = "GhosttyRenderSurface",
        .classInit = &Class.init,
        .parent_class = &Class.parent,
        .private = .{ .Type = Private, .offset = &Private.offset },
    });

    const C = Common(Self, Private);

    pub const Private = struct {
        /// The core surface, used to pull presents from the renderer.
        /// Set by the apprt Surface when it realizes the render surface.
        core_surface: ?*CoreSurface = null,

        /// The GDK Texture currently being displayed.
        texture: ?*gdk.Texture = null,

        /// `notify::scale` handler id on `scale_surface`.
        scale_notify_id: c_ulong = 0,

        /// GdkSurface we connected; ref'd so a replacement cannot dangle the handler.
        scale_surface: ?*gdk.Surface = null,

        /// One-shot so we log the first real allocation, not every size-allocate.
        scale_logged_size: bool = false,

        /// Cached GL context used to import opaque-FD frames. Owned here so the
        /// texture destroy callback can make it current again.
        gl_context: ?*gdk.GLContext = null,

        /// Generation counter for the context, bumped whenever it is replaced.
        gl_generation: u64 = 0,

        /// Whether +Y is down for the currently displayed texture. Set from
        /// the latest exported frame since the renderer backend is chosen at
        /// runtime.
        frame_y_is_down: bool = true,

        pub var offset: c_int = 0;
    };

    const private = C.private;
    pub const as = C.as;

    pub const signals = struct {
        pub const resize = struct {
            pub const name = "resize";
            const impl = gobject.ext.defineSignal(
                name,
                Self,
                &.{ c_int, c_int },
                void,
            );
        };
    };

    //---------------------------------------------------------------
    // Virtual methods

    fn realize(self: *Self) callconv(.c) void {
        // Call the parent realize.
        gtk.Widget.virtual_methods.realize.call(
            Class.parent,
            self.as(gtk.Widget),
        );

        // Request a draw in case frames were produced before we
        // realized. The snapshot will pull from the renderer's queue.
        self.connectScaleNotify();
        self.as(gtk.Widget).queueDraw();
    }

    fn unrealize(self: *Self) callconv(.c) void {
        const priv = self.private();

        self.disconnectScaleNotify();
        self.releaseGlContext();

        if (priv.texture) |tex| {
            tex.as(gobject.Object).unref();
            priv.texture = null;
        }

        gtk.Widget.virtual_methods.unrealize.call(
            Class.parent,
            self.as(gtk.Widget),
        );
    }

    fn dispose(self: *Self) callconv(.c) void {
        const priv = self.private();

        self.disconnectScaleNotify();
        self.releaseGlContext();

        if (priv.texture) |tex| {
            tex.as(gobject.Object).unref();
            priv.texture = null;
        }
        priv.core_surface = null;

        gobject.Object.virtual_methods.dispose.call(
            Class.parent,
            self.as(Parent),
        );
    }

    fn sizeAllocate(
        self: *Self,
        width: c_int,
        height: c_int,
        baseline: c_int,
    ) callconv(.c) void {
        self.connectScaleNotify();
        self.emitDeviceResize(width, height);

        gtk.Widget.virtual_methods.size_allocate.call(
            Class.parent,
            self.as(gtk.Widget),
            width,
            height,
            baseline,
        );

        const priv = self.private();
        if (!priv.scale_logged_size and width > 0 and height > 0) {
            self.logScale("allocated", width, height);
            priv.scale_logged_size = true;
        }
    }

    fn snapshot(self: *Self, snap: *gtk.Snapshot) callconv(.c) void {
        const priv = self.private();

        // Take the latest present from the renderer's queue, if any, and
        // build a texture from it. `take` closes any present that was
        // still unconsumed in the queue, but not the texture we're
        // currently displaying.
        if (priv.core_surface) |core| {
            if (core.renderer.takeFrame()) |frame| {
                const copied_bytes: usize = switch (frame.frame) {
                    .memory => |m| m.pixels.len,
                    .dmabuf, .opaque_fd_gl => 0,
                };
                self.rebuildTexture(frame) catch |err| switch (err) {
                    // GTK can't import our DMABUFs, e.g. due to an
                    // incompatible format modifier on multi-GPU setups.
                    // Report unhealthy presentation health so the
                    // renderer presents via CPU readback instead.
                    error.DmabufBuildFailed, error.OpaqueGlUnavailable => {
                        log.warn(
                            "failed to import {s} frame, asking renderer for CPU presentation",
                            .{if (err == error.DmabufBuildFailed) "dmabuf" else "opaque-FD"},
                        );
                        core.reportPresentationHealth(.unhealthy);
                    },

                    else => log.warn("error building texture from frame err={}", .{err}),
                };
                if (telemetryEnabled()) {
                    const now_ns: i64 = @intCast(std.Io.Timestamp.now(global.io(), .awake).nanoseconds);
                    const produced_ns = core.renderer.takeFrameProducedNs();
                    const input_ns = core.renderer.consumeInputTimestamp();
                    const age_ms: f64 = if (produced_ns > 0 and now_ns >= produced_ns)
                        @as(f64, @floatFromInt(now_ns - produced_ns)) / 1_000_000.0
                    else
                        0.0;
                    const itf_ms: f64 = if (input_ns > 0 and now_ns >= input_ns)
                        @as(f64, @floatFromInt(now_ns - input_ns)) / 1_000_000.0
                    else
                        age_ms;
                    log.info("telemetry input_to_frame_ms={d:.3} frame_age_ms={d:.3} copied_bytes={d}", .{
                        itf_ms,
                        age_ms,
                        copied_bytes,
                    });
                }
            }
        }

        // If we have a texture, draw it.
        const texture = priv.texture orelse return;

        const widget = self.as(gtk.Widget);
        if (widget.getWidth() == 0 or widget.getHeight() == 0) return;

        // Map one texture texel to one device pixel. Widget CSS size would
        // stretch a fractionally scaled buffer. Snap the surface-relative
        // origin so parent chrome cannot place the texture between pixels.
        const layout = scale_util.widgetLayout(widget);
        const origin = layout.snapOrigin();
        const scale: f32 = @floatCast(layout.scale);
        const css_w: f32 = @as(f32, @floatFromInt(texture.getWidth())) / scale;
        const css_h: f32 = @as(f32, @floatFromInt(texture.getHeight())) / scale;

        // GTK, Metal, Vulkan, etc. all have their origin points in the
        // top left, but not OpenGL!
        const flip = !priv.frame_y_is_down;
        if (flip) snap.save();
        defer if (flip) snap.restore();
        if (flip) {
            snap.translate(&.{ .f_x = 0, .f_y = css_h });
            snap.scale(1, -1);
        }

        snap.appendTexture(texture, &.{
            .f_origin = .{ .f_x = @floatCast(origin.x), .f_y = @floatCast(origin.y) },
            .f_size = .{ .f_width = css_w, .f_height = css_h },
        });
    }

    //---------------------------------------------------------------
    // Presenting

    /// Return the size of this surface in device pixels. Used by the
    /// apprt surface to report the size to the renderer.
    pub fn deviceSize(self: *Self) struct { width: u32, height: u32 } {
        const size = scale_util.widgetLayout(self.as(gtk.Widget)).size;
        return .{ .width = size.width, .height = size.height };
    }

    //---------------------------------------------------------------
    // GL interop

    /// `GdkMemoryFormat` values from gdk/gdktexture.h. Named numerically
    /// because the import path calls the raw GL entry points; both values are
    /// part of GTK4's stable enum ABI.
    const gdk_memory_b8g8r8a8_premultiplied: c_int = 0;
    const gdk_memory_r8g8b8a8_premultiplied: c_int = 2;

    /// `at_pixel_format` value for a BGRA8 export (arxant_renderer.h).
    const at_pixel_format_bgra8: u32 = 1;

    /// `at_sync_handle_kind` value for an exported binary semaphore FD.
    const at_sync_handle_opaque_binary_semaphore_fd: u32 = 1;

    /// Create (or return) the GL context used to import opaque-FD frames.
    /// Returns null when GDK cannot realize a context on this surface, which
    /// keeps the renderer on CPU-visible frames.
    fn ensureGlContext(self: *Self) ?*gdk.GLContext {
        const priv = self.private();
        if (priv.gl_context) |context| return context;

        const native = self.as(gtk.Widget).getNative() orelse return null;
        const surface = native.getSurface() orelse return null;

        var err_: ?*anyopaque = null;
        const context = gdk_c.gdk_surface_create_gl_context(surface, &err_) orelse {
            log.debug("GDK could not create a GL context for the render surface", .{});
            return null;
        };
        if (gdk_c.gdk_gl_context_realize(context, &err_) == 0) {
            log.debug("GDK could not realize the render surface GL context", .{});
            context.as(gobject.Object).unref();
            return null;
        }

        priv.gl_context = context;
        priv.gl_generation +%= 1;
        return context;
    }

    fn releaseGlContext(self: *Self) void {
        const priv = self.private();
        const context = priv.gl_context orelse return;
        if (gdk_c.gdk_gl_context_get_current()) |current| {
            if (current == context) gdk_c.gdk_gl_context_clear_current();
        }
        context.as(gobject.Object).unref();
        priv.gl_context = null;
        priv.gl_generation +%= 1;
    }

    fn saveGlContext() ?*gdk.GLContext {
        const previous = gdk_c.gdk_gl_context_get_current();
        if (previous) |context| _ = context.as(gobject.Object).ref();
        return previous;
    }

    fn restoreGlContext(previous: ?*gdk.GLContext) void {
        if (previous) |context| {
            gdk_c.gdk_gl_context_make_current(context);
            context.as(gobject.Object).unref();
        } else {
            gdk_c.gdk_gl_context_clear_current();
        }
    }

    /// Fill an `at_gl_context_probe`-shaped struct with the live GL context.
    /// Returns false (leaving the probe zeroed) when no context is available,
    /// which makes the renderer refuse the opaque-FD transport instead of
    /// assuming interop that was never verified.
    pub fn fillGlProbe(self: *Self, probe: anytype) bool {
        probe.* = std.mem.zeroes(@TypeOf(probe.*));

        const context = self.ensureGlContext() orelse return false;
        const priv = self.private();

        const previous = saveGlContext();
        gdk_c.gdk_gl_context_make_current(context);
        defer restoreGlContext(previous);

        var major: c_int = 0;
        var minor: c_int = 0;
        gdk_c.gdk_gl_context_get_version(context, &major, &minor);

        probe.abi_version = 1;
        probe.struct_size = @intCast(@sizeOf(@TypeOf(probe.*)));
        probe.gl_api_major = if (major > 0) @intCast(major) else 0;
        probe.gl_api_minor = if (minor > 0) @intCast(minor) else 0;
        probe.has_gl_ext_memory_object_fd = @intFromBool(
            gl.epoxy_has_gl_extension("GL_EXT_memory_object_fd"),
        );
        probe.has_gl_ext_semaphore_fd = @intFromBool(
            gl.epoxy_has_gl_extension("GL_EXT_semaphore_fd"),
        );
        probe.context_generation = priv.gl_generation;
        probe.share_group_generation = priv.gl_generation;

        if (probe.has_gl_ext_memory_object_fd != 0 or
            gl.epoxy_has_gl_extension("GL_EXT_memory_object"))
        {
            while (gl.glGetError() != gl.NO_ERROR) {}
            var num_uuids: gl.GLint = 0;
            gl.glGetIntegerv(gl.NUM_DEVICE_UUIDS_EXT, &num_uuids);
            if (gl.glGetError() == gl.NO_ERROR and num_uuids > 0) {
                var count: u32 = @intCast(num_uuids);
                if (count > probe.device_uuids.len) count = probe.device_uuids.len;
                for (0..count) |index| {
                    gl.glGetUnsignedBytei_vEXT(
                        gl.DEVICE_UUID_EXT,
                        @intCast(index),
                        &probe.device_uuids[index],
                    );
                }
                if (gl.glGetError() == gl.NO_ERROR) probe.num_device_uuids = count;
            }
        }

        return true;
    }

    fn emitDeviceResize(self: *Self, css_w: c_int, css_h: c_int) void {
        const size = scale_util.widgetLayoutForSize(self.as(gtk.Widget), css_w, css_h).size;
        if (size.width == 0 or size.height == 0) return;
        signals.resize.impl.emit(
            self,
            null,
            .{ @intCast(size.width), @intCast(size.height) },
            null,
        );
    }

    fn connectScaleNotify(self: *Self) void {
        const native = self.as(gtk.Widget).getNative() orelse return;
        const surface = native.getSurface() orelse return;

        const priv = self.private();
        if (priv.scale_notify_id != 0) {
            if (priv.scale_surface == surface) return;
            self.disconnectScaleNotify();
        }

        _ = surface.as(gobject.Object).ref();
        priv.scale_surface = surface;
        priv.scale_logged_size = false;
        priv.scale_notify_id = gobject.Object.signals.notify.connect(
            surface,
            *Self,
            onScaleNotify,
            self,
            .{ .detail = "scale" },
        );
        const widget = self.as(gtk.Widget);
        self.logScale("connected", widget.getWidth(), widget.getHeight());
    }

    fn disconnectScaleNotify(self: *Self) void {
        const priv = self.private();
        if (priv.scale_notify_id == 0) return;
        if (priv.scale_surface) |surface| {
            gobject.signalHandlerDisconnect(
                surface.as(gobject.Object),
                priv.scale_notify_id,
            );
            surface.as(gobject.Object).unref();
        }
        priv.scale_notify_id = 0;
        priv.scale_surface = null;
    }

    fn onScaleNotify(
        _: *gdk.Surface,
        _: *gobject.ParamSpec,
        self: *Self,
    ) callconv(.c) void {
        const widget = self.as(gtk.Widget);
        self.logScale("changed", widget.getWidth(), widget.getHeight());
        self.emitDeviceResize(widget.getWidth(), widget.getHeight());
        widget.queueDraw();
    }

    fn logScale(self: *Self, event: []const u8, css_width: c_int, css_height: c_int) void {
        const widget = self.as(gtk.Widget);
        const native = widget.getNative() orelse return;
        const surface = native.getSurface() orelse return;
        const layout = scale_util.widgetLayoutForSize(widget, css_width, css_height);

        log.debug(
            "surface scale {s}: css={}x{} device={}x{} surface={d} effective={d} surface_factor={} widget_factor={}",
            .{
                event,
                css_width,
                css_height,
                layout.size.width,
                layout.size.height,
                surface.getScale(),
                layout.scale,
                surface.getScaleFactor(),
                widget.getScaleFactor(),
            },
        );
    }

    /// Set the core surface to pull presents from. Nothing will
    /// render when this is unset.
    pub fn setCoreSurface(self: *Self, core: ?*CoreSurface) void {
        self.private().core_surface = core;
    }

    /// Build a `GdkTexture` from the present and set it as our current
    /// texture, unrefing any previous texture.
    fn rebuildTexture(self: *Self, frame: ExportedFrame) !void {
        var frame_mut = frame;
        switch (frame_mut.frame) {
            .dmabuf => |*dmabuf| try self.rebuildDmabufTexture(dmabuf.*),
            .memory => |*memory| try self.rebuildMemoryTexture(memory.*),
            .opaque_fd_gl => |*opaque_frame| try self.rebuildOpaqueFdGlTexture(opaque_frame.*),
        }
        self.private().frame_y_is_down = frame_mut.y_is_down;
    }

    /// Import an opaque-FD GL frame and set it as our current texture.
    ///
    /// Failure is expected and non-fatal: without a realizable GdkGLContext or
    /// GL_EXT_memory_object_fd this returns `error.OpaqueGlUnavailable`, the
    /// caller reports unhealthy presentation, and the renderer switches to CPU
    /// frames. Mirrors the validated consumer lifecycle in
    /// desktop/renderer/tests/gtk_x11_handoff.c: import, wait on the producer
    /// semaphore, fence, hand the fence to GDK, notify completion once, then
    /// release the lease.
    fn rebuildOpaqueFdGlTexture(self: *Self, frame: anytype) !void {
        const priv = self.private();
        const context = self.ensureGlContext() orelse return error.OpaqueGlUnavailable;

        const Frame = @TypeOf(frame);
        const Holder = struct {
            alloc: std.mem.Allocator,
            frame: Frame,
            context: *gdk.GLContext,
            memory_object: gl.GLuint = 0,
            texture_id: gl.GLuint = 0,
            wait_semaphore: gl.GLuint = 0,
            signal_semaphore: gl.GLuint = 0,
            sync: gl.GLsync = null,

            fn releaseGl(h: *@This()) void {
                const previous = Self.saveGlContext();
                gdk_c.gdk_gl_context_make_current(h.context);
                defer Self.restoreGlContext(previous);
                if (h.sync) |sync| gl.glDeleteSync(sync);
                h.sync = null;
                if (h.signal_semaphore != 0) {
                    // Signal the producer's binary semaphore once GL is done
                    // with the imported texture, before the texture id dies.
                    if (h.texture_id != 0) {
                        const dst_layout: gl.GLenum = gl.LAYOUT_GENERAL_EXT;
                        gl.glSignalSemaphoreEXT(
                            h.signal_semaphore,
                            0,
                            null,
                            1,
                            @ptrCast(&h.texture_id),
                            @ptrCast(&dst_layout),
                        );
                        gl.glFlush();
                    }
                    gl.glDeleteSemaphoresEXT(1, &h.signal_semaphore);
                    h.signal_semaphore = 0;
                }
                if (h.texture_id != 0) gl.glDeleteTextures(1, &h.texture_id);
                h.texture_id = 0;
                if (h.wait_semaphore != 0) gl.glDeleteSemaphoresEXT(1, &h.wait_semaphore);
                h.wait_semaphore = 0;
                if (h.memory_object != 0) gl.glDeleteMemoryObjectsEXT(1, &h.memory_object);
                h.memory_object = 0;
            }

            /// GDK destroy notify: runs when the texture is finalized, possibly
            /// after the renderer was torn down, so it must not touch it.
            fn destroy(data: ?*anyopaque) callconv(.c) void {
                const holder: *@This() = @ptrCast(@alignCast(data orelse return));
                holder.releaseGl();
                _ = holder.frame.notifyConsumerDone(false);
                holder.frame.deinit();
                holder.context.as(gobject.Object).unref();
                holder.alloc.destroy(holder);
            }
        };

        const alloc = Application.default().allocator();
        const holder = try alloc.create(Holder);
        errdefer alloc.destroy(holder);

        holder.* = .{ .alloc = alloc, .frame = frame, .context = context };
        errdefer holder.frame.deinit();
        _ = context.as(gobject.Object).ref();
        errdefer context.as(gobject.Object).unref();

        const previous = saveGlContext();
        gdk_c.gdk_gl_context_make_current(context);
        defer restoreGlContext(previous);
        while (gl.glGetError() != gl.NO_ERROR) {}

        gl.glCreateMemoryObjectsEXT(1, &holder.memory_object);
        if (frame.desc.dedicated_allocation != 0) {
            const dedicated: gl.GLint = 1;
            gl.glMemoryObjectParameterivEXT(
                holder.memory_object,
                gl.DEDICATED_MEMORY_OBJECT_EXT,
                &dedicated,
            );
        }
        // GL takes ownership of the descriptor even when the import later
        // fails, so the lease must not close it a second time.
        gl.glImportMemoryFdEXT(
            holder.memory_object,
            frame.desc.allocation_size,
            gl.HANDLE_TYPE_OPAQUE_FD_EXT,
            frame.desc.memory_fd,
        );
        holder.frame.desc.memory_fd = -1;

        gl.glGenTextures(1, &holder.texture_id);
        gl.glBindTexture(gl.TEXTURE_2D, holder.texture_id);
        gl.glTexParameteri(gl.TEXTURE_2D, gl.TEXTURE_MIN_FILTER, gl.NEAREST);
        gl.glTexParameteri(gl.TEXTURE_2D, gl.TEXTURE_MAG_FILTER, gl.NEAREST);
        gl.glTexParameteri(gl.TEXTURE_2D, gl.TEXTURE_WRAP_S, gl.CLAMP_TO_EDGE);
        gl.glTexParameteri(gl.TEXTURE_2D, gl.TEXTURE_WRAP_T, gl.CLAMP_TO_EDGE);
        gl.glTexStorageMem2DEXT(
            gl.TEXTURE_2D,
            @intCast(frame.desc.mip_levels),
            frame.desc.gl_internal_format,
            @intCast(frame.width),
            @intCast(frame.height),
            holder.memory_object,
            frame.desc.binding_offset,
        );
        gl.glBindTexture(gl.TEXTURE_2D, 0);

        if (frame.desc.producer_sync_kind == at_sync_handle_opaque_binary_semaphore_fd and
            frame.desc.producer_sync_fd >= 0)
        {
            gl.glGenSemaphoresEXT(1, &holder.wait_semaphore);
            gl.glImportSemaphoreFdEXT(
                holder.wait_semaphore,
                gl.HANDLE_TYPE_OPAQUE_FD_EXT,
                frame.desc.producer_sync_fd,
            );
            holder.frame.desc.producer_sync_fd = -1;

            const src_layout: gl.GLenum = gl.LAYOUT_GENERAL_EXT;
            gl.glWaitSemaphoreEXT(
                holder.wait_semaphore,
                0,
                null,
                1,
                @ptrCast(&holder.texture_id),
                @ptrCast(&src_layout),
            );
        }

        // The producer may export a binary semaphore the consumer must signal
        // once GL is finished with the texture; import it and let releaseGl
        // signal it before deleting the texture.
        if (frame.desc.consumer_sync_kind == at_sync_handle_opaque_binary_semaphore_fd and
            frame.desc.consumer_sync_fd >= 0)
        {
            gl.glGenSemaphoresEXT(1, &holder.signal_semaphore);
            gl.glImportSemaphoreFdEXT(
                holder.signal_semaphore,
                gl.HANDLE_TYPE_OPAQUE_FD_EXT,
                frame.desc.consumer_sync_fd,
            );
            holder.frame.desc.consumer_sync_fd = -1;
        }

        holder.sync = gl.glFenceSync(gl.SYNC_GPU_COMMANDS_COMPLETE, 0);
        gl.glFlush();
        if (gl.glGetError() != gl.NO_ERROR or holder.sync == null) {
            log.warn("GL opaque-FD import or glFenceSync failed", .{});
            holder.releaseGl();
            _ = holder.frame.notifyConsumerDone(true);
            return error.OpaqueGlUnavailable;
        }

        const format: c_int = if (frame.pixel_format == at_pixel_format_bgra8)
            gdk_memory_b8g8r8a8_premultiplied
        else
            gdk_memory_r8g8b8a8_premultiplied;

        const builder = gdk_c.gdk_gl_texture_builder_new() orelse {
            holder.releaseGl();
            _ = holder.frame.notifyConsumerDone(true);
            return error.OpaqueGlUnavailable;
        };
        defer gdk_c.g_object_unref(builder);

        gdk_c.gdk_gl_texture_builder_set_context(builder, context);
        gdk_c.gdk_gl_texture_builder_set_id(builder, holder.texture_id);
        gdk_c.gdk_gl_texture_builder_set_width(builder, @intCast(frame.width));
        gdk_c.gdk_gl_texture_builder_set_height(builder, @intCast(frame.height));
        gdk_c.gdk_gl_texture_builder_set_format(builder, format);
        gdk_c.gdk_gl_texture_builder_set_sync(builder, holder.sync);

        const texture = gdk_c.gdk_gl_texture_builder_build(
            builder,
            Holder.destroy,
            holder,
        ) orelse {
            holder.releaseGl();
            _ = holder.frame.notifyConsumerDone(true);
            return error.OpaqueGlUnavailable;
        };

        log.debug("imported opaque-FD GL frame sequence={} {}x{}", .{
            frame.sequence,
            frame.width,
            frame.height,
        });

        // Swap out the old texture.
        if (priv.texture) |old| old.as(gobject.Object).unref();
        priv.texture = texture;
    }

    /// Build a `GdkDmabufTexture` from the present and set it as our
    /// current texture, unrefing any previous texture.
    fn rebuildDmabufTexture(self: *Self, frame: anytype) !void {
        var frame_mut = frame;
        errdefer frame_mut.deinit();
        const priv = self.private();
        const widget = self.as(gtk.Widget);
        const display = widget.getDisplay();

        const builder = gdk.DmabufTextureBuilder.new();
        defer builder.unref();

        builder.setDisplay(display);
        builder.setWidth(frame.width);
        builder.setHeight(frame.height);
        builder.setFourcc(frame.fourcc);
        builder.setModifier(frame.modifier);
        builder.setPremultiplied(@intFromBool(frame.premultiplied));
        builder.setNPlanes(@intCast(frame.planes.count));

        for (0..frame.planes.count) |i| {
            builder.setFd(@intCast(i), frame.planes.fds[i]);
            builder.setOffset(@intCast(i), @intCast(frame.planes.offsets[i]));
            builder.setStride(@intCast(i), @intCast(frame.planes.strides[i]));
        }

        // The texture owns both the duplicated FDs and (for ARXANT) the
        // producer lease until GDK finishes using the imported image.
        const alloc = Application.default().allocator();
        const Holder = struct {
            alloc: std.mem.Allocator,
            frame: @TypeOf(frame),

            fn destroy(data: ?*anyopaque) callconv(.c) void {
                const holder: *@This() = @ptrCast(@alignCast(data orelse return));
                holder.frame.deinit();
                holder.alloc.destroy(holder);
            }
        };
        const holder = try alloc.create(Holder);
        errdefer alloc.destroy(holder);
        holder.* = .{ .alloc = alloc, .frame = frame };

        var err_: ?*glib.Error = null;
        const texture = builder.build(
            Holder.destroy,
            holder,
            &err_,
        ) orelse {
            if (err_) |err| {
                defer err.free();
                log.warn("failed to build dmabuf err={s}", .{err.f_message orelse "(unknown)"});
            }
            return error.DmabufBuildFailed;
        };

        // Swap out the old texture.
        if (priv.texture) |old| old.as(gobject.Object).unref();
        priv.texture = texture;
    }

    /// Holder for the pixel data backing a `GdkMemoryTexture`. GTK
    /// ref-counts the `GBytes` we hand it and calls `memoryDestroy`
    /// when it no longer needs the data, at which point we can release
    /// the underlying exported frame.
    const MemoryHolder = struct {
        alloc: std.mem.Allocator,
        frame: ExportedFrame.Memory,
    };

    /// Build a `GdkMemoryTexture` from a CPU memory frame and set it as
    /// our current texture, unrefing any previous texture. This is the
    /// fallback path for drivers that can't export DMA-BUFs or renderers
    /// that export leased CPU frames.
    fn rebuildMemoryTexture(self: *Self, frame: ExportedFrame.Memory) !void {
        const priv = self.private();

        const app = Application.default();
        const alloc = app.allocator();

        var frame_mut = frame;
        const holder = alloc.create(MemoryHolder) catch |err| {
            // We own the frame lease; make sure it doesn't leak.
            frame_mut.deinit();
            return err;
        };
        errdefer alloc.destroy(holder);
        holder.* = .{ .alloc = alloc, .frame = frame_mut };

        // `GdkMemoryTexture` keeps a reference to the `GBytes` for as
        // long as it needs the pixel data, so we hand it our holder and
        // get the frame released via the destroy notify below.
        const bytes = glib.Bytes.newWithFreeFunc(
            holder.frame.pixels.ptr,
            holder.frame.pixels.len,
            &memoryDestroy,
            holder,
        );
        errdefer bytes.unref();

        const stride: usize = if (@hasField(ExportedFrame.Memory, "stride"))
            @intCast(holder.frame.stride)
        else
            @as(usize, holder.frame.width) * 4;

        const texture = gdk.MemoryTexture.new(
            @intCast(holder.frame.width),
            @intCast(holder.frame.height),
            .r8g8b8a8_premultiplied,
            bytes,
            stride,
        );

        // The texture holds its own reference to the bytes now.
        bytes.unref();

        // Swap out the old texture.
        if (priv.texture) |old| old.as(gobject.Object).unref();
        priv.texture = texture.as(gdk.Texture);
    }

    /// Destroy callback for the `GBytes` backing a `GdkMemoryTexture`.
    fn memoryDestroy(data: ?*anyopaque) callconv(.c) void {
        const holder: *MemoryHolder = @ptrCast(@alignCast(data orelse return));
        holder.frame.deinit();
        holder.alloc.destroy(holder);
    }

    //---------------------------------------------------------------
    // Class

    pub const Class = extern struct {
        parent_class: Parent.Class,
        var parent: *Parent.Class = undefined;
        pub const Instance = Self;

        fn init(class: *Class) callconv(.c) void {
            // Virtual methods
            gobject.Object.virtual_methods.dispose.implement(class, &dispose);
            gtk.Widget.virtual_methods.realize.implement(class, &realize);
            gtk.Widget.virtual_methods.unrealize.implement(class, &unrealize);
            gtk.Widget.virtual_methods.size_allocate.implement(class, &sizeAllocate);
            gtk.Widget.virtual_methods.snapshot.implement(class, &snapshot);

            // Signals
            signals.resize.impl.register(.{});
        }

        pub const as = C.Class.as;
        pub const bindTemplateChildPrivate = C.Class.bindTemplateChildPrivate;
        pub const bindTemplateCallback = C.Class.bindTemplateCallback;
    };
};
