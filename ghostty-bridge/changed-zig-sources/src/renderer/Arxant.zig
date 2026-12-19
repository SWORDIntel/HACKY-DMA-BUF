//! Graphics API wrapper for the ARXANT offscreen renderer C ABI.
pub const Arxant = @This();

const std = @import("std");
const Allocator = std.mem.Allocator;
const arxant = @import("arxant_renderer");
const shadertoy = @import("shadertoy.zig");
const apprt = @import("../apprt.zig");
const font = @import("../font/main.zig");
const configpkg = @import("../config.zig");
const global = @import("../global.zig");
const rendererpkg = @import("../renderer.zig");
const Renderer = rendererpkg.GenericRenderer(Arxant);
const Dmabuf = @import("Dmabuf.zig");
const imagepkg = @import("image.zig");

pub const Device = @import("arxant/Device.zig");
pub const GraphicsAPI = Arxant;
pub const Target = @import("arxant/Target.zig");
pub const Frame = @import("arxant/Frame.zig");
pub const RenderPass = @import("arxant/RenderPass.zig");
pub const Pipeline = @import("arxant/Pipeline.zig");
const bufferpkg = @import("arxant/buffer.zig");
pub const Buffer = bufferpkg.Buffer;
pub const Sampler = @import("arxant/Sampler.zig");
pub const Texture = @import("arxant/Texture.zig");
pub const shaders = @import("arxant/shaders.zig");

pub const custom_shader_target: shadertoy.Target = .glsl;
/// ARXANT uses a top-left (+Y = down) coordinate origin.
pub const custom_shader_y_is_down = true;
pub const worker_owned_resources = true;

/// Triple-buffering matches DEFAULT_MAX_BUFFER_POOL in arxant_renderer.
pub const swap_chain_count = 3;

/// Upper bound on background image tiles emitted for a repeating wallpaper.
/// Beyond it the image is placed once covering the screen instead, so a small
/// tiled image cannot flood the draw batch.
const max_bg_image_tiles: usize = 64;

const font_id_grayscale: arxant.ResourceId = 1;
const font_id_color: arxant.ResourceId = 2;

const log = std.log.scoped(.arxant);

const GlyphKey = struct {
    atlas: shaders.CellText.Atlas,
    x: u32,
    y: u32,
    w: u32,
    h: u32,
};

const PendingGlyph = struct {
    key: GlyphKey,
    glyph_index: u32,
    bearing_x: i32,
    bearing_y: i32,
    data_offset: usize,
    data_len: usize,
};

alloc: Allocator,
blending: configpkg.Config.AlphaBlending,
device: *Device,
surface_id: u64,
scale_factor: f64,
renderer: ?*arxant.Renderer = null,
surface: ?*arxant.Surface = null,
viewport_width: u32,
viewport_height: u32,
last_extent_width: u32,
last_extent_height: u32,
sequence: u64 = 0,
resize_generation: u64 = 1,

last_font_grid: ?*const font.SharedGrid = null,
grayscale_modified: usize = 0,
color_modified: usize = 0,
glyph_cache: std.AutoHashMapUnmanaged(GlyphKey, u32) = .empty,
uploaded_image_generations: std.AutoHashMapUnmanaged(imagepkg.Id, u64) = .empty,
retired_image_ids: std.ArrayListUnmanaged(imagepkg.Id) = .empty,

bg_rects: std.ArrayListUnmanaged(arxant.BgRect) = .empty,
text_runs: std.ArrayListUnmanaged(arxant.TextRun) = .empty,
image_runs: std.ArrayListUnmanaged(arxant.ImageRun) = .empty,
pending_gs_keys: std.ArrayListUnmanaged(PendingGlyph) = .empty,
pending_col_keys: std.ArrayListUnmanaged(PendingGlyph) = .empty,
pending_gs_uploads: std.ArrayListUnmanaged(arxant.GlyphUpload) = .empty,
pending_col_uploads: std.ArrayListUnmanaged(arxant.GlyphUpload) = .empty,
glyph_pixel_staging: std.ArrayListUnmanaged(u8) = .empty,

/// Set once the configured background image is uploaded as a renderer
/// resource, so it can be retired when the image goes away.
bg_image_uploaded: bool = false,

/// Monotonic revision for background image uploads.
bg_image_revision: u32 = 0,

pub fn init(
    alloc: Allocator,
    device: *Device,
    opts: rendererpkg.Options,
) !Arxant {
    const surface_id = device.nextSurfaceId();
    const width = opts.size.screen.width;
    const height = opts.size.screen.height;
    const scale_factor: f64 = if (opts.rt_surface.getContentScale()) |scale| blk: {
        const max_scale = @max(scale.x, scale.y);
        break :blk if (max_scale > 0.0) @floatCast(max_scale) else 1.0;
    } else |_| 1.0;

    const init_w: u32 = @max(1, width);
    const init_h: u32 = @max(1, height);
    return .{
        .alloc = alloc,
        .blending = opts.config.blending,
        .device = device,
        .surface_id = surface_id,
        .scale_factor = scale_factor,
        .viewport_width = width,
        .viewport_height = height,
        .last_extent_width = init_w,
        .last_extent_height = init_h,
    };
}

pub fn threadEnter(self: *Arxant, _: *apprt.Surface) !void {
    const renderer_desc: arxant.RendererDesc = .{
        .flags = self.device.rendererFlags(),
        .preferred_device = if (self.device.preferred_device) |name| name.ptr else null,
    };
    var renderer_ptr: *arxant.Renderer = undefined;
    const renderer_res = arxant.at_renderer_create(&renderer_desc, &renderer_ptr);
    if (renderer_res != .success) {
        log.warn("at_renderer_create failed: {s}", .{arxant.at_result_string(renderer_res)});
        return Device.mapResultError(renderer_res);
    }
    errdefer arxant.at_renderer_destroy(renderer_ptr);

    // The route policy and capability query have to settle before the surface
    // exists: its transport flags are immutable once `at_surface_create` runs.
    try self.device.configure(renderer_ptr);

    const surface_desc: arxant.SurfaceDesc = .{
        .surface_id = self.surface_id,
        .initial_extent = .{
            .width = self.last_extent_width,
            .height = self.last_extent_height,
        },
        .scale_factor = self.scale_factor,
        .max_buffer_count = swap_chain_count,
        .flags = self.device.surfaceFlags(),
    };
    var surface_ptr: *arxant.Surface = undefined;
    const surface_res = arxant.at_surface_create(renderer_ptr, &surface_desc, &surface_ptr);
    if (surface_res != .success) {
        log.warn("at_surface_create failed: {s}", .{arxant.at_result_string(surface_res)});
        return Device.mapResultError(surface_res);
    }
    self.renderer = renderer_ptr;
    self.surface = surface_ptr;

    log.debug("arxant route selection={s} backend={} transport={} flags=0x{x}", .{
        @tagName(self.device.route.selection),
        self.device.capabilities.selected_content_backend,
        @intFromEnum(self.device.transport),
        surface_desc.flags,
    });
}

pub fn threadExit(self: *Arxant) void {
    const renderer_ptr = self.renderer orelse return;
    var it = self.uploaded_image_generations.keyIterator();
    while (it.next()) |id_ptr| {
        _ = arxant.at_renderer_retire_resource(renderer_ptr, self.imageResourceId(id_ptr.*));
    }
    if (self.surface) |surface_ptr| arxant.at_surface_destroy(surface_ptr);
    arxant.at_renderer_destroy(renderer_ptr);
    self.surface = null;
    self.renderer = null;
}

pub fn deinit(self: *Arxant) void {
    self.uploaded_image_generations.deinit(self.alloc);
    self.retired_image_ids.deinit(self.alloc);

    self.glyph_cache.deinit(self.alloc);
    self.bg_rects.deinit(self.alloc);
    self.text_runs.deinit(self.alloc);
    self.image_runs.deinit(self.alloc);
    self.pending_gs_keys.deinit(self.alloc);
    self.pending_col_keys.deinit(self.alloc);
    self.pending_gs_uploads.deinit(self.alloc);
    self.pending_col_uploads.deinit(self.alloc);
    self.glyph_pixel_staging.deinit(self.alloc);
    self.* = undefined;
}

pub fn surfaceSize(self: *const Arxant) !struct { width: u32, height: u32 } {
    return .{
        .width = self.viewport_width,
        .height = self.viewport_height,
    };
}

pub fn setViewport(self: *Arxant, width: u32, height: u32) void {
    self.viewport_width = width;
    self.viewport_height = height;
}

pub fn drawFrameStart(self: *Arxant) void {
    _ = self;
}

pub fn drawFrameEnd(self: *Arxant) void {
    _ = self;
}

pub fn initShaders(
    self: *const Arxant,
    alloc: Allocator,
    custom_shaders: []const [:0]const u8,
) !shaders.Shaders {
    _ = self;
    return try shaders.Shaders.init(alloc, custom_shaders);
}

pub fn initTarget(self: *const Arxant, width: usize, height: usize) !Target {
    return Target.fromSurface(self.surface orelse return error.NotReady, width, height);
}

pub fn present(
    self: *Arxant,
    target: Target,
    presentation_health: rendererpkg.Health,
) !ExportedFrame {
    // Once the apprt reports unhealthy presentation, downgrade to CPU memory
    // so we stop exporting opaque-FD leases it cannot import.
    if (presentation_health == .unhealthy) {
        self.downgradeToMemory();
    }

    // Zero-copy GL interop first: the renderer only hands out an opaque-FD
    // frame when its negotiated transport is `opaque_fd_gl`. Any failure falls
    // through to the projected CPU frame below, which is always available.
    if (self.device.prefersOpaqueFdGl()) {
        if (self.pollOpaqueFdFrame(target)) |frame| return frame;
    }

    var af: arxant.ExportedFrame = std.mem.zeroes(arxant.ExportedFrame);
    const res = arxant.at_surface_poll_frame(target.surface, &af);
    if (res != .success) {
        return Device.mapResultError(res);
    }

    if (af.kind == @backingInt(arxant.FrameKind.dmabuf)) {
        errdefer arxant.at_frame_release(&af);
        if (af.num_planes < 1 or af.num_planes > Dmabuf.max_planes) {
            return error.InvalidDmabuf;
        }

        var planes: Dmabuf.Planes = .{ .count = @intCast(af.num_planes) };
        errdefer planes.deinit();

        for (0..planes.count) |i| {
            const src_fd = af.planes[i].fd;
            if (src_fd < 0) return error.InvalidDmabuf;
            const rc = std.posix.system.dup(src_fd);
            if (std.posix.errno(rc) != .SUCCESS) return error.InvalidDmabuf;
            planes.fds[i] = @intCast(rc);
            planes.offsets[i] = @intCast(af.planes[i].offset);
            planes.strides[i] = @intCast(af.planes[i].stride);
        }
        return .{ .dmabuf = .{
            .width = af.extent.width,
            .height = af.extent.height,
            .fourcc = af.fourcc,
            .modifier = af.modifier,
            .premultiplied = af.alpha_mode == @backingInt(arxant.AlphaMode.premultiplied),
            .planes = planes,
            .arxant_frame = af,
        } };
    }

    if (af.kind == @backingInt(arxant.FrameKind.memory)) {
        if (af.memory_pixels == null or af.memory_size == 0) {
            arxant.at_frame_release(&af);
            return error.InvalidFrame;
        }
        const ptr: [*]const u8 = @ptrCast(af.memory_pixels.?);
        return .{ .memory = .{
            .width = af.extent.width,
            .height = af.extent.height,
            .pixels = ptr[0..af.memory_size],
            .arxant_frame = af,
        } };
    }

    arxant.at_frame_release(&af);
    return error.UnsupportedFrameKind;
}

/// Downgrade presentation to CPU memory frames after the apprt reported
/// unhealthy presentation. Stops polling opaque-FD GL frames and re-pins the
/// renderer route policy so any later surface inherits the memory transport.
fn downgradeToMemory(self: *Arxant) void {
    self.device.downgradeToMemory(self.renderer orelse return);
}

/// Poll a zero-copy GL frame. Returns null when the renderer has no opaque-FD
/// frame ready (or refused to produce one), so the caller can fall back to the
/// CPU frame without treating the miss as an error.
fn pollOpaqueFdFrame(self: *Arxant, target: Target) ?ExportedFrame {
    _ = self;
    var desc: arxant.OpaqueFdGlDesc = .{};
    const res = arxant.at_surface_poll_opaque_fd_frame(target.surface, &desc);
    if (res != .success) return null;

    const valid = arxant.at_opaque_fd_gl_desc_validate(&desc);
    if (valid != .success) {
        log.warn("at_opaque_fd_gl_desc_validate rejected a polled frame: {s}", .{
            arxant.at_result_string(valid),
        });
        arxant.at_opaque_fd_frame_release(&desc);
        return null;
    }

    const damage: []const arxant.Rect = if (desc.damage_rects) |rects|
        (if (desc.damage_count > 0) rects[0..desc.damage_count] else rects[0..0])
    else
        &.{};

    return .{ .opaque_fd_gl = .{
        .surface_id = desc.surface_id,
        .sequence = desc.sequence,
        .width = desc.extent.width,
        .height = desc.extent.height,
        .pixel_format = desc.pixel_format,
        .gl_internal_format = desc.gl_internal_format,
        .premultiplied = desc.alpha_mode == @backingInt(arxant.AlphaMode.premultiplied),
        .damage = damage,
        .desc = desc,
    } };
}

/// A finished frame exported for presentation by the apprt.
pub const ExportedFrame = union(enum) {
    dmabuf: DmabufFrame,
    memory: Memory,
    opaque_fd_gl: OpaqueFdGlFrame,

    /// Keep the Rust image lease until GDK has finished with the imported
    /// texture. Duplicated FDs alone do not prevent producer slot reuse.
    pub const DmabufFrame = struct {
        width: u32,
        height: u32,
        fourcc: u32,
        modifier: u64,
        premultiplied: bool,
        planes: Dmabuf.Planes,
        arxant_frame: arxant.ExportedFrame,

        pub fn deinit(self: DmabufFrame) void {
            self.planes.deinit();
            var frame = self.arxant_frame;
            arxant.at_frame_release(&frame);
        }
    };

    /// RGBA8 pixel data with premultiplied alpha, tightly packed
    /// (`width * 4` bytes per row), in CPU memory.
    pub const Memory = struct {
        width: u32,
        height: u32,
        pixels: []const u8,
        arxant_frame: ?arxant.ExportedFrame = null,

        pub fn deinit(self: Memory) void {
            if (self.arxant_frame) |af| {
                var copy = af;
                arxant.at_frame_release(&copy);
            }
        }
    };

    /// Zero-copy GL interop frame. The consumer imports `desc.memory_fd` with
    /// `GL_EXT_memory_object_fd`, waits on `desc.producer_sync_fd`, and must
    /// signal exactly one consumer completion before releasing the lease.
    /// The imported FDs (>= 0) stay valid until the consumer takes ownership of
    /// them (by setting the field to -1) or this frame is released.
    pub const OpaqueFdGlFrame = struct {
        surface_id: u64,
        sequence: u64,
        width: u32,
        height: u32,
        pixel_format: u32,
        gl_internal_format: u32,
        premultiplied: bool,
        /// Damage rectangles borrowed from the frame lease.
        damage: []const arxant.Rect,
        desc: arxant.OpaqueFdGlDesc,

        /// Reverse completion must be signalled exactly once before release, or
        /// the producer keeps the slot out of the pool until it is quarantined.
        /// Safe from the consumer thread.
        pub fn notifyConsumerDone(self: *const OpaqueFdGlFrame, cancelled: bool) arxant.Result {
            var frame = self.desc;
            const completion: arxant.ConsumerCompletion = .{
                .surface_id = frame.surface_id,
                .resize_generation = frame.resize_generation,
                .allocation_generation = frame.allocation_generation,
                .sequence = frame.sequence,
                .lease_id = frame.lease_id,
                .slot_index = frame.slot_index,
                .cancelled = if (cancelled) 1 else 0,
                .sync_kind = @intFromEnum(arxant.SyncHandleKind.none),
                .sync_fd = -1,
            };
            return arxant.at_opaque_fd_frame_notify_consumer_done(&frame, &completion);
        }

        pub fn deinit(self: OpaqueFdGlFrame) void {
            var frame = self.desc;
            arxant.at_opaque_fd_frame_release(&frame);
        }
    };

    pub fn deinit(self: ExportedFrame) void {
        switch (self) {
            .dmabuf => |v| v.deinit(),
            .memory => |v| v.deinit(),
            .opaque_fd_gl => |v| v.deinit(),
        }
    }
};

pub inline fn bufferOptions(self: Arxant) bufferpkg.Options {
    return .{ .alloc = self.alloc };
}

pub const instanceBufferOptions = bufferOptions;
pub const uniformBufferOptions = bufferOptions;
pub const fgBufferOptions = bufferOptions;
pub const bgBufferOptions = bufferOptions;
pub const imageBufferOptions = bufferOptions;
pub const bgImageBufferOptions = bufferOptions;

pub inline fn textureOptions(self: Arxant) Texture.Options {
    return .{ .alloc = self.alloc };
}

pub inline fn samplerOptions(self: Arxant) Sampler.Options {
    _ = self;
    return .{};
}

pub const ImageTextureFormat = enum {
    gray,
    rgba,
    bgra,

    fn toTextureFormat(self: ImageTextureFormat) Texture.Format {
        return switch (self) {
            .gray => .gray,
            .rgba => .rgba,
            .bgra => .bgra,
        };
    }
};

pub inline fn imageTextureOptions(
    self: Arxant,
    format: ImageTextureFormat,
    srgb: bool,
) Texture.Options {
    _ = srgb;
    return .{
        .alloc = self.alloc,
        .format = format.toTextureFormat(),
        .is_image = true,
    };
}

pub fn initAtlasTexture(
    self: *const Arxant,
    atlas: *const font.Atlas,
) Texture.Error!Texture {
    const format: Texture.Format = switch (atlas.format) {
        .grayscale => .gray,
        .bgra => .bgra,
        else => .rgba,
    };
    return try Texture.init(
        .{
            .alloc = self.alloc,
            .format = format,
        },
        atlas.size,
        atlas.size,
        null,
    );
}

pub inline fn beginFrame(
    self: *const Arxant,
    renderer: *Renderer,
    target: *Target,
) !Frame {
    _ = self;
    return try Frame.begin(.{}, renderer, target);
}

pub inline fn beginFrameWithSubmitted(
    self: *const Arxant,
    renderer: *Renderer,
    target: *Target,
    submitted: bool,
) !Frame {
    _ = self;
    return try Frame.begin(.{ .submitted = submitted }, renderer, target);
}

/// Translate Ghostty's prepared frame state into ARXANT uploads + draw batch
/// and submit it to the surface. Returns `true` if submitted, `false` if the
/// surface buffer pool is full (`AT_NOT_READY`).
pub fn submitFrame(self: *Arxant, r: *Renderer, target: *Target) !bool {
    // Downgrade before submitting so an unhealthy presentation signal from GTK
    // does not enqueue one more GPU-only frame that present() would evict.
    if (r.presentationHealth() == .unhealthy) {
        self.downgradeToMemory();
    }

    const screen_w = r.size.screen.width;
    const screen_h = r.size.screen.height;
    if (screen_w != self.last_extent_width or screen_h != self.last_extent_height) {
        self.last_extent_width = screen_w;
        self.last_extent_height = screen_h;
        self.resize_generation +%= 1;
    }

    try self.syncGlyphs(r);
    try self.syncImages(r);
    try self.syncBackgroundImage(r);

    self.bg_rects.clearRetainingCapacity();
    self.text_runs.clearRetainingCapacity();
    self.image_runs.clearRetainingCapacity();

    const cell_w = r.size.cell.width;
    const cell_h = r.size.cell.height;
    const pad_left = r.size.padding.left;
    const pad_top = r.size.padding.top;

    // 1. Background image on layer 0. The submitted batch draws every layer 0
    //    image run before the background rects, so it sits behind the cells.
    if (r.bg_image) |img| switch (img) {
        .ready => |texture| try self.appendBackgroundImage(r, &texture),
        else => {},
    };

    // 2. Full-surface background rect followed by non-transparent cell rects.
    try self.bg_rects.append(self.alloc, .{
        .rect = .{
            .x = 0,
            .y = 0,
            .width = screen_w,
            .height = screen_h,
        },
        .color_rgba = packRgba(r.uniforms.bg_color),
    });

    const rows: usize = r.cells.size.rows;
    const cols: usize = r.cells.size.columns;
    if (r.cells.bg_cells.len >= rows * cols) {
        for (0..rows) |row| {
            for (0..cols) |col| {
                const bg = r.cells.bgCell(@intCast(row), @intCast(col)).*;
                if (bg[3] == 0) continue;
                try self.bg_rects.append(self.alloc, .{
                    .rect = .{
                        .x = @intCast(pad_left + col * cell_w),
                        .y = @intCast(pad_top + row * cell_h),
                        .width = cell_w,
                        .height = cell_h,
                    },
                    .color_rgba = packRgba(bg),
                });
            }
        }
    }

    // 3. Extend edge cell backgrounds into the window padding when configured.
    try self.appendPaddingExtend(r, rows, cols);

    // 4. Text runs from fg_rows (0 .. fg_rows.len), matching cell_text.v.glsl.
    const cursor_pos = r.uniforms.cursor_pos;
    const cursor_wide = r.uniforms.bools.cursor_wide;
    const cursor_color = r.uniforms.cursor_color;

    for (r.cells.fg_rows) |row_list| {
        for (row_list.items) |cell| {
            if (cell.glyph_size[0] == 0 or cell.glyph_size[1] == 0) continue;

            const key: GlyphKey = .{
                .atlas = cell.atlas,
                .x = cell.glyph_pos[0],
                .y = cell.glyph_pos[1],
                .w = cell.glyph_size[0],
                .h = cell.glyph_size[1],
            };
            const glyph_index = self.glyph_cache.get(key) orelse continue;
            const font_id: arxant.ResourceId = switch (cell.atlas) {
                .grayscale => font_id_grayscale,
                .color => font_id_color,
            };

            const is_cursor_pos = cell.grid_pos[1] == cursor_pos[1] and
                (cell.grid_pos[0] == cursor_pos[0] or
                    (cursor_wide and @as(u32, cell.grid_pos[0]) == @as(u32, cursor_pos[0]) + 1));
            // Minimum contrast is applied to the cell color before the cursor
            // color override, matching cell_text.v.glsl.
            var color = cell.color;
            if (r.uniforms.min_contrast > 1.0 and !cell.bools.no_min_contrast) {
                const bg = cellBackground(r, cell.grid_pos) orelse r.uniforms.bg_color;
                color = minimumContrastColor(
                    r.uniforms.min_contrast,
                    color,
                    bg,
                    r.uniforms.bg_color,
                );
            }
            if (!cell.bools.is_cursor_glyph and is_cursor_pos) color = cursor_color;

            const dst_x: i32 = @as(i32, @intCast(pad_left)) +
                @as(i32, cell.grid_pos[0]) * @as(i32, @intCast(cell_w)) +
                @as(i32, cell.bearings[0]);
            const dst_y: i32 = @as(i32, @intCast(pad_top)) +
                @as(i32, cell.grid_pos[1]) * @as(i32, @intCast(cell_h)) +
                @as(i32, @intCast(cell_h)) -
                @as(i32, cell.bearings[1]);

            try self.text_runs.append(self.alloc, .{
                .font_id = font_id,
                .glyph_index = glyph_index,
                .x = dst_x,
                .y = dst_y,
                .color_rgba = packRgba(color),
            });
        }
    }

    // 5. Kitty image placements by layer (below_bg=0, below_text=1, above_text=2)
    //    and overlay placements (layer=3).
    const kitty_items = r.images.kitty_placements.items;
    const bg_end = @min(r.images.kitty_bg_end, kitty_items.len);
    const text_end = @min(@max(bg_end, r.images.kitty_text_end), kitty_items.len);

    try self.appendImageRuns(r, kitty_items[0..bg_end], 0);
    try self.appendImageRuns(r, kitty_items[bg_end..text_end], 1);
    try self.appendImageRuns(r, kitty_items[text_end..], 2);
    if (r.overlay != null) {
        try self.appendImageRuns(r, r.images.overlay_placements.items, 3);
    }

    self.sequence += 1;
    const batch: arxant.DrawBatch = .{
        .sequence = self.sequence,
        .resize_generation = self.resize_generation,
        .clip_rect = .{
            .x = 0,
            .y = 0,
            .width = screen_w,
            .height = screen_h,
        },
        .bg_rect_count = @intCast(self.bg_rects.items.len),
        .bg_rects = if (self.bg_rects.items.len > 0) self.bg_rects.items.ptr else null,
        .text_run_count = @intCast(self.text_runs.items.len),
        .text_runs = if (self.text_runs.items.len > 0) self.text_runs.items.ptr else null,
        .image_run_count = @intCast(self.image_runs.items.len),
        .image_runs = if (self.image_runs.items.len > 0) self.image_runs.items.ptr else null,
        .damage_count = 0,
        .damage_rects = null,
    };

    const res = arxant.at_surface_submit(target.surface, &batch);
    return switch (res) {
        .success => true,
        .not_ready => {
            log.debug("arxant surface pool full (AT_NOT_READY), skipping frame", .{});
            return false;
        },
        else => Device.mapResultError(res),
    };
}

fn syncGlyphs(self: *Arxant, r: *Renderer) !void {
    if (self.last_font_grid != r.font_grid) {
        self.glyph_cache.clearRetainingCapacity();
        self.grayscale_modified = 0;
        self.color_modified = 0;
        self.last_font_grid = r.font_grid;
    }

    const gs_mod = r.font_grid.atlas_grayscale.modified.load(.monotonic);
    const col_mod = r.font_grid.atlas_color.modified.load(.monotonic);

    var needs_upload = false;
    outer: for (r.cells.fg_rows) |row_list| {
        for (row_list.items) |cell| {
            if (cell.glyph_size[0] == 0 or cell.glyph_size[1] == 0) continue;
            const key: GlyphKey = .{
                .atlas = cell.atlas,
                .x = cell.glyph_pos[0],
                .y = cell.glyph_pos[1],
                .w = cell.glyph_size[0],
                .h = cell.glyph_size[1],
            };
            if (!self.glyph_cache.contains(key)) {
                needs_upload = true;
                break :outer;
            }
        }
    }

    if (!needs_upload) {
        self.grayscale_modified = gs_mod;
        self.color_modified = col_mod;
        return;
    }

    self.pending_gs_keys.clearRetainingCapacity();
    self.pending_col_keys.clearRetainingCapacity();
    self.pending_gs_uploads.clearRetainingCapacity();
    self.pending_col_uploads.clearRetainingCapacity();
    self.glyph_pixel_staging.clearRetainingCapacity();

    errdefer {
        for (self.pending_gs_keys.items) |item| {
            _ = self.glyph_cache.remove(item.key);
        }
        for (self.pending_col_keys.items) |item| {
            _ = self.glyph_cache.remove(item.key);
        }
    }

    {
        r.font_grid.lock.lockSharedUncancelable(global.io());
        defer r.font_grid.lock.unlockShared(global.io());

        self.grayscale_modified = r.font_grid.atlas_grayscale.modified.load(.monotonic);
        self.color_modified = r.font_grid.atlas_color.modified.load(.monotonic);

        for (r.cells.fg_rows) |row_list| {
            for (row_list.items) |cell| {
                if (cell.glyph_size[0] == 0 or cell.glyph_size[1] == 0) continue;

                const key: GlyphKey = .{
                    .atlas = cell.atlas,
                    .x = cell.glyph_pos[0],
                    .y = cell.glyph_pos[1],
                    .w = cell.glyph_size[0],
                    .h = cell.glyph_size[1],
                };
                const gop = try self.glyph_cache.getOrPut(self.alloc, key);
                if (gop.found_existing) continue;

                const glyph_index = self.device.nextGlyphIndex();
                gop.value_ptr.* = glyph_index;

                const atlas: *const font.Atlas = switch (key.atlas) {
                    .grayscale => &r.font_grid.atlas_grayscale,
                    .color => &r.font_grid.atlas_color,
                };

                if (key.x + key.w > atlas.size or key.y + key.h > atlas.size) {
                    _ = self.glyph_cache.remove(key);
                    continue;
                }

                const data_offset = self.glyph_pixel_staging.items.len;
                switch (key.atlas) {
                    .grayscale => {
                        const total_len: usize = @as(usize, key.w) * @as(usize, key.h);
                        try self.glyph_pixel_staging.ensureUnusedCapacity(self.alloc, total_len);
                        for (0..key.h) |row_idx| {
                            const src_off = (@as(usize, key.y) + row_idx) * @as(usize, atlas.size) + @as(usize, key.x);
                            self.glyph_pixel_staging.appendSliceAssumeCapacity(
                                atlas.data[src_off .. src_off + key.w],
                            );
                        }
                        try self.pending_gs_keys.append(self.alloc, .{
                            .key = key,
                            .glyph_index = glyph_index,
                            .bearing_x = @intCast(cell.bearings[0]),
                            .bearing_y = @intCast(cell.bearings[1]),
                            .data_offset = data_offset,
                            .data_len = total_len,
                        });
                    },
                    .color => {
                        const row_bytes: usize = @as(usize, key.w) * 4;
                        const total_len: usize = row_bytes * @as(usize, key.h);
                        try self.glyph_pixel_staging.ensureUnusedCapacity(self.alloc, total_len);
                        for (0..key.h) |row_idx| {
                            const src_off = ((@as(usize, key.y) + row_idx) * @as(usize, atlas.size) + @as(usize, key.x)) * 4;
                            var col_idx: usize = 0;
                            while (col_idx < key.w) : (col_idx += 1) {
                                const px_off = src_off + col_idx * 4;
                                // Swizzle BGRA -> RGBA8 for AT_GLYPH_FORMAT_COLOR_RGBA8.
                                self.glyph_pixel_staging.appendSliceAssumeCapacity(&.{
                                    atlas.data[px_off + 2],
                                    atlas.data[px_off + 1],
                                    atlas.data[px_off],
                                    atlas.data[px_off + 3],
                                });
                            }
                        }
                        try self.pending_col_keys.append(self.alloc, .{
                            .key = key,
                            .glyph_index = glyph_index,
                            .bearing_x = @intCast(cell.bearings[0]),
                            .bearing_y = @intCast(cell.bearings[1]),
                            .data_offset = data_offset,
                            .data_len = total_len,
                        });
                    },
                }
            }
        }
    }

    if (self.pending_gs_keys.items.len > 0) {
        try self.pending_gs_uploads.ensureTotalCapacity(self.alloc, self.pending_gs_keys.items.len);
        for (self.pending_gs_keys.items) |item| {
            self.pending_gs_uploads.appendAssumeCapacity(.{
                .glyph_index = item.glyph_index,
                .width = item.key.w,
                .height = item.key.h,
                .bearing_x = item.bearing_x,
                .bearing_y = item.bearing_y,
                .format = @backingInt(arxant.GlyphFormat.monochrome_mask),
                .data = if (item.data_len > 0)
                    self.glyph_pixel_staging.items.ptr + item.data_offset
                else
                    null,
                .data_len = item.data_len,
            });
        }
        const batch: arxant.GlyphBatch = .{
            .font_id = font_id_grayscale,
            .glyph_count = @intCast(self.pending_gs_uploads.items.len),
            .glyphs = self.pending_gs_uploads.items.ptr,
        };
        const res = arxant.at_renderer_upload_glyphs(self.renderer.?, &batch);
        if (res != .success) return Device.mapResultError(res);
    }

    if (self.pending_col_keys.items.len > 0) {
        try self.pending_col_uploads.ensureTotalCapacity(self.alloc, self.pending_col_keys.items.len);
        for (self.pending_col_keys.items) |item| {
            self.pending_col_uploads.appendAssumeCapacity(.{
                .glyph_index = item.glyph_index,
                .width = item.key.w,
                .height = item.key.h,
                .bearing_x = item.bearing_x,
                .bearing_y = item.bearing_y,
                .format = @backingInt(arxant.GlyphFormat.color_rgba8),
                .data = if (item.data_len > 0)
                    self.glyph_pixel_staging.items.ptr + item.data_offset
                else
                    null,
                .data_len = item.data_len,
            });
        }
        const batch: arxant.GlyphBatch = .{
            .font_id = font_id_color,
            .glyph_count = @intCast(self.pending_col_uploads.items.len),
            .glyphs = self.pending_col_uploads.items.ptr,
        };
        const res = arxant.at_renderer_upload_glyphs(self.renderer.?, &batch);
        if (res != .success) return Device.mapResultError(res);
    }
}

fn syncImages(self: *Arxant, r: *Renderer) !void {
    _ = r.images.upload(r.alloc, &r.api);

    // Retire any previously uploaded images that were removed from r.images.
    self.retired_image_ids.clearRetainingCapacity();
    {
        var tracked_it = self.uploaded_image_generations.keyIterator();
        while (tracked_it.next()) |id_ptr| {
            if (!r.images.images.contains(id_ptr.*)) {
                try self.retired_image_ids.append(self.alloc, id_ptr.*);
            }
        }
    }
    for (self.retired_image_ids.items) |id| {
        _ = arxant.at_renderer_retire_resource(self.renderer.?, self.imageResourceId(id));
        _ = self.uploaded_image_generations.remove(id);
    }

    // Upload newly ready or replaced images whose generation changed.
    var it = r.images.images.iterator();
    while (it.next()) |kv| {
        const id = kv.key_ptr.*;
        const entry = kv.value_ptr;
        if (self.uploaded_image_generations.get(id)) |uploaded_gen| {
            if (uploaded_gen == entry.generation) continue;
        }

        const tex_ptr: *Texture = switch (entry.image) {
            .ready => |*t| t,
            .unload_ready => |*t| t,
            else => continue,
        };

        const px = tex_ptr.pixels orelse continue;
        if (tex_ptr.width == 0 or tex_ptr.height == 0) continue;

        const upload: arxant.ImageUpload = .{
            .image_id = self.imageResourceId(id),
            .revision = @truncate(entry.generation),
            .width = @intCast(tex_ptr.width),
            .height = @intCast(tex_ptr.height),
            .stride = @intCast(tex_ptr.width * 4),
            .format = @backingInt(arxant.PixelFormat.rgba8),
            .data = px.ptr,
            .data_len = px.len,
        };
        const res = arxant.at_renderer_upload_image(self.renderer.?, &upload);
        if (res != .success) {
            log.warn("at_renderer_upload_image failed: {s}", .{arxant.at_result_string(res)});
            continue;
        }

        try self.uploaded_image_generations.put(self.alloc, id, entry.generation);
        tex_ptr.releasePixels();
    }
}

fn appendImageRuns(
    self: *Arxant,
    r: *const Renderer,
    placements: []const imagepkg.Placement,
    layer: u32,
) !void {
    const pad_left: i32 = @intCast(r.size.padding.left);
    const pad_top: i32 = @intCast(r.size.padding.top);
    const cell_w: i32 = @intCast(r.size.cell.width);
    const cell_h: i32 = @intCast(r.size.cell.height);

    for (placements) |p| {
        const img_entry = r.images.images.get(p.image_id) orelse continue;
        switch (img_entry.image) {
            .ready, .unload_ready => {},
            else => continue,
        }

        const dst_x: i32 = pad_left + p.x * cell_w + @as(i32, @intCast(p.cell_offset_x));
        const dst_y: i32 = pad_top + p.y * cell_h + @as(i32, @intCast(p.cell_offset_y));

        try self.image_runs.append(self.alloc, .{
            .image_id = self.imageResourceId(p.image_id),
            .src_rect = .{
                .x = @intCast(p.source_x),
                .y = @intCast(p.source_y),
                .width = p.source_width,
                .height = p.source_height,
            },
            .dst_rect = .{
                .x = dst_x,
                .y = dst_y,
                .width = p.width,
                .height = p.height,
            },
            .layer = layer,
        });
    }
}

/// Bits 32..39 of a resource id hold the resource kind and bits 0..31 its
/// per-surface id; the surface id starts at bit 40. Every surface therefore owns
/// its own resource namespace and kinds cannot collide with Kitty image ids.
const resource_kind_shift: u6 = 32;
const resource_surface_shift: u6 = 40;

const resource_kind_kitty: u64 = 0;
const resource_kind_overlay: u64 = 1;
const resource_kind_bg_image: u64 = 2;

fn resourceId(self: *const Arxant, kind: u64, id: u64) arxant.ResourceId {
    return (self.surface_id << resource_surface_shift) |
        (kind << resource_kind_shift) |
        id;
}

fn imageResourceId(self: *const Arxant, id: imagepkg.Id) arxant.ResourceId {
    return switch (id) {
        .kitty => |kitty_id| self.resourceId(resource_kind_kitty, kitty_id),
        .overlay => self.resourceId(resource_kind_overlay, 1),
    };
}

fn bgImageResourceId(self: *const Arxant) arxant.ResourceId {
    return self.resourceId(resource_kind_bg_image, 1);
}

/// Upload the configured background image so the submitted image run can
/// reference it. `ImageRun` carries no opacity, so a configured opacity is
/// premultiplied into the uploaded pixels.
fn syncBackgroundImage(self: *Arxant, r: *Renderer) !void {
    const img = if (r.bg_image) |*bg| bg else {
        self.retireBackgroundImage();
        return;
    };

    if (img.isUnloading()) {
        // `uploadBackgroundImage` in generic.zig never runs on the ARXANT path
        // because `submitFrame` replaces the draw pipeline, so finish the
        // unload here.
        img.deinit(self.alloc);
        r.bg_image = null;
        self.retireBackgroundImage();
        return;
    }

    if (img.isPending()) try img.upload(self.alloc, &r.api);

    // Only a `.ready` texture is drawn; see the switch in submitFrame.
    const texture: *Texture = switch (img.*) {
        .ready => |*t| t,
        else => return,
    };

    // Pixels are released after a successful upload, so their presence is the
    // "needs upload" signal. A texture without them is already resident.
    const pixels = texture.pixels orelse return;
    if (texture.width == 0 or texture.height == 0) return;

    const opacity = @max(0.0, @min(1.0, r.bg_image_buffer.opacity));

    // The staged pixels are premultiplied, so scaling every channel by the same
    // factor keeps the premultiplication valid.
    var staging: ?[]u8 = null;
    defer if (staging) |buffer| self.alloc.free(buffer);

    var data: []const u8 = pixels;
    if (opacity < 1.0) {
        const scaled = try self.alloc.alloc(u8, pixels.len);
        staging = scaled;

        const amount: u8 = @intFromFloat(@round(opacity * 255.0));
        for (scaled, pixels) |*dst, src| dst.* = mulDiv255(src, amount);
        data = scaled;
    }

    self.bg_image_revision +%= 1;
    const upload: arxant.ImageUpload = .{
        .image_id = self.bgImageResourceId(),
        .revision = self.bg_image_revision,
        .width = @intCast(texture.width),
        .height = @intCast(texture.height),
        .stride = @intCast(texture.width * 4),
        .format = @backingInt(arxant.PixelFormat.rgba8),
        .data = data.ptr,
        .data_len = data.len,
    };
    const res = arxant.at_renderer_upload_image(self.renderer.?, &upload);
    if (res != .success) {
        log.warn("at_renderer_upload_image (background) failed: {s}", .{
            arxant.at_result_string(res),
        });
        return;
    }

    self.bg_image_uploaded = true;
    texture.releasePixels();
}

/// Release the uploaded background image resource, if any.
fn retireBackgroundImage(self: *Arxant) void {
    if (!self.bg_image_uploaded) return;
    self.bg_image_uploaded = false;

    const renderer_ptr = self.renderer orelse return;
    _ = arxant.at_renderer_retire_resource(renderer_ptr, self.bgImageResourceId());
}

/// Emit the background image placement on layer 0.
///
/// `ImageRun` has no fit, position or repeat flags, so those are resolved into a
/// source crop and a destination rect over the screen.
fn appendBackgroundImage(
    self: *Arxant,
    r: *const Renderer,
    texture: *const Texture,
) !void {
    if (texture.width == 0 or texture.height == 0) return;

    const screen: [2]f32 = .{
        @floatFromInt(r.size.screen.width),
        @floatFromInt(r.size.screen.height),
    };
    if (screen[0] <= 0.0 or screen[1] <= 0.0) return;

    const tex_size: [2]f32 = .{
        @floatFromInt(texture.width),
        @floatFromInt(texture.height),
    };
    const info = r.bg_image_buffer.info;

    const dest = bgImageDestRect(screen, tex_size, info) orelse return;
    if (info.repeat) {
        try self.appendBackgroundImageTiles(screen, tex_size, dest);
    } else {
        try self.appendBackgroundImagePlacement(screen, tex_size, dest);
    }
}

/// A rectangle in pixel space.
const FloatRect = struct {
    x: f32,
    y: f32,
    width: f32,
    height: f32,
};

/// Destination rect of the background image, following the
/// `background-image-fit` and `background-image-position` rules in
/// bg_image.v.glsl. Null when the image would be empty.
fn bgImageDestRect(
    screen: [2]f32,
    texture: [2]f32,
    info: shaders.BgImage.Info,
) ?FloatRect {
    var size: [2]f32 = texture;
    switch (info.fit) {
        .contain => {
            const scale = @min(screen[0] / texture[0], screen[1] / texture[1]);
            size = .{ texture[0] * scale, texture[1] * scale };
        },
        .cover => {
            const scale = @max(screen[0] / texture[0], screen[1] / texture[1]);
            size = .{ texture[0] * scale, texture[1] * scale };
        },
        .stretch => size = screen,
        .none => {},
    }
    if (size[0] <= 0.0 or size[1] <= 0.0) return null;

    const mid_x = (screen[0] - size[0]) / 2.0;
    const mid_y = (screen[1] - size[1]) / 2.0;
    const end_x = screen[0] - size[0];
    const end_y = screen[1] - size[1];

    var origin: [2]f32 = .{ 0.0, 0.0 };
    switch (info.position) {
        .tl => {},
        .tc => origin[0] = mid_x,
        .tr => origin[0] = end_x,
        .ml => origin[1] = mid_y,
        .mc => origin = .{ mid_x, mid_y },
        .mr => origin = .{ end_x, mid_y },
        .bl => origin[1] = end_y,
        .bc => origin = .{ mid_x, end_y },
        .br => origin = .{ end_x, end_y },
    }

    return .{
        .x = origin[0],
        .y = origin[1],
        .width = size[0],
        .height = size[1],
    };
}

/// Clip a placement to the screen and map the visible part back onto the source
/// image. Null when the placement is entirely off-screen.
fn bgImagePlacement(
    screen: [2]f32,
    texture: [2]f32,
    dest: FloatRect,
) ?struct { src: FloatRect, dst: FloatRect } {
    if (dest.width <= 0.0 or dest.height <= 0.0) return null;

    const x0 = @max(dest.x, 0.0);
    const y0 = @max(dest.y, 0.0);
    const x1 = @min(dest.x + dest.width, screen[0]);
    const y1 = @min(dest.y + dest.height, screen[1]);
    if (x1 <= x0 or y1 <= y0) return null;

    // Map the visible destination rect back onto the source image.
    const scale_x = texture[0] / dest.width;
    const scale_y = texture[1] / dest.height;

    return .{
        .src = .{
            .x = (x0 - dest.x) * scale_x,
            .y = (y0 - dest.y) * scale_y,
            .width = (x1 - x0) * scale_x,
            .height = (y1 - y0) * scale_y,
        },
        .dst = .{
            .x = x0,
            .y = y0,
            .width = x1 - x0,
            .height = y1 - y0,
        },
    };
}

/// Repeat the scaled background image across the screen, starting with the
/// partial tile that covers the screen origin.
fn appendBackgroundImageTiles(
    self: *Arxant,
    screen: [2]f32,
    texture: [2]f32,
    dest: FloatRect,
) !void {
    if (!(dest.width > 0.0) or !(dest.height > 0.0)) return;

    const start_x = @mod(dest.x, dest.width) - dest.width;
    const start_y = @mod(dest.y, dest.height) - dest.height;

    const columns: usize = @intFromFloat(@ceil((screen[0] - start_x) / dest.width));
    const rows: usize = @intFromFloat(@ceil((screen[1] - start_y) / dest.height));
    if (columns * rows > max_bg_image_tiles) {
        // Too many tiles to submit individually: cover the screen with a single
        // copy so the wallpaper is still complete.
        return self.appendBackgroundImagePlacement(screen, texture, .{
            .x = 0.0,
            .y = 0.0,
            .width = screen[0],
            .height = screen[1],
        });
    }

    var row: usize = 0;
    while (row < rows) : (row += 1) {
        const y = start_y + @as(f32, @floatFromInt(row)) * dest.height;

        var col: usize = 0;
        while (col < columns) : (col += 1) {
            const x = start_x + @as(f32, @floatFromInt(col)) * dest.width;
            try self.appendBackgroundImagePlacement(screen, texture, .{
                .x = x,
                .y = y,
                .width = dest.width,
                .height = dest.height,
            });
        }
    }
}

/// Append one clipped background image placement on layer 0.
fn appendBackgroundImagePlacement(
    self: *Arxant,
    screen: [2]f32,
    texture: [2]f32,
    dest: FloatRect,
) !void {
    const placement = bgImagePlacement(screen, texture, dest) orelse return;

    try self.image_runs.append(self.alloc, .{
        .image_id = self.bgImageResourceId(),
        .src_rect = floatRect(
            placement.src.x,
            placement.src.y,
            placement.src.width,
            placement.src.height,
        ),
        .dst_rect = floatRect(
            placement.dst.x,
            placement.dst.y,
            placement.dst.width,
            placement.dst.height,
        ),
        .layer = 0,
    });
}

/// Extend edge cell backgrounds into the window padding, mirroring the clamps
/// the cell_bg shader applies for `uniforms.padding_extend`.
fn appendPaddingExtend(
    self: *Arxant,
    r: *Renderer,
    rows: usize,
    cols: usize,
) !void {
    const extend = r.uniforms.padding_extend;
    if (!extend.left and !extend.right and !extend.up and !extend.down) return;
    if (rows == 0 or cols == 0) return;
    if (r.cells.bg_cells.len < rows * cols) return;

    const cell_w = r.size.cell.width;
    const cell_h = r.size.cell.height;
    const pad = r.size.padding;
    if (cell_w == 0 or cell_h == 0) return;

    const grid_w = cols * cell_w;
    const grid_h = rows * cell_h;

    if (extend.left and pad.left > 0) {
        for (0..rows) |row| {
            const bg = r.cells.bgCell(row, 0).*;
            if (bg[3] == 0) continue;

            try self.bg_rects.append(self.alloc, .{
                .rect = .{
                    .x = 0,
                    .y = @intCast(pad.top + row * cell_h),
                    .width = pad.left,
                    .height = cell_h,
                },
                .color_rgba = packRgba(bg),
            });
        }
    }

    if (extend.right and pad.right > 0) {
        for (0..rows) |row| {
            const bg = r.cells.bgCell(row, cols - 1).*;
            if (bg[3] == 0) continue;

            try self.bg_rects.append(self.alloc, .{
                .rect = .{
                    .x = @intCast(pad.left + grid_w),
                    .y = @intCast(pad.top + row * cell_h),
                    .width = pad.right,
                    .height = cell_h,
                },
                .color_rgba = packRgba(bg),
            });
        }
    }

    if (extend.up and pad.top > 0) {
        for (0..cols) |col| {
            const bg = r.cells.bgCell(0, col).*;
            if (bg[3] == 0) continue;

            try self.bg_rects.append(self.alloc, .{
                .rect = .{
                    .x = @intCast(pad.left + col * cell_w),
                    .y = 0,
                    .width = cell_w,
                    .height = pad.top,
                },
                .color_rgba = packRgba(bg),
            });
        }
    }

    if (extend.down and pad.bottom > 0) {
        for (0..cols) |col| {
            const bg = r.cells.bgCell(rows - 1, col).*;
            if (bg[3] == 0) continue;

            try self.bg_rects.append(self.alloc, .{
                .rect = .{
                    .x = @intCast(pad.left + col * cell_w),
                    .y = @intCast(pad.top + grid_h),
                    .width = cell_w,
                    .height = pad.bottom,
                },
                .color_rgba = packRgba(bg),
            });
        }
    }
}

/// Cell background color for a grid position, when the cell store covers it.
fn cellBackground(r: *Renderer, grid_pos: [2]u16) ?[4]u8 {
    const rows: usize = r.cells.size.rows;
    const cols: usize = r.cells.size.columns;
    const col: usize = grid_pos[0];
    const row: usize = grid_pos[1];

    if (row >= rows or col >= cols) return null;
    if (r.cells.bg_cells.len < rows * cols) return null;

    return r.cells.bgCell(row, col).*;
}

/// Adjust a glyph color to meet the configured minimum contrast ratio.
///
/// Mirrors `contrasted_color` in common.glsl: the color is kept when it already
/// meets the ratio, otherwise it becomes whichever of white or black contrasts
/// more with the composed background.
fn minimumContrastColor(
    min_ratio: f32,
    fg: [4]u8,
    cell_bg: [4]u8,
    global_bg: [4]u8,
) [4]u8 {
    // The cell background is composited over the window background, exactly as
    // the cell_text vertex shader does it for the contrast calculation.
    const bg_alpha = @as(f32, @floatFromInt(cell_bg[3])) / 255.0;
    const cell = premultipliedLinear(cell_bg);
    const window = premultipliedLinear(global_bg);
    const bg: [3]f32 = .{
        cell[0] + window[0] * (1.0 - bg_alpha),
        cell[1] + window[1] * (1.0 - bg_alpha),
        cell[2] + window[2] * (1.0 - bg_alpha),
    };

    const bg_luminance = luminance(bg);
    if (contrastRatio(luminance(premultipliedLinear(fg)), bg_luminance) >= min_ratio) {
        return fg;
    }

    const white_luminance = luminance(.{ 1.0, 1.0, 1.0 });
    const black_luminance = luminance(.{ 0.0, 0.0, 0.0 });
    if (contrastRatio(white_luminance, bg_luminance) >
        contrastRatio(black_luminance, bg_luminance))
    {
        return .{ 255, 255, 255, 255 };
    }

    return .{ 0, 0, 0, 255 };
}

/// WCAG relative luminance of a linear RGB triple, matching common.glsl.
fn luminance(rgb: [3]f32) f32 {
    return 0.2126 * rgb[0] + 0.7152 * rgb[1] + 0.0722 * rgb[2];
}

/// WCAG 2.0 contrast ratio between two relative luminances.
fn contrastRatio(a: f32, b: f32) f32 {
    const la = a + 0.05;
    const lb = b + 0.05;
    return @max(la, lb) / @min(la, lb);
}

/// sRGB channel to linear RGB, matching `linearize` in common.glsl.
fn srgbToLinear(channel: u8) f32 {
    const v = @as(f32, @floatFromInt(channel)) / 255.0;
    return if (v <= 0.04045)
        v / 12.92
    else
        std.math.pow(f32, (v + 0.055) / 1.055, 2.4);
}

/// Premultiplied linear RGB of an sRGB color, matching `load_color(_, true)`.
fn premultipliedLinear(color: [4]u8) [3]f32 {
    const alpha = @as(f32, @floatFromInt(color[3])) / 255.0;
    return .{
        srgbToLinear(color[0]) * alpha,
        srgbToLinear(color[1]) * alpha,
        srgbToLinear(color[2]) * alpha,
    };
}

/// Convert a float rect to the integer rect the C ABI takes.
fn floatRect(x: f32, y: f32, width: f32, height: f32) arxant.Rect {
    return .{
        .x = @intFromFloat(@round(x)),
        .y = @intFromFloat(@round(y)),
        .width = @intFromFloat(@max(@round(width), 0.0)),
        .height = @intFromFloat(@max(@round(height), 0.0)),
    };
}

inline fn mulDiv255(c: u8, a: u8) u8 {
    return @intCast((@as(u16, c) * @as(u16, a) + 127) / 255);
}

inline fn packRgba(c: [4]u8) u32 {
    return @bitCast(c);
}
