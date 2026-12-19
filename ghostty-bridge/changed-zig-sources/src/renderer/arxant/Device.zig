//! The ARXANT render device context.
const Device = @This();

const std = @import("std");
const Allocator = std.mem.Allocator;
const arxant = @import("arxant_renderer");
const global = @import("../../global.zig");

const log = std.log.scoped(.arxant);

/// Options used when creating the ARXANT device.
pub const Options = struct {
    preferred_device: ?[*:0]const u8 = null,
    require_vulkan: bool = false,

    /// Opaque host handle for this device, such as a GDK display. The renderer
    /// never dereferences it; it is retained so surface and host negotiation can
    /// recover the display the device was created with.
    display: ?*anyopaque = null,

    /// The host prefers an OpenGL content backend even when Vulkan is
    /// available. Advisory only: `route_selection` still picks the backend.
    prefer_opengl: bool = false,

    /// Explicit renderer route. `null` defers to `ARXANT_TERMINAL_RENDERER`
    /// (`auto`, `vulkan` or `opengl`).
    route_selection: ?arxant.RouteSelection = null,

    /// Refuse a silent backend or transport substitution when the selected
    /// route cannot be honoured.
    route_strict: bool = false,

    /// Live GL context description gathered by the GTK host. Without it the
    /// renderer must assume opaque-FD GL interop is unavailable.
    gl_probe: ?arxant.GlContextProbe = null,
};

/// GL context description shape used by `Options.gl_probe`, so callers that
/// cannot import the arxant module still build a well-typed probe.
pub const GlProbe = arxant.GlContextProbe;

/// Error set shared by the whole ARXANT backend.
pub const Error = error{
    NotReady,
    InvalidArgument,
    Unsupported,
    OutOfMemory,
    DeviceLost,
    /// The selected route could not be established and fallback is refused.
    RouteRejected,
};

/// Resolved renderer route plus the GL context probe it was negotiated with.
pub const Route = struct {
    selection: arxant.RouteSelection = .auto,
    strict: bool = false,
    gl_probe: ?arxant.GlContextProbe = null,

    /// A GL probe is only trustworthy once the consumer realized a context;
    /// the host reports `context_generation == 0` for an unprobed context.
    pub fn probeValid(self: Route) bool {
        const probe = self.gl_probe orelse return false;
        return probe.context_generation != 0;
    }
};

/// Environment variable selecting the content backend at startup.
pub const route_env = "ARXANT_TERMINAL_RENDERER";
/// Environment variable forcing strict route selection (no silent fallback).
pub const route_strict_env = "ARXANT_TERMINAL_RENDERER_STRICT";

preferred_device: ?[:0]u8,
display: ?*anyopaque,
prefer_opengl: bool,
require_vulkan: bool,
route: Route,
capabilities: arxant.RendererCapabilities = .{},
transport: arxant.TransportKind = .memory,
next_surface_id: std.atomic.Value(u64) = .{ .raw = 1 },
next_glyph_index: std.atomic.Value(u32) = .{ .raw = 1 },

pub fn init(alloc: Allocator, options: Options) Error!*Device {
    const self = try alloc.create(Device);
    errdefer alloc.destroy(self);

    const preferred_device = if (options.preferred_device) |name|
        alloc.dupeSentinel(u8, std.mem.span(name), 0) catch return error.OutOfMemory
    else
        null;
    errdefer if (preferred_device) |name| alloc.free(name);

    self.* = .{
        .preferred_device = preferred_device,
        .display = options.display,
        .prefer_opengl = options.prefer_opengl,
        .require_vulkan = options.require_vulkan,
        .route = .{
            .selection = options.route_selection orelse selectionFromEnv(),
            .strict = options.route_strict or strictFromEnv(),
            .gl_probe = options.gl_probe,
        },
    };
    return self;
}

pub fn deinit(self: *Device, alloc: Allocator) void {
    if (self.preferred_device) |name| alloc.free(name);
    alloc.destroy(self);
}

pub fn nextSurfaceId(self: *Device) u64 {
    return self.next_surface_id.fetchAdd(1, .monotonic);
}

pub fn nextGlyphIndex(self: *Device) u32 {
    return self.next_glyph_index.fetchAdd(1, .monotonic);
}

/// Parse `ARXANT_TERMINAL_RENDERER`. An unrecognised value keeps `auto` so a
/// typo can never silently pin a broken backend.
pub fn selectionFromEnv() arxant.RouteSelection {
    const value = global.environ().getPosix(route_env) orelse return .auto;
    if (std.ascii.eqlIgnoreCase(value, "vulkan")) return .vulkan;
    if (std.ascii.eqlIgnoreCase(value, "opengl") or
        std.ascii.eqlIgnoreCase(value, "gl")) return .opengl;
    if (value.len > 0 and !std.ascii.eqlIgnoreCase(value, "auto")) {
        log.warn("{s}={s} is not auto|vulkan|opengl, using auto", .{ route_env, value });
    }
    return .auto;
}

pub fn strictFromEnv() bool {
    const value = global.environ().getPosix(route_strict_env) orelse return false;
    return value.len > 0 and !std.mem.eql(u8, value, "0") and
        !std.ascii.eqlIgnoreCase(value, "false") and !std.ascii.eqlIgnoreCase(value, "no");
}

/// Renderer creation flags. Opaque-FD GL export is only requested when the
/// host supplied a live GL context; strict routes also refuse fallback.
pub fn rendererFlags(self: *const Device) u32 {
    var flags: u32 = 0;
    if (self.require_vulkan) flags |= arxant.AT_RENDERER_REQUIRE_VULKAN;
    if (self.route.probeValid()) flags |= arxant.AT_RENDERER_FLAG_ENABLE_OPAQUE_FD_GL;
    if (self.route.strict) {
        flags |= arxant.AT_RENDERER_FLAG_NO_BACKEND_FALLBACK;
    }
    return flags;
}

/// Flags for `at_surface_create`. Mailbox coalescing is always on; the
/// opaque-FD transport is only requested when the renderer accepted it.
pub fn surfaceFlags(self: *const Device) u32 {
    var flags: u32 = arxant.AT_SURFACE_FLAG_MAILBOX_COALESCE;
    if (self.transport == .opaque_fd_gl) flags |= arxant.AT_SURFACE_FLAG_OPAQUE_FD_GL;
    return flags;
}

pub fn prefersOpaqueFdGl(self: *const Device) bool {
    return self.transport == .opaque_fd_gl;
}

/// Whether the negotiated renderer is running content on Vulkan. Reports false
/// until `configure` has resolved the renderer capabilities.
pub fn isVulkanActive(self: *const Device) bool {
    if (self.capabilities.vulkan_available == 0) return false;
    return self.capabilities.selected_content_backend ==
        @intFromEnum(arxant.ContentBackend.vulkan);
}

/// Downgrade the renderer route to CPU memory transport after the apprt
/// reported unhealthy presentation. Runs on the render thread, which
/// `at_renderer_set_route_policy` requires, and re-pins the local transport so
/// `present` stops polling opaque-FD frames.
pub fn downgradeToMemory(self: *Device, renderer: *arxant.Renderer) void {
    if (self.transport == .memory) return;
    var policy = self.route.selection.toPolicy(self.route.strict);
    policy.preferred_transport = @intFromEnum(arxant.TransportKind.memory);
    const set_res = arxant.at_renderer_set_route_policy(renderer, &policy);
    if (set_res != .success) {
        log.warn("at_renderer_set_route_policy (memory downgrade) failed: {s}", .{
            arxant.at_result_string(set_res),
        });
    }
    self.transport = .memory;
}

/// Apply the route policy, verify the readback, and negotiate capabilities.
/// Called on the render thread before any surface is created, because surface
/// transport flags are fixed for the lifetime of that surface.
pub fn configure(self: *Device, renderer: *arxant.Renderer) Error!void {
    const policy = self.route.selection.toPolicy(self.route.strict);
    const set_res = arxant.at_renderer_set_route_policy(renderer, &policy);
    if (set_res != .success) {
        log.warn("at_renderer_set_route_policy failed: {s}", .{arxant.at_result_string(set_res)});
        return mapResultError(set_res);
    }

    var readback: arxant.RoutePolicy = .{};
    const get_res = arxant.at_renderer_get_route_policy(renderer, &readback);
    if (get_res != .success) {
        log.warn("at_renderer_get_route_policy failed: {s}", .{arxant.at_result_string(get_res)});
        return mapResultError(get_res);
    }
    if (readback.mode != policy.mode or
        readback.preferred_transport != policy.preferred_transport or
        readback.strict_no_backend_fallback != policy.strict_no_backend_fallback)
    {
        log.warn("route policy readback mismatch: mode={} transport={} strict={}", .{
            readback.mode,
            readback.preferred_transport,
            readback.strict_no_backend_fallback,
        });
        return error.InvalidArgument;
    }

    var caps: arxant.RendererCapabilities = .{};
    const probe: ?*const arxant.GlContextProbe = if (self.route.gl_probe) |*value| value else null;
    const query_res = arxant.at_renderer_query_capabilities(renderer, probe, &caps);
    if (query_res != .success) {
        log.warn("at_renderer_query_capabilities failed: {s}", .{
            arxant.at_result_string(query_res),
        });
        return mapResultError(query_res);
    }
    self.capabilities = caps;
    self.transport = transportFromCapabilities(caps);

    // Surface creation follows the policy preference, not the probed transport. Pin the
    // negotiated route so a missing GL import extension cannot produce GPU-only frames
    // for a memory consumer.
    if (policy.preferred_transport != @intFromEnum(self.transport)) {
        var selected_policy = policy;
        selected_policy.preferred_transport = @intFromEnum(self.transport);
        const pin_res = arxant.at_renderer_set_route_policy(renderer, &selected_policy);
        if (pin_res != .success) {
            log.warn("at_renderer_set_route_policy (negotiated transport) failed: {s}", .{
                arxant.at_result_string(pin_res),
            });
            return mapResultError(pin_res);
        }
    }

    if (caps.reject_reason != @intFromEnum(arxant.CapabilityRejectReason.none)) {
        log.info("route rejected transport={} detail={s}", .{
            caps.selected_transport,
            arxant.capabilityDiagnostic(&caps),
        });
    }

    // A strict route never accepts a substitution. Vulkan content without the
    // opaque-FD transport is still valid, but a requested openGL backend or a
    // requested opaque-FD transport that degraded must fail closed.
    if (self.route.strict) {
        if (self.route.selection == .opengl and
            caps.selected_content_backend != @intFromEnum(arxant.ContentBackend.opengl))
        {
            log.warn("strict route refused an openGL backend substitution", .{});
            return error.RouteRejected;
        }
        if (self.route.selection == .vulkan and
            caps.selected_content_backend != @intFromEnum(arxant.ContentBackend.vulkan))
        {
            log.warn("strict route refused a Vulkan backend substitution", .{});
            return error.RouteRejected;
        }
    }
    return;
}

fn transportFromCapabilities(caps: arxant.RendererCapabilities) arxant.TransportKind {
    if (caps.opaque_fd_gl_supported != 0 and
        caps.selected_transport == @intFromEnum(arxant.TransportKind.opaque_fd_gl))
        return .opaque_fd_gl;
    if (caps.dmabuf_supported != 0 and
        caps.selected_transport == @intFromEnum(arxant.TransportKind.dmabuf))
        return .dmabuf;
    return .memory;
}

pub fn mapResultError(res: arxant.Result) Error {
    return switch (res) {
        .not_ready => error.NotReady,
        .invalid_argument => error.InvalidArgument,
        .unsupported => error.Unsupported,
        .out_of_memory => error.OutOfMemory,
        .device_lost => error.DeviceLost,
        .success => unreachable,
    };
}
