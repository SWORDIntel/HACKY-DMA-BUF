//! Renderer implementation and utilities. The renderer is responsible for
//! taking the internal screen state and turning into some output format,
//! usually for a screen.
//!
//! The renderer is closely tied to the windowing system which usually
//! has to prepare the window for the given renderer using system-specific
//! APIs. The renderers in this package assume that the renderer is already
//! setup (OpenGL has a context, Vulkan has a surface, etc.)

const build_config = @import("build_config.zig");

const cursor = @import("renderer/cursor.zig");
const message = @import("renderer/message.zig");
const size = @import("renderer/size.zig");
pub const shadertoy = @import("renderer/shadertoy.zig");
pub const Backend = @import("renderer/backend.zig").Backend;
pub const GenericRenderer = @import("renderer/generic.zig").Renderer;
pub const Metal = @import("renderer/Metal.zig");
pub const OpenGL = @import("renderer/OpenGL.zig");
pub const Arxant = @import("renderer/Arxant.zig");
pub const Options = @import("renderer/Options.zig");
pub const Overlay = @import("renderer/Overlay.zig");
pub const Thread = @import("renderer/Thread.zig");
pub const State = @import("renderer/State.zig");
pub const CursorStyle = cursor.Style;
pub const Message = message.Message;
pub const Size = size.Size;
pub const Coordinate = size.Coordinate;
pub const CellSize = size.CellSize;
pub const ScreenSize = size.ScreenSize;
pub const GridSize = size.GridSize;
pub const Padding = size.Padding;
pub const cursorStyle = cursor.style;
pub const lib = @import("lib/main.zig");

const generic_mod = @import("renderer/generic.zig");
const std = @import("std");
const apprt = @import("apprt.zig");
const global = @import("global.zig");
const font = @import("font/main.zig");

const GraphicsAPI = switch (build_config.renderer) {
    .metal => Metal,
    .opengl => OpenGL,
    .arxant => Arxant,
};

/// The implementation to use for the renderer. The `.metal` and `.opengl`
/// builds use a comptime-chosen renderer; the `.arxant` build exposes a
/// runtime union that selects between the ARXANT and OpenGL backends.
pub const Renderer = switch (build_config.renderer) {
    .metal, .opengl => GenericRenderer(GraphicsAPI),
    .arxant => RuntimeRenderer,
};

/// The app-scoped render device from which surface renderers are created.
pub const Device = switch (build_config.renderer) {
    .metal, .opengl => GraphicsAPI.Device,
    .arxant => RuntimeDevice,
};

/// The health status of a renderer. These must be shared across all
/// renderers even if some states aren't reachable so that our API users
/// can use the same enum for all renderers.
pub const Health = enum(c_int) {
    healthy,
    unhealthy,

    test "ghostty.h Health" {
        try lib.checkGhosttyHEnum(Health, "GHOSTTY_RENDERER_HEALTH_");
    }
};

test {
    // Our comptime-chosen renderer
    _ = Renderer;

    _ = cursor;
    _ = message;
    _ = shadertoy;
    _ = size;
    _ = Thread;
    _ = State;
}

// ---------------------------------------------------------------------------
// ARXANT runtime renderer selection
//
// The `.arxant` build exposes a runtime-selectable renderer. `RuntimeDevice`
// picks between the ARXANT renderer (Vulkan-backed or CPU/memory) and the
// OpenGL renderer, and `RuntimeRenderer` forwards every surface call to the
// active variant. The `.metal`/`.opengl` builds never instantiate these.
// ---------------------------------------------------------------------------

const RuntimeDevice = union(enum) {
    arxant: *Arxant.Device,
    opengl: *OpenGL.Device,

    const arxant_abi = @import("arxant_renderer");

    /// Re-exported so `renderer.Device.Options` / `renderer.Device.GlProbe`
    /// keep resolving for the apprt.
    pub const Options = Arxant.Device.Options;
    pub const GlProbe = Arxant.Device.GlProbe;

    pub fn init(alloc: std.mem.Allocator, options: Arxant.Device.Options) !*RuntimeDevice {
        const self = try alloc.create(RuntimeDevice);
        errdefer alloc.destroy(self);

        const selection = options.route_selection orelse Arxant.Device.selectionFromEnv();
        const strict = options.route_strict or Arxant.Device.strictFromEnv();

        switch (selection) {
            .opengl => return initOpengl(alloc, self, options, strict),

            .vulkan => {
                if (probeVulkanAvailable(options, false)) {
                    self.* = .{ .arxant = try Arxant.Device.init(alloc, options) };
                    return self;
                }
                if (strict) return error.Unsupported;
                if (options.display != null) return initOpengl(alloc, self, options, strict);
                self.* = .{ .arxant = try Arxant.Device.init(alloc, options) };
                return self;
            },

            .auto => {
                // A host that already has a live GL context may prefer the
                // OpenGL renderer even when Vulkan is available.
                if (options.prefer_opengl and options.display != null)
                    return initOpengl(alloc, self, options, strict);
                // Do not auto-select Vulkan when it would fall back to CPU
                // memory copies instead of a negotiated zero-copy transport.
                if (probeVulkanAvailable(options, true)) {
                    self.* = .{ .arxant = try Arxant.Device.init(alloc, options) };
                    return self;
                }
                if (options.display != null) return initOpengl(alloc, self, options, strict);
                self.* = .{ .arxant = try Arxant.Device.init(alloc, options) };
                return self;
            },
        }
    }

    fn initOpengl(
        alloc: std.mem.Allocator,
        self: *RuntimeDevice,
        options: Arxant.Device.Options,
        strict: bool,
    ) !*RuntimeDevice {
        if (options.display) |display| {
            if (OpenGL.Device.init(alloc, .{ .display = @ptrCast(display) })) |device| {
                self.* = .{ .opengl = device };
                return self;
            } else |_| {
                // OpenGL initialization failed; fall through to the fallback.
            }
        }
        if (strict) return error.Unsupported;
        self.* = .{ .arxant = try Arxant.Device.init(alloc, options) };
        return self;
    }

    pub fn deinit(self: *RuntimeDevice, alloc: std.mem.Allocator) void {
        switch (self.*) {
            .arxant => |device| device.deinit(alloc),
            .opengl => |device| device.deinit(alloc),
        }
        alloc.destroy(self);
    }

    /// Probe whether the ARXANT renderer can establish a Vulkan content
    /// backend, using a throwaway renderer so the real device keeps its own
    /// lifecycle and route negotiation.
    fn probeVulkanAvailable(options: Arxant.Device.Options, require_zero_copy: bool) bool {
        const desc: arxant_abi.RendererDesc = .{};
        var renderer_ptr: *arxant_abi.Renderer = undefined;
        if (arxant_abi.at_renderer_create(&desc, &renderer_ptr) != .success) return false;
        defer arxant_abi.at_renderer_destroy(renderer_ptr);

        var caps: arxant_abi.RendererCapabilities = .{};
        const probe: ?*const arxant_abi.GlContextProbe =
            if (options.gl_probe) |*value| value else null;
        if (arxant_abi.at_renderer_query_capabilities(renderer_ptr, probe, &caps) != .success)
            return false;
        if (caps.vulkan_available == 0 or
            caps.selected_content_backend != @intFromEnum(arxant_abi.ContentBackend.vulkan))
            return false;
        if (!require_zero_copy) return true;
        return caps.selected_transport == @intFromEnum(arxant_abi.TransportKind.dmabuf) or
            caps.selected_transport == @intFromEnum(arxant_abi.TransportKind.opaque_fd_gl);
    }
};

const RuntimeRenderer = union(enum) {
    arxant: GenericRenderer(Arxant),
    opengl: GenericRenderer(OpenGL),

    const arxant_abi = @import("arxant_renderer");
    const Dmabuf = @import("renderer/Dmabuf.zig");

    /// Shared graphics API surface. `cell.zig` and `image.zig` reach the ABI
    /// types (`Buffer`, `Texture`, `shaders`, ...) through `Renderer.API`; the
    /// ARXANT wrapper re-exports the OpenGL ABI structs, so both backends
    /// agree on the shared types even at runtime.
    pub const API = Arxant;

    pub const DerivedConfig = generic_mod.DerivedConfig;
    pub const AnimationWake = generic_mod.AnimationWake;

    /// A finished frame ready to be consumed by the apprt, normalized across
    /// the ARXANT and OpenGL backends. `y_is_down` describes the orientation
    /// of the active backend so the apprt can present without a comptime flag.
    pub const ExportedFrame = struct {
        frame: Frame,
        y_is_down: bool,
        width: u32,
        height: u32,

        pub const Frame = union(enum) {
            dmabuf: DmabufFrame,
            memory: Memory,
            opaque_fd_gl: Arxant.ExportedFrame.OpaqueFdGlFrame,
        };

        pub const DmabufFrame = struct {
            width: u32,
            height: u32,
            fourcc: u32,
            modifier: u64,
            premultiplied: bool,
            planes: Dmabuf.Planes,
            arxant_frame: ?arxant_abi.ExportedFrame = null,

            pub fn deinit(self: *DmabufFrame) void {
                self.planes.deinit();
                if (self.arxant_frame) |af| {
                    var copy = af;
                    arxant_abi.at_frame_release(&copy);
                }
            }
        };

        pub const Memory = struct {
            width: u32,
            height: u32,
            pixels: []const u8,
            /// OpenGL memory frames own heap pixels; ARXANT memory frames hold
            /// a renderer lease instead.
            alloc: ?std.mem.Allocator = null,
            arxant_frame: ?arxant_abi.ExportedFrame = null,

            pub fn deinit(self: *Memory) void {
                if (self.arxant_frame) |af| {
                    var copy = af;
                    arxant_abi.at_frame_release(&copy);
                } else if (self.alloc) |a| {
                    a.free(@constCast(self.pixels));
                }
            }
        };

        pub fn deinit(self: *ExportedFrame) void {
            switch (self.frame) {
                .dmabuf => |*frame| frame.deinit(),
                .memory => |*frame| frame.deinit(),
                .opaque_fd_gl => |*frame| frame.deinit(),
            }
        }
    };

    pub fn init(alloc: std.mem.Allocator, options: Options) !RuntimeRenderer {
        return switch (options.device.*) {
            .arxant => .{ .arxant = try GenericRenderer(Arxant).init(alloc, options) },
            .opengl => .{ .opengl = try GenericRenderer(OpenGL).init(alloc, options) },
        };
    }

    pub fn deinit(self: *RuntimeRenderer) void {
        switch (self.*) {
            .arxant => |*renderer| renderer.deinit(),
            .opengl => |*renderer| renderer.deinit(),
        }
    }

    pub fn threadEnter(self: *RuntimeRenderer, surface: *apprt.Surface) !void {
        switch (self.*) {
            .arxant => |*renderer| try renderer.threadEnter(surface),
            .opengl => |*renderer| try renderer.threadEnter(surface),
        }
    }

    pub fn threadExit(self: *RuntimeRenderer) void {
        switch (self.*) {
            .arxant => |*renderer| renderer.threadExit(),
            .opengl => |*renderer| renderer.threadExit(),
        }
    }

    pub fn loopEnter(self: *RuntimeRenderer, thr: *Thread) !void {
        switch (self.*) {
            .arxant => |*renderer| try renderer.loopEnter(thr),
            .opengl => |*renderer| try renderer.loopEnter(thr),
        }
    }

    pub fn loopExit(self: *RuntimeRenderer) void {
        switch (self.*) {
            .arxant => |*renderer| renderer.loopExit(),
            .opengl => |*renderer| renderer.loopExit(),
        }
    }

    pub fn displayRealized(self: *RuntimeRenderer) !void {
        switch (self.*) {
            .arxant => |*renderer| try renderer.displayRealized(),
            .opengl => |*renderer| try renderer.displayRealized(),
        }
    }

    pub fn displayUnrealized(self: *RuntimeRenderer) void {
        switch (self.*) {
            .arxant => |*renderer| renderer.displayUnrealized(),
            .opengl => |*renderer| renderer.displayUnrealized(),
        }
    }

    pub fn takeFrame(self: *RuntimeRenderer) ?ExportedFrame {
        return switch (self.*) {
            .arxant => |*renderer| convertArxantFrame(renderer.takeFrame()),
            .opengl => |*renderer| convertOpenglFrame(renderer.takeFrame()),
        };
    }

    pub fn takeFrameProducedNs(self: *const RuntimeRenderer) i64 {
        return switch (self.*) {
            .arxant => |*renderer| renderer.takeFrameProducedNs(),
            .opengl => |*renderer| renderer.takeFrameProducedNs(),
        };
    }

    pub fn markInputTimestamp(self: *RuntimeRenderer) void {
        switch (self.*) {
            .arxant => |*renderer| renderer.markInputTimestamp(),
            .opengl => |*renderer| renderer.markInputTimestamp(),
        }
    }

    pub fn consumeInputTimestamp(self: *RuntimeRenderer) i64 {
        return switch (self.*) {
            .arxant => |*renderer| renderer.consumeInputTimestamp(),
            .opengl => |*renderer| renderer.consumeInputTimestamp(),
        };
    }

    pub fn setMacOSDisplayID(self: *RuntimeRenderer, id: u32, draw_now: *global.xev.Async) !void {
        switch (self.*) {
            .arxant => |*renderer| try renderer.setMacOSDisplayID(id, draw_now),
            .opengl => |*renderer| try renderer.setMacOSDisplayID(id, draw_now),
        }
    }

    pub fn animationWake(self: *const RuntimeRenderer) ?AnimationWake {
        return switch (self.*) {
            .arxant => |*renderer| renderer.animationWake(),
            .opengl => |*renderer| renderer.animationWake(),
        };
    }

    pub fn hasVsync(self: *const RuntimeRenderer) bool {
        return switch (self.*) {
            .arxant => |*renderer| renderer.hasVsync(),
            .opengl => |*renderer| renderer.hasVsync(),
        };
    }

    pub fn setFocus(self: *RuntimeRenderer, focus: bool) !void {
        switch (self.*) {
            .arxant => |*renderer| try renderer.setFocus(focus),
            .opengl => |*renderer| try renderer.setFocus(focus),
        }
    }

    pub fn setPresentationHealth(self: *RuntimeRenderer, health: Health) void {
        switch (self.*) {
            .arxant => |*renderer| renderer.setPresentationHealth(health),
            .opengl => |*renderer| renderer.setPresentationHealth(health),
        }
    }

    pub fn setVisible(self: *RuntimeRenderer, visible: bool) void {
        switch (self.*) {
            .arxant => |*renderer| renderer.setVisible(visible),
            .opengl => |*renderer| renderer.setVisible(visible),
        }
    }

    pub fn releaseGpuResources(self: *RuntimeRenderer) void {
        switch (self.*) {
            .arxant => |*renderer| renderer.releaseGpuResources(),
            .opengl => |*renderer| renderer.releaseGpuResources(),
        }
    }

    pub fn setFontGrid(self: *RuntimeRenderer, grid: *font.SharedGrid) void {
        switch (self.*) {
            .arxant => |*renderer| renderer.setFontGrid(grid),
            .opengl => |*renderer| renderer.setFontGrid(grid),
        }
    }

    pub fn updateFrame(
        self: *RuntimeRenderer,
        state: *State,
        cursor_blink_visible: bool,
    ) std.mem.Allocator.Error!void {
        switch (self.*) {
            .arxant => |*renderer| try renderer.updateFrame(state, cursor_blink_visible),
            .opengl => |*renderer| try renderer.updateFrame(state, cursor_blink_visible),
        }
    }

    pub fn drawFrame(self: *RuntimeRenderer, sync: bool) !void {
        switch (self.*) {
            .arxant => |*renderer| try renderer.drawFrame(sync),
            .opengl => |*renderer| try renderer.drawFrame(sync),
        }
    }

    pub fn changeConfig(self: *RuntimeRenderer, config: *DerivedConfig) !void {
        switch (self.*) {
            .arxant => |*renderer| try renderer.changeConfig(config),
            .opengl => |*renderer| try renderer.changeConfig(config),
        }
    }

    pub fn setScreenSize(self: *RuntimeRenderer, screen_size: Size) void {
        switch (self.*) {
            .arxant => |*renderer| renderer.setScreenSize(screen_size),
            .opengl => |*renderer| renderer.setScreenSize(screen_size),
        }
    }

    // Direct-field accessors used by the renderer thread and apprt, since a
    // tagged union cannot expose its payload fields directly.

    pub fn surfaceMailbox(self: *RuntimeRenderer) *apprt.surface.Mailbox {
        return switch (self.*) {
            .arxant => |*renderer| &renderer.surface_mailbox,
            .opengl => |*renderer| &renderer.surface_mailbox,
        };
    }

    pub fn drawMutex(self: *RuntimeRenderer) *std.Io.Mutex {
        return switch (self.*) {
            .arxant => |*renderer| &renderer.draw_mutex,
            .opengl => |*renderer| &renderer.draw_mutex,
        };
    }

    pub fn displayRealizedRef(self: *RuntimeRenderer) *bool {
        return switch (self.*) {
            .arxant => |*renderer| &renderer.display_realized,
            .opengl => |*renderer| &renderer.display_realized,
        };
    }

    pub fn searchMatches(self: *RuntimeRenderer) *?Message.SearchMatches {
        return switch (self.*) {
            .arxant => |*renderer| &renderer.search_matches,
            .opengl => |*renderer| &renderer.search_matches,
        };
    }

    pub fn searchSelectedMatch(self: *RuntimeRenderer) *?Message.SearchMatch {
        return switch (self.*) {
            .arxant => |*renderer| &renderer.search_selected_match,
            .opengl => |*renderer| &renderer.search_selected_match,
        };
    }

    pub fn searchMatchesDirty(self: *RuntimeRenderer) *bool {
        return switch (self.*) {
            .arxant => |*renderer| &renderer.search_matches_dirty,
            .opengl => |*renderer| &renderer.search_matches_dirty,
        };
    }

    fn convertArxantFrame(frame: ?Arxant.ExportedFrame) ?ExportedFrame {
        const f = frame orelse return null;
        return switch (f) {
            .dmabuf => |dmabuf| .{
                .frame = .{ .dmabuf = .{
                    .width = dmabuf.width,
                    .height = dmabuf.height,
                    .fourcc = dmabuf.fourcc,
                    .modifier = dmabuf.modifier,
                    .premultiplied = dmabuf.premultiplied,
                    .planes = dmabuf.planes,
                    .arxant_frame = dmabuf.arxant_frame,
                } },
                .y_is_down = true,
                .width = dmabuf.width,
                .height = dmabuf.height,
            },
            .memory => |memory| .{
                .frame = .{ .memory = .{
                    .width = memory.width,
                    .height = memory.height,
                    .pixels = memory.pixels,
                    .arxant_frame = memory.arxant_frame,
                } },
                .y_is_down = true,
                .width = memory.width,
                .height = memory.height,
            },
            .opaque_fd_gl => |opaque_frame| .{
                .frame = .{ .opaque_fd_gl = opaque_frame },
                .y_is_down = true,
                .width = opaque_frame.width,
                .height = opaque_frame.height,
            },
        };
    }

    fn convertOpenglFrame(frame: ?OpenGL.ExportedFrame) ?ExportedFrame {
        const f = frame orelse return null;
        return switch (f) {
            .dmabuf => |dmabuf| .{
                .frame = .{ .dmabuf = .{
                    .width = dmabuf.width,
                    .height = dmabuf.height,
                    .fourcc = dmabuf.fourcc,
                    .modifier = dmabuf.modifier,
                    .premultiplied = dmabuf.premultiplied,
                    .planes = dmabuf.planes,
                    .arxant_frame = null,
                } },
                .y_is_down = false,
                .width = dmabuf.width,
                .height = dmabuf.height,
            },
            .memory => |memory| .{
                .frame = .{ .memory = .{
                    .width = memory.width,
                    .height = memory.height,
                    .pixels = memory.pixels,
                    .alloc = memory.alloc,
                } },
                .y_is_down = false,
                .width = memory.width,
                .height = memory.height,
            },
        };
    }
};
