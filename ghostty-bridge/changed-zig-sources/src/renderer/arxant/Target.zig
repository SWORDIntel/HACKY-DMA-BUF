//! Represents an ARXANT render target wrapping `*arxant.Surface`.
const Self = @This();

const std = @import("std");
const arxant = @import("arxant_renderer");
const Device = @import("Device.zig");

const log = std.log.scoped(.arxant);

pub const Options = struct {
    renderer: *arxant.Renderer,
    surface_id: u64,
    width: usize,
    height: usize,
    scale_factor: f64 = 1.0,
    max_buffer_count: u32 = 3,
};

surface: *arxant.Surface,
width: usize,
height: usize,
owns_surface: bool,

pub fn init(opts: Options) Device.Error!Self {
    const w: u32 = @max(1, @as(u32, @intCast(opts.width)));
    const h: u32 = @max(1, @as(u32, @intCast(opts.height)));
    const desc: arxant.SurfaceDesc = .{
        .surface_id = opts.surface_id,
        .initial_extent = .{ .width = w, .height = h },
        .scale_factor = if (opts.scale_factor > 0.0) opts.scale_factor else 1.0,
        .max_buffer_count = opts.max_buffer_count,
    };

    var surface: *arxant.Surface = undefined;
    const res = arxant.at_surface_create(opts.renderer, &desc, &surface);
    if (res != .success) {
        log.warn("at_surface_create failed: {s}", .{arxant.at_result_string(res)});
        return Device.mapResultError(res);
    }

    return .{
        .surface = surface,
        .width = opts.width,
        .height = opts.height,
        .owns_surface = true,
    };
}

pub fn fromSurface(surface: *arxant.Surface, width: usize, height: usize) Self {
    return .{
        .surface = surface,
        .width = width,
        .height = height,
        .owns_surface = false,
    };
}

pub fn resize(self: *Self, width: usize, height: usize) Device.Error!void {
    if (width == 0 or height == 0) {
        self.width = width;
        self.height = height;
        return;
    }

    const extent: arxant.Extent = .{
        .width = @intCast(width),
        .height = @intCast(height),
    };
    const res = arxant.at_surface_resize(self.surface, &extent);
    if (res != .success) {
        log.warn("at_surface_resize failed: {s}", .{arxant.at_result_string(res)});
        return Device.mapResultError(res);
    }

    self.width = width;
    self.height = height;
}

pub fn deinit(self: *Self) void {
    if (self.owns_surface) {
        arxant.at_surface_destroy(self.surface);
        self.owns_surface = false;
    }
}
