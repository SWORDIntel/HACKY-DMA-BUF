// SPDX-License-Identifier: LicenseRef-SRSL-1.1

//! Zig bindings for the ARXANT Terminal offscreen renderer C ABI.

pub const AT_RENDERER_ABI_VERSION: u32 = 1;
pub const AT_RENDERER_REQUIRE_VULKAN: u32 = 1;
pub const AT_RENDERER_FLAG_ENABLE_OPAQUE_FD_GL: u32 = 1 << 1;
pub const AT_RENDERER_FLAG_NO_BACKEND_FALLBACK: u32 = 1 << 2;
pub const AT_RENDERER_FLAG_NO_TRANSPORT_FALLBACK: u32 = 1 << 3;

pub const AT_SURFACE_FLAG_MAILBOX_COALESCE: u32 = 1 << 0;
pub const AT_SURFACE_FLAG_OPAQUE_FD_GL: u32 = 1 << 1;

pub const AT_DEFAULT_MAX_BUFFER_POOL: u32 = 3;
pub const AT_MAX_FRAME_BYTES: u32 = 64 * 1024 * 1024;
pub const AT_QUEUE_FAMILY_EXTERNAL: u32 = ~@as(u32, 1);
pub const AT_VK_FORMAT_R8G8B8A8_UNORM: u32 = 37;
pub const AT_VK_FORMAT_B8G8R8A8_UNORM: u32 = 44;
pub const AT_VK_IMAGE_LAYOUT_GENERAL: u32 = 1;
pub const AT_GL_RGBA8: u32 = 0x8058;
pub const AT_GL_BGRA8_EXT: u32 = 0x93A1;

pub const Result = enum(c_uint) {
    success = 0,
    not_ready = 1,
    invalid_argument = 2,
    unsupported = 3,
    out_of_memory = 4,
    device_lost = 5,
};

pub const FrameKind = enum(c_uint) {
    invalid = 0,
    dmabuf = 1,
    memory = 2,
    opaque_fd_gl = 3,
};

pub const RouteMode = enum(c_uint) {
    auto = 0,
    vulkan = 1,
    opengl = 2,
};

pub const ContentBackend = enum(c_uint) {
    auto = 0,
    vulkan = 1,
    opengl = 2,
};

pub const TransportKind = enum(c_uint) {
    auto = 0,
    dmabuf = 1,
    opaque_fd_gl = 2,
    memory = 3,
};

pub const GtkRendererKind = enum(c_uint) {
    auto = 0,
    ngl = 1,
    gl = 2,
    vulkan = 3,
    cairo = 4,
};

pub const CapabilityRejectReason = enum(c_uint) {
    none = 0,
    invalid_argument = 1,
    vulkan_unavailable = 2,
    missing_extension = 3,
    missing_entrypoint = 4,
    uuid_mismatch = 5,
    unverifiable_identity = 6,
    unsupported_format_usage = 7,
    unsupported_tiling = 8,
    dedicated_constraint = 9,
    semaphore_unsupported = 10,
    gl_extension_missing = 11,
    device_lost = 12,
    policy_disallowed = 13,
    quarantine_halted = 14,
};

pub const SyncHandleKind = enum(c_uint) {
    none = 0,
    opaque_binary_semaphore_fd = 1,
    sync_file_fd = 2,
};

pub const ImageTiling = enum(c_uint) {
    optimal = 0,
    linear = 1,
};

pub const SlotState = enum(c_uint) {
    free = 0,
    vk_recording = 1,
    vk_submitted = 2,
    producer_ready = 3,
    exported = 4,
    gl_wait_queued = 5,
    gdk_leased = 6,
    consumer_retiring = 7,
    vk_reacquired = 8,
    quarantined = 9,
};

pub const PixelFormat = enum(c_uint) {
    unknown = 0,
    bgra8 = 1,
    rgba8 = 2,
};

pub const AlphaMode = enum(c_uint) {
    unknown = 0,
    premultiplied = 1,
    @"opaque" = 2,
};

pub const Orientation = enum(c_uint) {
    top_left = 1,
    bottom_left = 2,
};

pub const ColorSpace = enum(c_uint) {
    srgb = 1,
    linear = 2,
};

pub const GlyphFormat = enum(c_uint) {
    monochrome_mask = 1,
    color_rgba8 = 2,
};

pub const ResourceId = u64;

pub const Renderer = opaque {};
pub const Surface = opaque {};

pub const Extent = extern struct {
    width: u32,
    height: u32,
};

pub const Rect = extern struct {
    x: i32,
    y: i32,
    width: u32,
    height: u32,
};

pub const RendererDesc = extern struct {
    abi_version: u32 = AT_RENDERER_ABI_VERSION,
    struct_size: u32 = @sizeOf(RendererDesc),
    flags: u32 = 0,
    _reserved: u32 = 0,
    preferred_device: ?[*:0]const u8 = null,
};

pub const SurfaceDesc = extern struct {
    abi_version: u32 = AT_RENDERER_ABI_VERSION,
    struct_size: u32 = @sizeOf(SurfaceDesc),
    surface_id: u64,
    initial_extent: Extent,
    scale_factor: f64,
    max_buffer_count: u32 = 3,
    flags: u32 = 0,
};

pub const GlyphUpload = extern struct {
    glyph_index: u32,
    width: u32,
    height: u32,
    bearing_x: i32,
    bearing_y: i32,
    format: u32,
    _reserved: u32 = 0,
    data: ?[*]const u8,
    data_len: usize,
};

pub const GlyphBatch = extern struct {
    abi_version: u32 = AT_RENDERER_ABI_VERSION,
    struct_size: u32 = @sizeOf(GlyphBatch),
    font_id: ResourceId,
    glyph_count: u32,
    _reserved: u32 = 0,
    glyphs: ?[*]const GlyphUpload,
};

pub const ImageUpload = extern struct {
    abi_version: u32 = AT_RENDERER_ABI_VERSION,
    struct_size: u32 = @sizeOf(ImageUpload),
    image_id: ResourceId,
    revision: u32,
    width: u32,
    height: u32,
    stride: u32,
    format: u32,
    _reserved: u32 = 0,
    data: ?[*]const u8,
    data_len: usize,
};

pub const BgRect = extern struct {
    rect: Rect,
    color_rgba: u32,
};

pub const TextRun = extern struct {
    font_id: ResourceId,
    glyph_index: u32,
    x: i32,
    y: i32,
    color_rgba: u32,
    _reserved: u32 = 0,
};

pub const ImageRun = extern struct {
    image_id: ResourceId,
    src_rect: Rect,
    dst_rect: Rect,
    layer: u32,
    _reserved: u32 = 0,
};

pub const DrawBatch = extern struct {
    abi_version: u32 = AT_RENDERER_ABI_VERSION,
    struct_size: u32 = @sizeOf(DrawBatch),
    sequence: u64,
    resize_generation: u64,
    clip_rect: Rect,
    bg_rect_count: u32,
    bg_rects: ?[*]const BgRect,
    text_run_count: u32,
    text_runs: ?[*]const TextRun,
    image_run_count: u32,
    image_runs: ?[*]const ImageRun,
    damage_count: u32,
    damage_rects: ?[*]const Rect,
};

pub const DmabufPlane = extern struct {
    fd: c_int,
    offset: u32,
    stride: u32,
    _reserved: u32 = 0,
};

pub const ExportedFrame = extern struct {
    abi_version: u32,
    struct_size: u32,
    surface_id: u64,
    sequence: u64,
    resize_generation: u64,
    extent: Extent,
    scale_factor: f64,
    kind: u32,
    format: u32,
    alpha_mode: u32,
    orientation: u32,
    color_space: u32,
    fourcc: u32,
    modifier: u64,
    num_planes: u32,
    planes: [4]DmabufPlane,
    memory_pixels: ?*const anyopaque,
    memory_stride: u32,
    memory_size: usize,
    user_data: ?*anyopaque,
    release: ?*const fn (?*anyopaque) callconv(.c) void,
    damage_count: u32,
    damage_rects: ?[*]const Rect,
    _internal_handle: ?*anyopaque,
};

pub const RoutePolicy = extern struct {
    abi_version: u32 = AT_RENDERER_ABI_VERSION,
    struct_size: u32 = @sizeOf(RoutePolicy),
    mode: u32 = @intFromEnum(RouteMode.auto),
    content_backend: u32 = @intFromEnum(ContentBackend.auto),
    preferred_transport: u32 = @intFromEnum(TransportKind.auto),
    gtk_renderer: u32 = @intFromEnum(GtkRendererKind.auto),
    strict_no_backend_fallback: u32 = 0,
    strict_no_transport_fallback: u32 = 0,
};

pub const GlContextProbe = extern struct {
    abi_version: u32 = AT_RENDERER_ABI_VERSION,
    struct_size: u32 = @sizeOf(GlContextProbe),
    gl_api_major: u32 = 0,
    gl_api_minor: u32 = 0,
    has_gl_ext_memory_object_fd: u32 = 0,
    has_gl_ext_semaphore_fd: u32 = 0,
    context_generation: u64 = 0,
    share_group_generation: u64 = 0,
    num_device_uuids: u32 = 0,
    _reserved: u32 = 0,
    device_uuids: [4][16]u8 = @splat(@splat(0)),
};

pub const RendererCapabilities = extern struct {
    abi_version: u32 = AT_RENDERER_ABI_VERSION,
    struct_size: u32 = @sizeOf(RendererCapabilities),
    vulkan_available: u32 = 0,
    opaque_fd_gl_supported: u32 = 0,
    dmabuf_supported: u32 = 0,
    memory_fallback_supported: u32 = 0,
    has_ext_memory_fd: u32 = 0,
    has_ext_semaphore_fd: u32 = 0,
    has_get_physical_device_properties2: u32 = 0,
    has_dedicated_allocation: u32 = 0,
    has_bidirectional_binary_semaphore: u32 = 0,
    requires_dedicated_allocation: u32 = 0,
    format_supported: u32 = 0,
    gl_internal_format: u32 = 0,
    image_tiling: u32 = 0,
    image_usage_flags: u32 = 0,
    reject_reason: u32 = @intFromEnum(CapabilityRejectReason.none),
    selected_content_backend: u32 = @intFromEnum(ContentBackend.auto),
    selected_transport: u32 = @intFromEnum(TransportKind.auto),
    selected_gtk_renderer: u32 = @intFromEnum(GtkRendererKind.auto),
    gl_uuid_matched: u32 = 0,
    max_surface_slots: u32 = 0,
    max_open_fds: u32 = 0,
    max_quarantined_batches: u32 = 0,
    device_local_budget_bytes: u64 = 0,
    host_staging_budget_bytes: u64 = 0,
    vulkan_device_uuid: [16]u8 = @splat(0),
    reject_detail: [128]u8 = @splat(0),
};

pub const OpaqueFdGlDesc = extern struct {
    abi_version: u32 = AT_RENDERER_ABI_VERSION,
    struct_size: u32 = @sizeOf(OpaqueFdGlDesc),
    surface_id: u64 = 0,
    sequence: u64 = 0,
    resize_generation: u64 = 0,
    allocation_generation: u64 = 0,
    import_generation: u64 = 0,
    lease_id: u64 = 0,
    extent: Extent = .{ .width = 0, .height = 0 },
    scale_factor: f64 = 1.0,
    kind: u32 = @intFromEnum(FrameKind.invalid),
    slot_index: u32 = 0,
    pixel_format: u32 = @intFromEnum(PixelFormat.unknown),
    vulkan_format: u32 = 0,
    gl_internal_format: u32 = 0,
    tiling: u32 = @intFromEnum(ImageTiling.optimal),
    samples: u32 = 1,
    mip_levels: u32 = 1,
    alpha_mode: u32 = @intFromEnum(AlphaMode.unknown),
    color_space: u32 = @intFromEnum(ColorSpace.srgb),
    orientation: u32 = @intFromEnum(Orientation.top_left),
    dedicated_allocation: u32 = 0,
    device_uuid: [16]u8 = @splat(0),
    allocation_size: u64 = 0,
    binding_offset: u64 = 0,
    memory_fd: c_int = -1,
    producer_sync_kind: u32 = @intFromEnum(SyncHandleKind.none),
    producer_sync_fd: c_int = -1,
    consumer_sync_kind: u32 = @intFromEnum(SyncHandleKind.none),
    consumer_sync_fd: c_int = -1,
    released_layout: u32 = AT_VK_IMAGE_LAYOUT_GENERAL,
    src_queue_family_index: u32 = 0,
    dst_queue_family_index: u32 = AT_QUEUE_FAMILY_EXTERNAL,
    damage_count: u32 = 0,
    _reserved: u32 = 0,
    damage_rects: ?[*]const Rect = null,
    user_data: ?*anyopaque = null,
    release: ?*const fn (?*anyopaque) callconv(.c) void = null,
    _internal_handle: ?*anyopaque = null,
};

pub const ConsumerCompletion = extern struct {
    abi_version: u32 = AT_RENDERER_ABI_VERSION,
    struct_size: u32 = @sizeOf(ConsumerCompletion),
    surface_id: u64 = 0,
    resize_generation: u64 = 0,
    allocation_generation: u64 = 0,
    sequence: u64 = 0,
    lease_id: u64 = 0,
    slot_index: u32 = 0,
    cancelled: u32 = 0,
    sync_kind: u32 = @intFromEnum(SyncHandleKind.none),
    sync_fd: c_int = -1,
};

pub const SurfaceStats = extern struct {
    abi_version: u32 = AT_RENDERER_ABI_VERSION,
    struct_size: u32 = @sizeOf(SurfaceStats),
    surface_id: u64 = 0,
    resize_generation: u64 = 0,
    sequence_counter: u64 = 0,
    allocated_slots: u32 = 0,
    active_leases: u32 = 0,
    pending_ready_frames: u32 = 0,
    coalesced_frames: u32 = 0,
    dropped_frames: u32 = 0,
    quarantined_slots: u32 = 0,
    slot_states: [4]u32 = @splat(0),
    open_fds: u32 = 0,
    full_redraw_fallbacks: u32 = 0,
    host_bytes_allocated: u64 = 0,
    device_bytes_allocated: u64 = 0,
    old_generation_bytes_retained: u64 = 0,
    diagnostic_readback_bytes: u64 = 0,
    gpu_copy_bytes: u64 = 0,
};

pub const RendererStats = extern struct {
    abi_version: u32 = AT_RENDERER_ABI_VERSION,
    struct_size: u32 = @sizeOf(RendererStats),
    active_surfaces: u32 = 0,
    open_fds: u32 = 0,
    quarantined_batches: u32 = 0,
    device_lost: u32 = 0,
    accelerated_halted: u32 = 0,
    _reserved: u32 = 0,
    host_bytes_allocated: u64 = 0,
    device_bytes_allocated: u64 = 0,
    quarantined_bytes: u64 = 0,
    original_upload_bytes: u64 = 0,
    diagnostic_readback_bytes: u64 = 0,
    gpu_copy_bytes: u64 = 0,
    retired_batches: u64 = 0,
};

pub extern fn at_renderer_abi_version() callconv(.c) u32;

pub extern fn at_result_string(result: Result) callconv(.c) [*:0]const u8;

pub extern fn at_renderer_create(
    desc: *const RendererDesc,
    out_renderer: **Renderer,
) callconv(.c) Result;

pub extern fn at_renderer_set_route_policy(
    renderer: *Renderer,
    policy: *const RoutePolicy,
) callconv(.c) Result;

pub extern fn at_renderer_get_route_policy(
    renderer: *Renderer,
    out_policy: *RoutePolicy,
) callconv(.c) Result;

pub extern fn at_renderer_query_capabilities(
    renderer: *Renderer,
    gl_probe: ?*const GlContextProbe,
    out_caps: *RendererCapabilities,
) callconv(.c) Result;

pub extern fn at_surface_create(
    renderer: *Renderer,
    desc: *const SurfaceDesc,
    out_surface: **Surface,
) callconv(.c) Result;

pub extern fn at_surface_resize(
    surface: *Surface,
    extent: *const Extent,
) callconv(.c) Result;

pub extern fn at_renderer_upload_glyphs(
    renderer: *Renderer,
    batch: *const GlyphBatch,
) callconv(.c) Result;

pub extern fn at_renderer_upload_image(
    renderer: *Renderer,
    upload: *const ImageUpload,
) callconv(.c) Result;

pub extern fn at_renderer_retire_resource(
    renderer: *Renderer,
    resource_id: ResourceId,
) callconv(.c) Result;

pub extern fn at_surface_submit(
    surface: *Surface,
    batch: *const DrawBatch,
) callconv(.c) Result;

pub extern fn at_surface_poll_frame(
    surface: *Surface,
    out_frame: *ExportedFrame,
) callconv(.c) Result;

pub extern fn at_surface_poll_opaque_fd_frame(
    surface: *Surface,
    out_frame: *OpaqueFdGlDesc,
) callconv(.c) Result;

pub extern fn at_frame_release(frame: *ExportedFrame) callconv(.c) void;

pub extern fn at_opaque_fd_frame_release(frame: *OpaqueFdGlDesc) callconv(.c) void;

pub extern fn at_frame_notify_consumer_done(
    surface: *Surface,
    completion: *const ConsumerCompletion,
) callconv(.c) Result;

pub extern fn at_opaque_fd_frame_notify_consumer_done(
    frame: *OpaqueFdGlDesc,
    completion: *const ConsumerCompletion,
) callconv(.c) Result;

pub extern fn at_opaque_fd_gl_desc_validate(
    desc: *const OpaqueFdGlDesc,
) callconv(.c) Result;

pub extern fn at_surface_get_stats(
    surface: *Surface,
    out_stats: *SurfaceStats,
) callconv(.c) Result;

pub extern fn at_renderer_get_stats(
    renderer: *Renderer,
    out_stats: *RendererStats,
) callconv(.c) Result;

pub extern fn at_surface_destroy(surface: *Surface) callconv(.c) void;

pub extern fn at_renderer_destroy(renderer: *Renderer) callconv(.c) void;

pub const RouteSelection = enum {
    auto,
    vulkan,
    opengl,

    pub fn toPolicy(self: RouteSelection, strict: bool) RoutePolicy {
        return switch (self) {
            .auto => .{
                .mode = @intFromEnum(RouteMode.auto),
                .content_backend = @intFromEnum(ContentBackend.auto),
                .preferred_transport = @intFromEnum(TransportKind.auto),
                .gtk_renderer = @intFromEnum(GtkRendererKind.auto),
                .strict_no_backend_fallback = if (strict) 1 else 0,
                .strict_no_transport_fallback = 0,
            },
            .vulkan => .{
                .mode = @intFromEnum(RouteMode.vulkan),
                .content_backend = @intFromEnum(ContentBackend.vulkan),
                .preferred_transport = @intFromEnum(TransportKind.opaque_fd_gl),
                .gtk_renderer = @intFromEnum(GtkRendererKind.ngl),
                .strict_no_backend_fallback = if (strict) 1 else 0,
                .strict_no_transport_fallback = 0,
            },
            .opengl => .{
                .mode = @intFromEnum(RouteMode.opengl),
                .content_backend = @intFromEnum(ContentBackend.opengl),
                .preferred_transport = @intFromEnum(TransportKind.memory),
                .gtk_renderer = @intFromEnum(GtkRendererKind.gl),
                .strict_no_backend_fallback = if (strict) 1 else 0,
                .strict_no_transport_fallback = 0,
            },
        };
    }
};

pub const TransportSelection = enum {
    dmabuf,
    opaque_fd_gl,
    memory,

    pub fn toPolicy(self: TransportSelection, strict: bool) RoutePolicy {
        const transport: u32 = switch (self) {
            .dmabuf => @intFromEnum(TransportKind.dmabuf),
            .opaque_fd_gl => @intFromEnum(TransportKind.opaque_fd_gl),
            .memory => @intFromEnum(TransportKind.memory),
        };
        return .{
            .mode = @intFromEnum(RouteMode.auto),
            .content_backend = @intFromEnum(ContentBackend.auto),
            .preferred_transport = transport,
            .gtk_renderer = @intFromEnum(GtkRendererKind.auto),
            .strict_no_backend_fallback = if (strict) 1 else 0,
            .strict_no_transport_fallback = if (strict) 1 else 0,
        };
    }
};

pub fn configureRoute(
    renderer: *Renderer,
    selection: RouteSelection,
    strict: bool,
    gl_probe: ?*const GlContextProbe,
    out_caps: *RendererCapabilities,
) Result {
    const policy = selection.toPolicy(strict);
    const set_res = at_renderer_set_route_policy(renderer, &policy);
    if (set_res != .success) return set_res;
    out_caps.* = .{};
    return at_renderer_query_capabilities(renderer, gl_probe, out_caps);
}

pub fn capabilityDiagnostic(caps: *const RendererCapabilities) []const u8 {
    for (caps.reject_detail, 0..) |ch, idx| {
        if (ch == 0) return caps.reject_detail[0..idx];
    }
    return caps.reject_detail[0..];
}

pub const InvalidationCoalescer = struct {
    pending_damage: bool = false,
    full_redraw: bool = false,
    resize_generation: u64 = 0,
    submitted_generation: u64 = 0,
    surface_flags: u32 = AT_SURFACE_FLAG_MAILBOX_COALESCE,

    pub fn markResize(self: *InvalidationCoalescer, next_generation: u64) void {
        if (next_generation > self.resize_generation) {
            self.resize_generation = next_generation;
            self.full_redraw = true;
            self.pending_damage = true;
        }
    }

    pub fn markDamage(self: *InvalidationCoalescer) void {
        self.pending_damage = true;
    }

    pub const PendingInvalidation = struct {
        resize_generation: u64,
        full_redraw: bool,
    };

    pub fn takePending(self: *InvalidationCoalescer) ?PendingInvalidation {
        if (!self.pending_damage) return null;
        const result: PendingInvalidation = .{
            .resize_generation = self.resize_generation,
            .full_redraw = self.full_redraw or (self.submitted_generation != self.resize_generation),
        };
        self.pending_damage = false;
        self.full_redraw = false;
        self.submitted_generation = self.resize_generation;
        return result;
    }
};

pub const PolledConsumerFrame = union(enum) {
    opaque_fd_gl: OpaqueFdGlDesc,
    exported_memory: ExportedFrame,
};

pub const OpaqueFdConsumer = struct {
    prefer_opaque_fd: bool = true,

    pub fn poll(self: OpaqueFdConsumer, surface: *Surface) ?PolledConsumerFrame {
        if (self.prefer_opaque_fd) {
            var opaque_desc: OpaqueFdGlDesc = .{};
            if (at_surface_poll_opaque_fd_frame(surface, &opaque_desc) == .success and
                at_opaque_fd_gl_desc_validate(&opaque_desc) == .success)
            {
                return .{ .opaque_fd_gl = opaque_desc };
            }
        }
        var frame: ExportedFrame = .{
            .abi_version = AT_RENDERER_ABI_VERSION,
            .struct_size = @sizeOf(ExportedFrame),
            .surface_id = 0,
            .sequence = 0,
            .resize_generation = 0,
            .extent = .{ .width = 0, .height = 0 },
            .scale_factor = 1.0,
            .kind = @intFromEnum(FrameKind.invalid),
            .format = @intFromEnum(PixelFormat.unknown),
            .alpha_mode = @intFromEnum(AlphaMode.unknown),
            .orientation = @intFromEnum(Orientation.top_left),
            .color_space = @intFromEnum(ColorSpace.srgb),
            .fourcc = 0,
            .modifier = 0,
            .num_planes = 0,
            .planes = @splat(.{ .fd = -1, .offset = 0, .stride = 0, ._reserved = 0 }),
            .memory_pixels = null,
            .memory_stride = 0,
            .memory_size = 0,
            .user_data = null,
            .release = null,
            .damage_count = 0,
            .damage_rects = null,
            ._internal_handle = null,
        };
        if (at_surface_poll_frame(surface, &frame) == .success) {
            return .{ .exported_memory = frame };
        }
        return null;
    }

    pub fn completeOpaqueFd(
        frame: *OpaqueFdGlDesc,
        sync_kind: SyncHandleKind,
        sync_fd: c_int,
        cancelled: bool,
    ) Result {
        const completion: ConsumerCompletion = .{
            .surface_id = frame.surface_id,
            .resize_generation = frame.resize_generation,
            .allocation_generation = frame.allocation_generation,
            .sequence = frame.sequence,
            .lease_id = frame.lease_id,
            .slot_index = frame.slot_index,
            .cancelled = if (cancelled) 1 else 0,
            .sync_kind = @intFromEnum(sync_kind),
            .sync_fd = sync_fd,
        };
        return at_opaque_fd_frame_notify_consumer_done(frame, &completion);
    }

    pub fn release(polled: *PolledConsumerFrame) void {
        switch (polled.*) {
            .opaque_fd_gl => |*desc| at_opaque_fd_frame_release(desc),
            .exported_memory => |*frame| at_frame_release(frame),
        }
    }
};

test "struct sizes and alignment match C and Rust ABI" {
    const std = @import("std");
    const testing = std.testing;

    try testing.expectEqual(@as(usize, 8), @sizeOf(Extent));
    try testing.expectEqual(@as(usize, 4), @alignOf(Extent));

    try testing.expectEqual(@as(usize, 16), @sizeOf(Rect));
    try testing.expectEqual(@as(usize, 4), @alignOf(Rect));

    try testing.expectEqual(@as(usize, 24), @sizeOf(RendererDesc));
    try testing.expectEqual(@as(usize, 8), @alignOf(RendererDesc));

    try testing.expectEqual(@as(usize, 40), @sizeOf(SurfaceDesc));
    try testing.expectEqual(@as(usize, 8), @alignOf(SurfaceDesc));

    try testing.expectEqual(@as(usize, 48), @sizeOf(GlyphUpload));
    try testing.expectEqual(@as(usize, 8), @alignOf(GlyphUpload));

    try testing.expectEqual(@as(usize, 32), @sizeOf(GlyphBatch));
    try testing.expectEqual(@as(usize, 8), @alignOf(GlyphBatch));

    try testing.expectEqual(@as(usize, 56), @sizeOf(ImageUpload));
    try testing.expectEqual(@as(usize, 8), @alignOf(ImageUpload));

    try testing.expectEqual(@as(usize, 20), @sizeOf(BgRect));
    try testing.expectEqual(@as(usize, 4), @alignOf(BgRect));

    try testing.expectEqual(@as(usize, 32), @sizeOf(TextRun));
    try testing.expectEqual(@as(usize, 8), @alignOf(TextRun));

    try testing.expectEqual(@as(usize, 48), @sizeOf(ImageRun));
    try testing.expectEqual(@as(usize, 8), @alignOf(ImageRun));

    try testing.expectEqual(@as(usize, 104), @sizeOf(DrawBatch));
    try testing.expectEqual(@as(usize, 8), @alignOf(DrawBatch));

    try testing.expectEqual(@as(usize, 16), @sizeOf(DmabufPlane));
    try testing.expectEqual(@as(usize, 4), @alignOf(DmabufPlane));

    try testing.expectEqual(@as(usize, 216), @sizeOf(ExportedFrame));
    try testing.expectEqual(@as(usize, 8), @alignOf(ExportedFrame));

    try testing.expectEqual(@as(usize, 32), @sizeOf(RoutePolicy));
    try testing.expectEqual(@as(usize, 4), @alignOf(RoutePolicy));

    try testing.expectEqual(@as(usize, 112), @sizeOf(GlContextProbe));
    try testing.expectEqual(@as(usize, 8), @alignOf(GlContextProbe));

    try testing.expectEqual(@as(usize, 256), @sizeOf(RendererCapabilities));
    try testing.expectEqual(@as(usize, 8), @alignOf(RendererCapabilities));
    try testing.expectEqual(@as(usize, 96), @offsetOf(RendererCapabilities, "device_local_budget_bytes"));
    try testing.expectEqual(@as(usize, 112), @offsetOf(RendererCapabilities, "vulkan_device_uuid"));
    try testing.expectEqual(@as(usize, 128), @offsetOf(RendererCapabilities, "reject_detail"));

    try testing.expectEqual(@as(usize, 224), @sizeOf(OpaqueFdGlDesc));
    try testing.expectEqual(@as(usize, 8), @alignOf(OpaqueFdGlDesc));
    try testing.expectEqual(@as(usize, 136), @offsetOf(OpaqueFdGlDesc, "allocation_size"));
    try testing.expectEqual(@as(usize, 152), @offsetOf(OpaqueFdGlDesc, "memory_fd"));
    try testing.expectEqual(@as(usize, 192), @offsetOf(OpaqueFdGlDesc, "damage_rects"));

    try testing.expectEqual(@as(usize, 64), @sizeOf(ConsumerCompletion));
    try testing.expectEqual(@as(usize, 8), @alignOf(ConsumerCompletion));

    try testing.expectEqual(@as(usize, 120), @sizeOf(SurfaceStats));
    try testing.expectEqual(@as(usize, 8), @alignOf(SurfaceStats));
    try testing.expectEqual(@as(usize, 56), @offsetOf(SurfaceStats, "slot_states"));
    try testing.expectEqual(@as(usize, 80), @offsetOf(SurfaceStats, "host_bytes_allocated"));

    try testing.expectEqual(@as(usize, 88), @sizeOf(RendererStats));
    try testing.expectEqual(@as(usize, 8), @alignOf(RendererStats));
    try testing.expectEqual(@as(usize, 32), @offsetOf(RendererStats, "host_bytes_allocated"));
}

test "route selection and invalidation coalescer defaults" {
    const std = @import("std");
    const testing = std.testing;

    const auto_policy = RouteSelection.auto.toPolicy(false);
    try testing.expectEqual(AT_RENDERER_ABI_VERSION, auto_policy.abi_version);
    try testing.expectEqual(@as(u32, @sizeOf(RoutePolicy)), auto_policy.struct_size);
    try testing.expectEqual(@intFromEnum(RouteMode.auto), auto_policy.mode);

    const vk_policy = RouteSelection.vulkan.toPolicy(true);
    try testing.expectEqual(@intFromEnum(TransportKind.opaque_fd_gl), vk_policy.preferred_transport);
    try testing.expectEqual(@as(u32, 1), vk_policy.strict_no_backend_fallback);

    var coalescer: InvalidationCoalescer = .{};
    try testing.expect(coalescer.takePending() == null);
    coalescer.markDamage();
    coalescer.markDamage();
    coalescer.markResize(2);
    const first = coalescer.takePending().?;
    try testing.expectEqual(@as(u64, 2), first.resize_generation);
    try testing.expect(first.full_redraw);
    try testing.expect(coalescer.takePending() == null);
}

test "transport selection maps Dmabuf, OpaqueFdGl and Memory" {
    const std = @import("std");
    const testing = std.testing;

    const dmabuf = TransportSelection.dmabuf.toPolicy(false);
    try testing.expectEqual(@intFromEnum(TransportKind.dmabuf), dmabuf.preferred_transport);
    try testing.expectEqual(@intFromEnum(RouteMode.auto), dmabuf.mode);
    try testing.expectEqual(@as(u32, 0), dmabuf.strict_no_transport_fallback);

    const opaque_policy = TransportSelection.opaque_fd_gl.toPolicy(true);
    try testing.expectEqual(@intFromEnum(TransportKind.opaque_fd_gl), opaque_policy.preferred_transport);
    try testing.expectEqual(@as(u32, 1), opaque_policy.strict_no_transport_fallback);

    const memory = TransportSelection.memory.toPolicy(true);
    try testing.expectEqual(@intFromEnum(TransportKind.memory), memory.preferred_transport);
    try testing.expectEqual(@as(u32, 1), memory.strict_no_backend_fallback);
    try testing.expectEqual(@as(u32, 1), memory.strict_no_transport_fallback);
}
