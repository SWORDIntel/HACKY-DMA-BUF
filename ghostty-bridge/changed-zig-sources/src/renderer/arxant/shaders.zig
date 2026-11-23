//! Shader data structures for the ARXANT backend.
//!
//! The ARXANT renderer owns its GPU pipelines behind the C ABI, so this module
//! only carries the shader-facing ABI types and the pipeline set that
//! GenericRenderer(Arxant) selects. The ABI structs are re-exported from the
//! OpenGL backend so both backends pass structurally identical values through
//! the shared generic renderer.
const std = @import("std");
const Allocator = std.mem.Allocator;

const Pipeline = @import("Pipeline.zig");

/// Uniform block shared with the OpenGL backend.
pub const Uniforms = @import("../opengl/shaders.zig").Uniforms;

/// Per-instance cell text attributes shared with the OpenGL backend.
pub const CellText = @import("../opengl/shaders.zig").CellText;

/// Per-instance cell background attributes shared with the OpenGL backend.
pub const CellBg = @import("../opengl/shaders.zig").CellBg;

/// Per-instance image attributes shared with the OpenGL backend.
pub const Image = @import("../opengl/shaders.zig").Image;

/// Per-instance background image attributes shared with the OpenGL backend.
pub const BgImage = @import("../opengl/shaders.zig").BgImage;

/// Vertex stage of the postprocess pipelines: the full-screen triangle, same as
/// the OpenGL backend uses for custom shaders.
const full_screen_vertex: [:0]const u8 =
    @embedFile("../shaders/glsl/full_screen.v.glsl");

pub const Shaders = struct {
    pipelines: struct {
        bg_color: Pipeline = .{ .blending_enabled = false },
        cell_bg: Pipeline = .{},
        cell_text: Pipeline = .{
            .step_fn = .per_instance,
            .vertex_stride = @sizeOf(CellText),
        },
        image: Pipeline = .{
            .step_fn = .per_instance,
            .vertex_stride = @sizeOf(Image),
        },
        bg_image: Pipeline = .{
            .step_fn = .per_instance,
            .vertex_stride = @sizeOf(BgImage),
        },
    } = .{},

    /// Custom shaders to run against the final drawable texture, one pipeline
    /// per source given to `init`, in order. Owned by this set; released by
    /// `deinit`.
    post_pipelines: []const Pipeline = &.{},

    /// Set to true when deinited. Deiniting a defunct set of shaders is
    /// ignored, to prevent a double free.
    defunct: bool = false,

    pub const uninit: Shaders = .{
        .defunct = true,
    };

    /// Initialize our shader set.
    ///
    /// "post_shaders" is an optional list of postprocess shaders to run against
    /// the final drawable texture. This is an array of shader source code, not
    /// file paths. The sources are copied, because the caller's storage is
    /// usually a temporary arena.
    pub fn init(
        alloc: Allocator,
        post_shaders: []const [:0]const u8,
    ) !Shaders {
        // Build the value in place so a failure in the postprocess pipeline
        // allocation releases everything already acquired.
        var result: Shaders = .{};
        errdefer result.deinit(alloc);

        result.post_pipelines = try initPostPipelines(alloc, post_shaders);
        return result;
    }

    pub fn deinit(self: *Shaders, alloc: Allocator) void {
        if (self.defunct) return;
        self.defunct = true;

        if (self.post_pipelines.len > 0) {
            for (self.post_pipelines) |pipeline| pipeline.deinit();
            alloc.free(self.post_pipelines);
        }
        self.post_pipelines = &.{};
    }
};

/// Build one pipeline per postprocess shader source. Returns an empty slice when
/// no custom shaders are configured.
fn initPostPipelines(
    alloc: Allocator,
    sources: []const [:0]const u8,
) ![]const Pipeline {
    if (sources.len == 0) return &.{};

    const pipelines = try alloc.alloc(Pipeline, sources.len);

    // Track how many pipelines were initialized so a failure releases exactly
    // those, plus the array itself.
    var initialized: usize = 0;
    errdefer {
        for (pipelines[0..initialized]) |pipeline| pipeline.deinit();
        alloc.free(pipelines);
    }

    for (sources, 0..) |source, i| {
        pipelines[i] = try Pipeline.init(alloc, null, .{
            .vertex_fn = full_screen_vertex,
            .fragment_fn = source,
        });
        initialized += 1;
    }

    return pipelines;
}
