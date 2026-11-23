//! Texture representation for ARXANT backend.
const Self = @This();

const std = @import("std");
const Allocator = std.mem.Allocator;

pub const Format = enum {
    gray,
    rgba,
    bgra,

    /// Bytes one pixel of this format occupies.
    pub fn bytesPerPixel(self: Format) usize {
        return switch (self) {
            .gray => 1,
            .rgba, .bgra => 4,
        };
    }
};

pub const Options = struct {
    alloc: ?Allocator = null,
    format: Format = .rgba,
    is_image: bool = false,
};

pub const Error = Allocator.Error || error{
    /// The region starts outside the texture.
    InvalidArgument,
    /// The provided data does not cover the region being replaced.
    BufferTooSmall,
};

width: usize,
height: usize,
format: Format,
alloc: ?Allocator = null,
pixels: ?[]u8 = null,

pub fn init(
    opts: Options,
    width: usize,
    height: usize,
    data: ?[]const u8,
) Error!Self {
    // Textures only get CPU storage when an allocator is provided. Image
    // textures stage premultiplied pixels for `at_renderer_upload_image`;
    // font atlases and custom-shader targets get a plain backing store that
    // `replaceRegion` writes into.
    var pixels: ?[]u8 = null;
    if (opts.alloc != null and width > 0 and height > 0) {
        const alloc = opts.alloc.?;
        pixels = if (opts.is_image)
            try initImagePixels(alloc, opts.format, width, height, data)
        else
            try initBackingPixels(alloc, opts.format, width, height, data);
    }

    return .{
        .width = width,
        .height = height,
        .format = opts.format,
        .alloc = opts.alloc,
        .pixels = pixels,
    };
}

/// Byte length of a `width` x `height` texture in `format`.
fn storageLen(format: Format, width: usize, height: usize) Error!usize {
    const pixels = std.math.mul(usize, width, height) catch return error.OutOfMemory;
    return std.math.mul(usize, pixels, format.bytesPerPixel()) catch return error.OutOfMemory;
}

/// Allocate the backing store for a font atlas or custom-shader target.
///
/// Initial data is copied in and the remaining bytes are zeroed, so the
/// texture is fully initialized even when only part of it is provided.
fn initBackingPixels(
    alloc: Allocator,
    format: Format,
    width: usize,
    height: usize,
    data: ?[]const u8,
) Error![]u8 {
    const pixels = try alloc.alloc(u8, try storageLen(format, width, height));
    errdefer alloc.free(pixels);

    @memset(pixels, 0);
    if (data) |src| {
        const len = @min(src.len, pixels.len);
        @memcpy(pixels[0..len], src[0..len]);
    }

    return pixels;
}

/// Allocate the premultiplied RGBA staging buffer for an image texture.
///
/// Returns null when there is no initial data or it does not cover the whole
/// image, which leaves the texture without CPU pixels to upload.
fn initImagePixels(
    alloc: Allocator,
    format: Format,
    width: usize,
    height: usize,
    data: ?[]const u8,
) Error!?[]u8 {
    const src = data orelse return null;
    const expected_len = try storageLen(.rgba, width, height);
    if (src.len < expected_len) return null;

    const pixel_count = std.math.mul(usize, width, height) catch return error.OutOfMemory;
    const dst = try alloc.alloc(u8, expected_len);
    errdefer alloc.free(dst);

    switch (format) {
        .rgba => {
            var i: usize = 0;
            while (i < expected_len) : (i += 4) {
                const alpha = src[i + 3];
                if (alpha == 255) {
                    dst[i] = src[i];
                    dst[i + 1] = src[i + 1];
                    dst[i + 2] = src[i + 2];
                    dst[i + 3] = 255;
                } else if (alpha == 0) {
                    dst[i] = 0;
                    dst[i + 1] = 0;
                    dst[i + 2] = 0;
                    dst[i + 3] = 0;
                } else {
                    dst[i] = mulDiv255(src[i], alpha);
                    dst[i + 1] = mulDiv255(src[i + 1], alpha);
                    dst[i + 2] = mulDiv255(src[i + 2], alpha);
                    dst[i + 3] = alpha;
                }
            }
        },
        .bgra => {
            var i: usize = 0;
            while (i < expected_len) : (i += 4) {
                const alpha = src[i + 3];
                if (alpha == 255) {
                    dst[i] = src[i + 2];
                    dst[i + 1] = src[i + 1];
                    dst[i + 2] = src[i];
                    dst[i + 3] = 255;
                } else if (alpha == 0) {
                    dst[i] = 0;
                    dst[i + 1] = 0;
                    dst[i + 2] = 0;
                    dst[i + 3] = 0;
                } else {
                    dst[i] = mulDiv255(src[i + 2], alpha);
                    dst[i + 1] = mulDiv255(src[i + 1], alpha);
                    dst[i + 2] = mulDiv255(src[i], alpha);
                    dst[i + 3] = alpha;
                }
            }
        },
        .gray => {
            var p: usize = 0;
            while (p < pixel_count and p < src.len) : (p += 1) {
                const v = src[p];
                const o = p * 4;
                dst[o] = v;
                dst[o + 1] = v;
                dst[o + 2] = v;
                dst[o + 3] = 255;
            }
        },
    }

    return dst;
}

pub fn deinit(self: Self) void {
    if (self.pixels) |px| {
        if (self.alloc) |a| a.free(px);
    }
}

pub fn releasePixels(self: *Self) void {
    if (self.pixels) |px| {
        if (self.alloc) |a| a.free(px);
        self.pixels = null;
    }
}

/// Replace a region of the texture with the provided data.
///
/// The region is clipped to the texture bounds: a region that starts outside
/// the texture, or data that does not cover the clipped region, is rejected.
pub fn replaceRegion(
    self: Self,
    x: usize,
    y: usize,
    width: usize,
    height: usize,
    data: []const u8,
) Error!void {
    // Without CPU storage (no allocator, or image pixels already uploaded and
    // released) there is nothing to update.
    const pixels = self.pixels orelse return;
    if (width == 0 or height == 0) return;
    if (x >= self.width or y >= self.height) return error.InvalidArgument;

    const copy_width = @min(width, self.width - x);
    const copy_height = @min(height, self.height - y);

    const bpp = self.format.bytesPerPixel();
    const src_stride = std.math.mul(usize, width, bpp) catch return error.InvalidArgument;
    const dst_stride = std.math.mul(usize, self.width, bpp) catch return error.InvalidArgument;
    const row_bytes = @min(copy_width * bpp, src_stride);

    // Only the rows and columns that land inside the texture are read, so that
    // is what the caller's buffer has to cover.
    const needed = (copy_height - 1) * src_stride + row_bytes;
    if (data.len < needed) return error.BufferTooSmall;

    var row: usize = 0;
    while (row < copy_height) : (row += 1) {
        const src_off = row * src_stride;
        const dst_off = (y + row) * dst_stride + x * bpp;
        @memcpy(pixels[dst_off..][0..row_bytes], data[src_off..][0..row_bytes]);
    }
}

inline fn mulDiv255(c: u8, a: u8) u8 {
    return @intCast((@as(u16, c) * @as(u16, a) + 127) / 255);
}
