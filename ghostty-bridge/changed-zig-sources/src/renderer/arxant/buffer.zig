//! Buffer storage for the ARXANT backend.
//!
//! The ARXANT renderer receives its vertex and instance data in a single
//! `at_surface_submit` batch instead of per-draw GPU buffers, so these buffers
//! own the CPU-side element arrays that GenericRenderer(Arxant) writes into and
//! expose a descriptor for `RenderPass.Step`.
//!
//! Growth matches the OpenGL and Metal backends: `data` is the owned element
//! storage and its length is the buffer capacity, which grows to twice what a
//! sync requires.
const std = @import("std");
const Allocator = std.mem.Allocator;

/// Options for initializing a buffer.
pub const Options = struct {
    /// Allocator that owns the element storage. Growing a buffer without one
    /// fails with `error.OutOfMemory`.
    alloc: ?Allocator = null,

    /// Binding the buffer is used for.
    target: Target = .array,

    /// Expected update frequency.
    usage: Usage = .dynamic_draw,

    pub const Target = enum {
        array,
        uniform,
        storage,
    };

    pub const Usage = enum {
        dynamic_draw,
        static_draw,
    };
};

/// Descriptor for a buffer's storage, as recorded by `RenderPass.Step`.
pub const Handle = struct {
    /// Element storage, null when the buffer has no capacity.
    ptr: ?*const anyopaque = null,

    /// Capacity in elements.
    len: usize = 0,

    /// Size of one element in bytes.
    elem_size: usize = 0,

    /// Binding the buffer is used for.
    target: Options.Target = .array,
};

/// CPU-backed storage for a set of equal-typed elements.
pub fn Buffer(comptime T: type) type {
    return struct {
        const Self = @This();

        /// Allocator owning `data`.
        alloc: ?Allocator,

        /// Owned element storage. `data.len` is the allocated capacity in
        /// elements, which may exceed the number of elements written by the
        /// last sync.
        data: []T,

        /// Options this buffer was initialized with.
        opts: Options,

        /// Descriptor for `data`, republished whenever the storage changes.
        buffer: Handle = .{},

        /// Allocated capacity in elements. Mirrors `data.len`.
        len: usize = 0,

        /// Initialize a buffer with the given capacity, zero-filled.
        pub fn init(opts: Options, len: usize) !Self {
            var result: Self = .{
                .alloc = opts.alloc,
                .data = &.{},
                .opts = opts,
            };
            errdefer result.deinit();

            if (len > 0) {
                const alloc = opts.alloc orelse return error.OutOfMemory;
                const data = try alloc.alloc(T, len);
                @memset(data, std.mem.zeroes(T));
                result.data = data;
            }

            result.refresh();
            return result;
        }

        /// Initialize a buffer filled with the given data.
        pub fn initFill(opts: Options, data: []const T) !Self {
            var result: Self = .{
                .alloc = opts.alloc,
                .data = &.{},
                .opts = opts,
            };
            errdefer result.deinit();

            if (data.len > 0) {
                const alloc = opts.alloc orelse return error.OutOfMemory;
                const copy = try alloc.alloc(T, data.len);
                @memcpy(copy, data);
                result.data = copy;
            }

            result.refresh();
            return result;
        }

        pub fn deinit(self: Self) void {
            const alloc = self.alloc orelse return;
            if (self.data.len > 0) alloc.free(self.data);
        }

        /// Sync new contents to the buffer. The data is expected to be the
        /// complete contents of the buffer. If it does not fit, the storage is
        /// reallocated to hold twice what it requires; otherwise the elements
        /// past the end of `data` are left untouched.
        pub fn sync(self: *Self, data: []const T) !void {
            try self.ensureCapacity(data.len);
            @memcpy(self.bufferSlice(data.len), data);
            self.refresh();
        }

        /// Like `sync` but takes the data from an array of list slices rather
        /// than a single array. Returns the number of items synced.
        pub fn syncFromArrayLists(self: *Self, lists: []const std.ArrayListUnmanaged(T)) !usize {
            var total_len: usize = 0;
            for (lists) |list| total_len += list.items.len;

            try self.ensureCapacity(total_len);

            var offset: usize = 0;
            for (lists) |list| {
                const end = offset + list.items.len;
                @memcpy(self.data[offset..end], list.items);
                offset = end;
            }

            self.refresh();
            return total_len;
        }

        /// Grow the storage so it can hold at least `needed` elements.
        fn ensureCapacity(self: *Self, needed: usize) !void {
            if (needed <= self.data.len) return;

            const alloc = self.alloc orelse return error.OutOfMemory;
            const data = try alloc.alloc(T, needed *| 2);
            if (self.data.len > 0) alloc.free(self.data);
            self.data = data;
        }

        /// The first `len` elements of the storage.
        fn bufferSlice(self: *Self, len: usize) []T {
            return self.data[0..@min(len, self.data.len)];
        }

        /// Republish the capacity and the storage descriptor.
        fn refresh(self: *Self) void {
            self.len = self.data.len;
            self.buffer = .{
                .ptr = if (self.data.len > 0) @ptrCast(self.data.ptr) else null,
                .len = self.data.len,
                .elem_size = @sizeOf(T),
                .target = self.opts.target,
            };
        }
    };
}
