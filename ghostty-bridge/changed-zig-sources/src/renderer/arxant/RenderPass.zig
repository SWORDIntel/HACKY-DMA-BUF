//! Wrapper for handling render passes for the ARXANT backend.
//!
//! The ARXANT C ABI does not take per-step draw commands: `Arxant.submitFrame`
//! translates the prepared frame into a single `at_surface_submit` batch. This
//! type still records the attachments and draw steps GenericRenderer(Arxant)
//! issues so the shared renderer contract is preserved and the recorded state
//! can be inspected.
//!
//! The record is a bounded inline array rather than a heap allocation because
//! `Frame.renderPass` does not take an allocator, and a step only borrows the
//! handles it is given (their storage is owned by the swap chain).
const Self = @This();

const std = @import("std");

const Pipeline = @import("Pipeline.zig");
const Sampler = @import("Sampler.zig");
const Target = @import("Target.zig");
const Texture = @import("Texture.zig");
const Buffer = @import("buffer.zig");

/// Options for beginning a render pass.
pub const Options = struct {
    /// Color attachments for this render pass.
    attachments: []const Attachment,

    /// Describes a color attachment.
    pub const Attachment = struct {
        target: union(enum) {
            texture: Texture,
            target: Target,
        },
        clear_color: ?[4]f32 = null,
    };
};

/// Describes a step in a render pass.
pub const Step = struct {
    pipeline: Pipeline,
    uniforms: ?Buffer.Handle = null,
    buffers: []const ?Buffer.Handle = &.{},
    textures: []const ?Texture = &.{},
    samplers: []const ?Sampler = &.{},
    draw: Draw,

    /// Describes the draw call for this step.
    pub const Draw = struct {
        type: enum { triangle, triangle_strip },
        vertex_count: usize,
        instance_count: usize = 1,
    };
};

/// Maximum number of steps a single pass records. One frame issues a handful of
/// steps, so this bounds the record without allocating.
pub const max_steps: usize = 32;

/// Recorded summary of one draw step.
const RecordedStep = struct {
    pipeline: Pipeline,
    has_uniforms: bool = false,
    buffer_count: u32 = 0,
    texture_count: u32 = 0,
    sampler_count: u32 = 0,
    draw: Step.Draw,
};

/// Color attachments this pass targets.
attachments: []const Options.Attachment = &.{},

/// Draw steps recorded since `begin`.
steps: [max_steps]RecordedStep = undefined,

/// Number of valid entries in `steps`.
step_count: usize = 0,

/// Set by `complete`; a completed pass records nothing further.
completed: bool = false,

/// Begin a render pass.
pub fn begin(opts: Options) Self {
    return .{ .attachments = opts.attachments };
}

/// Record a step in this render pass.
pub fn step(self: *Self, s: Step) void {
    if (self.completed) return;
    if (s.draw.instance_count == 0) return;
    if (self.step_count >= max_steps) return;

    self.steps[self.step_count] = .{
        .pipeline = s.pipeline,
        .has_uniforms = s.uniforms != null,
        .buffer_count = clampCount(s.buffers.len),
        .texture_count = clampCount(s.textures.len),
        .sampler_count = clampCount(s.samplers.len),
        .draw = s.draw,
    };
    self.step_count += 1;
}

/// Complete this render pass. The recorded steps are released; this struct can
/// no longer record steps afterwards.
pub fn complete(self: *Self) void {
    if (self.completed) return;
    self.completed = true;
    self.step_count = 0;
    self.attachments = &.{};
}

/// Release the pass state. Equivalent to `complete`; the C ABI submission
/// itself is owned by `Arxant.submitFrame`.
pub fn deinit(self: *Self) void {
    self.complete();
}

/// Number of draw steps recorded since `begin`.
pub fn stepCount(self: *const Self) usize {
    return self.step_count;
}

fn clampCount(len: usize) u32 {
    return @intCast(@min(len, std.math.maxInt(u32)));
}
