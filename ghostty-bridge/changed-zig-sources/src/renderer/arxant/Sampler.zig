//! Sampler description for the ARXANT backend.
//!
//! Sampling state is applied by the ARXANT renderer when it resolves the image
//! runs of a submitted batch, so this type records the filter and wrap options
//! GenericRenderer(Arxant) selected. Samplers are immutable, so the description
//! is the resource and nothing needs to be released.
const Self = @This();

/// Options for initializing a sampler.
pub const Options = struct {
    /// Filter used when a texture is magnified.
    mag_filter: Filter = .linear,

    /// Filter used when a texture is minified.
    min_filter: Filter = .linear,

    /// Wrapping in the S (x) direction.
    wrap_s: Wrap = .clamp,

    /// Wrapping in the T (y) direction.
    wrap_t: Wrap = .clamp,

    pub const Filter = enum {
        nearest,
        linear,
    };

    pub const Wrap = enum {
        clamp,
        repeat,
        mirror,
    };
};

pub const Error = error{
    OutOfMemory,
};

/// Filter used when a texture is magnified.
mag_filter: Options.Filter = .linear,

/// Filter used when a texture is minified.
min_filter: Options.Filter = .linear,

/// Wrapping in the S (x) direction.
wrap_s: Options.Wrap = .clamp,

/// Wrapping in the T (y) direction.
wrap_t: Options.Wrap = .clamp,

/// Initialize a sampler. Kept fallible to match the graphics API interface
/// even though the description itself owns no resources.
pub fn init(opts: Options) Error!Self {
    return .{
        .mag_filter = opts.mag_filter,
        .min_filter = opts.min_filter,
        .wrap_s = opts.wrap_s,
        .wrap_t = opts.wrap_t,
    };
}

/// Release the sampler. Samplers own no state, so this only documents that the
/// value is no longer used.
pub fn deinit(self: Self) void {
    _ = self;
}
