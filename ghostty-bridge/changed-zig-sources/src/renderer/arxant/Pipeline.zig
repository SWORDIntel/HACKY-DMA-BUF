//! Render pipeline description for the ARXANT backend.
//!
//! The ARXANT renderer owns its GPU pipelines behind the C ABI, so this type
//! records the stage and fixed-function state that GenericRenderer(Arxant)
//! selects instead of holding a GPU handle. The description is what the generic
//! renderer hands to `RenderPass.step`, so the pipeline contract shared with the
//! OpenGL and Metal backends is preserved.
const Self = @This();

const std = @import("std");
const Allocator = std.mem.Allocator;

/// Options for initializing a render pipeline.
pub const Options = struct {
    /// Source text of the vertex stage.
    vertex_fn: []const u8 = &.{},

    /// Source text of the fragment stage.
    fragment_fn: []const u8 = &.{},

    /// Vertex step function.
    step_fn: StepFunction = .per_vertex,

    /// Whether to enable blending.
    blending_enabled: bool = true,

    pub const StepFunction = enum {
        constant,
        per_vertex,
        per_instance,
    };
};

pub const Error = Allocator.Error;

/// Owned copy of the vertex stage source, empty when the pipeline has none.
vertex_fn: []const u8 = &.{},

/// Owned copy of the fragment stage source, empty when the pipeline has none.
fragment_fn: []const u8 = &.{},

/// Vertex step function used when drawing with this pipeline.
step_fn: Options.StepFunction = .per_vertex,

/// Whether alpha blending is enabled for this pipeline.
blending_enabled: bool = true,

/// Size of one per-vertex attribute struct in bytes. Null for pipelines that
/// read no vertex attributes (the full-screen triangle).
vertex_stride: ?usize = null,

/// Allocator owning `vertex_fn` and `fragment_fn`.
alloc: ?Allocator = null,

/// Initialize a pipeline and take ownership of its stage sources.
pub fn init(
    alloc: Allocator,
    comptime VertexAttributes: ?type,
    opts: Options,
) Error!Self {
    var result: Self = .{
        .step_fn = opts.step_fn,
        .blending_enabled = opts.blending_enabled,
        .vertex_stride = if (VertexAttributes) |T| @sizeOf(T) else null,
        .alloc = alloc,
    };
    errdefer result.deinit();

    result.vertex_fn = try alloc.dupe(u8, opts.vertex_fn);
    result.fragment_fn = try alloc.dupe(u8, opts.fragment_fn);

    return result;
}

/// Release the owned stage sources.
///
/// `Self` cannot be used afterwards. Pipelines that were default-initialized
/// (the built-in pipelines of `shaders.zig`) own no storage, so this releases
/// nothing for them.
pub fn deinit(self: Self) void {
    const alloc = self.alloc orelse return;
    if (self.vertex_fn.len > 0) alloc.free(self.vertex_fn);
    if (self.fragment_fn.len > 0) alloc.free(self.fragment_fn);
}
