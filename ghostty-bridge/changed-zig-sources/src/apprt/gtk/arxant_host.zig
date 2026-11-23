//! GTK-owned ARXANT terminal host control server.
//!
//! The host owns its identity: the instance/session identifiers, the pane grant
//! table, the launch registry, and the private socket path are all minted here.
//! Child PTYs only receive the environment `src/terminal/fork_launch.c` expects
//! (socket, instance, generation, session, pane, token, and for launched fork
//! tabs the launch id/nonce). No PTY value and no request field selects host
//! identity, and a pane is only addressable through its own grant token.
//!
//! All GTK-facing callbacks run through `terminal_host_gtk_bridge`, which
//! marshals them onto the main context; `attach_launch`/`launch_status` run
//! directly on the server thread and only touch the thread-safe launch registry.

const std = @import("std");
const Allocator = std.mem.Allocator;
const glib = @import("glib");
const global = @import("../../global.zig");

const log = std.log.scoped(.arxant_host);

/// Mirrors `struct terminal_host_launch_status` (terminal/host_launch.h).
pub const LaunchStatus = extern struct {
    state: c_int,
    launch_id: [128]u8,
    child_session: [128]u8,
    attached_session: [128]u8,
};

/// Mirrors `enum terminal_host_launch_state`.
const LaunchState = enum(c_int) {
    pending = 0,
    attached = 1,
    expired = 2,
    cancelled = 3,
};

/// Mirrors `struct terminal_host_dispatch_ops` (terminal/host_dispatch.h).
/// Field order and the two booleans between the pointers are part of the C ABI.
pub const DispatchOps = extern struct {
    cancel_active: ?*const fn (?*anyopaque) callconv(.c) void = null,
    hello: ?*const fn (
        ?*anyopaque,
        *?*json.Json,
        *?[*:0]u8,
        *?[*:0]u8,
    ) callconv(.c) c_int = null,
    attach_launch: ?*const fn (
        ?*anyopaque,
        [*:0]const u8,
        [*:0]const u8,
        [*:0]const u8,
        i32,
        *?*json.Json,
        *?[*:0]u8,
        *?[*:0]u8,
    ) callconv(.c) c_int = null,
    launch_status: ?*const fn (
        ?*anyopaque,
        [*:0]const u8,
        u32,
        *?*json.Json,
        *?[*:0]u8,
        *?[*:0]u8,
    ) callconv(.c) c_int = null,
    create_tab: bool = false,
    create_split: bool = false,
    create_window: bool = false,
    create_pane: ?*const fn (
        ?*anyopaque,
        [*:0]const u8,
        [*:0]const u8,
        [*:0]const u8,
        *const json.Json,
        *?*json.Json,
        *?[*:0]u8,
        *?[*:0]u8,
    ) callconv(.c) c_int = null,
    control_pane: ?*const fn (
        ?*anyopaque,
        [*:0]const u8,
        [*:0]const u8,
        [*:0]const u8,
        *const json.Json,
        *?*json.Json,
        *?[*:0]u8,
        *?[*:0]u8,
    ) callconv(.c) c_int = null,
    send_input: ?*const fn (
        ?*anyopaque,
        [*:0]const u8,
        [*:0]const u8,
        *const json.Json,
        *?*json.Json,
        *?[*:0]u8,
        *?[*:0]u8,
    ) callconv(.c) c_int = null,
    capture: ?*const fn (
        ?*anyopaque,
        [*:0]const u8,
        [*:0]const u8,
        *const json.Json,
        *?*json.Json,
        *?[*:0]u8,
        *?[*:0]u8,
    ) callconv(.c) c_int = null,
    set_status: ?*const fn (
        ?*anyopaque,
        [*:0]const u8,
        [*:0]const u8,
        *const json.Json,
        *?*json.Json,
        *?[*:0]u8,
        *?[*:0]u8,
    ) callconv(.c) c_int = null,
    query_events: ?*const fn (
        ?*anyopaque,
        [*:0]const u8,
        [*:0]const u8,
        u64,
        usize,
        *?*json.Json,
        *?[*:0]u8,
        *?[*:0]u8,
    ) callconv(.c) c_int = null,
};

extern fn malloc(size: usize) callconv(.c) ?*anyopaque;
extern fn free(ptr: ?*anyopaque) callconv(.c) void;
extern fn mkdir(path: [*:0]const u8, mode: c_uint) callconv(.c) c_int;
extern fn chmod(path: [*:0]const u8, mode: c_uint) callconv(.c) c_int;
extern fn rmdir(path: [*:0]const u8) callconv(.c) c_int;
extern fn getpid() callconv(.c) c_int;
extern fn geteuid() callconv(.c) c_uint;

/// The subset of the jansson ABI the callbacks need. `json_decref` is a static
/// inline in jansson.h, so owned objects are released with `json_delete`, which
/// is the same operation at refcount 1. A result handed back through
/// `out_result` transfers its single reference to the dispatcher.
const json = struct {
    pub const Json = opaque {};

    extern fn json_object() callconv(.c) ?*Json;
    extern fn json_array() callconv(.c) ?*Json;
    extern fn json_stringn(value: [*]const u8, len: usize) callconv(.c) ?*Json;
    extern fn json_integer(value: i64) callconv(.c) ?*Json;
    extern fn json_true() callconv(.c) ?*Json;
    extern fn json_false() callconv(.c) ?*Json;
    extern fn json_object_set_new(
        object: *Json,
        key: [*:0]const u8,
        value: ?*Json,
    ) callconv(.c) c_int;
    extern fn json_array_append_new(array: *Json, value: ?*Json) callconv(.c) c_int;
    extern fn json_object_get(object: *const Json, key: [*:0]const u8) callconv(.c) ?*Json;
    extern fn json_string_value(value: ?*const Json) callconv(.c) ?[*:0]const u8;
    extern fn json_integer_value(value: ?*const Json) callconv(.c) i64;
    extern fn json_delete(value: ?*Json) callconv(.c) void;

    // `json_is_string` is a header macro, so test through the exported accessor,
    // which returns NULL for a NULL or non-string node.
    fn json_is_string(value: ?*const Json) c_int {
        return @intFromBool(json_string_value(value) != null);
    }

    fn jsonType(value: ?*const Json) ?c_int {
        const Header = extern struct { type: c_int, refcount: usize };
        const hdr: *const Header = @ptrCast(@alignCast(value orelse return null));
        return hdr.type;
    }

    // `json_is_integer` / `json_is_null` are header macros inspecting
    // `json_t.type` (`JSON_INTEGER = 3`, `JSON_NULL = 7` in jansson.h).
    fn json_is_integer(value: ?*const Json) bool {
        return (jsonType(value) orelse return false) == 3;
    }

    fn json_is_null(value: ?*const Json) bool {
        return (jsonType(value) orelse return false) == 7;
    }

    fn string(value: []const u8) ?*Json {
        const ptr: [*]const u8 = if (value.len == 0) "" else value.ptr;
        return json_stringn(ptr, value.len);
    }

    /// A partially built object or array that frees itself unless ownership is
    /// released to the dispatcher.
    const Builder = struct {
        root: ?*Json = null,

        fn object() Builder {
            return .{ .root = json_object() };
        }

        fn array() Builder {
            return .{ .root = json_array() };
        }

        fn ok(self: Builder) bool {
            return self.root != null;
        }

        /// Takes ownership of `value` on success.
        fn set(self: Builder, key: [*:0]const u8, value: ?*Json) Builder {
            const root = self.root orelse {
                json_delete(value);
                return self;
            };
            if (value == null or json_object_set_new(root, key, value) != 0) {
                json_delete(value);
                json_delete(root);
                return .{};
            }
            return self;
        }

        /// Takes ownership of `value` on success.
        fn append(self: Builder, value: ?*Json) Builder {
            const root = self.root orelse {
                json_delete(value);
                return self;
            };
            if (value == null or json_array_append_new(root, value) != 0) {
                json_delete(value);
                json_delete(root);
                return .{};
            }
            return self;
        }

        /// Hand the single reference to the dispatcher.
        fn release(self: Builder) ?*Json {
            return self.root;
        }

        fn discard(self: Builder) void {
            json_delete(self.root);
        }
    };
};

const host_c = struct {
    extern fn terminal_host_grants_new(
        instance: [*:0]const u8,
        owner: c_uint,
        generation: u64,
    ) callconv(.c) ?*anyopaque;
    extern fn terminal_host_grants_free(grants: ?*anyopaque) callconv(.c) void;
    extern fn terminal_host_grant(
        grants: *anyopaque,
        session: [*:0]const u8,
        pane: [*:0]const u8,
    ) callconv(.c) u64;
    extern fn terminal_host_grant_revoke(
        grants: *anyopaque,
        session: [*:0]const u8,
        pane: [*:0]const u8,
        token: u64,
    ) callconv(.c) bool;

    extern fn terminal_host_launch_registry_new() callconv(.c) ?*anyopaque;
    extern fn terminal_host_launch_registry_cancel(registry: ?*anyopaque) callconv(.c) void;
    extern fn terminal_host_launch_registry_free(registry: ?*anyopaque) callconv(.c) void;
    extern fn terminal_host_launch_create(
        registry: *anyopaque,
        launch_id: [*:0]const u8,
        child_session: [*:0]const u8,
        ttl_ms: u32,
        nonce: [*]u8,
    ) callconv(.c) c_int;
    extern fn terminal_host_launch_set_foreground_group(
        registry: *anyopaque,
        launch_id: [*:0]const u8,
        foreground_pgid: i32,
    ) callconv(.c) c_int;
    extern fn terminal_host_launch_child_exited(
        registry: *anyopaque,
        launch_id: [*:0]const u8,
    ) callconv(.c) c_int;
    extern fn terminal_host_launch_attach(
        registry: *anyopaque,
        launch_id: [*:0]const u8,
        child_session: [*:0]const u8,
        nonce: [*:0]const u8,
        peer_pid: i32,
    ) callconv(.c) c_int;
    extern fn terminal_host_launch_wait_status(
        registry: *anyopaque,
        launch_id: [*:0]const u8,
        wait_ms: u32,
        status: *LaunchStatus,
    ) callconv(.c) c_int;
    extern fn terminal_host_launch_cancel(
        registry: *anyopaque,
        launch_id: [*:0]const u8,
    ) callconv(.c) c_int;

    extern fn terminal_host_dispatch_new(
        instance: [*:0]const u8,
        generation: u64,
        grants: *anyopaque,
        ops: *const DispatchOps,
        user_data: ?*anyopaque,
    ) callconv(.c) ?*anyopaque;
    extern fn terminal_host_dispatch_free(dispatch: ?*anyopaque) callconv(.c) void;

    extern fn terminal_host_gtk_bridge_new(
        context: ?*anyopaque,
        host_session: [*:0]const u8,
        host_ops: *const DispatchOps,
        user_data: ?*anyopaque,
        timeout_ms: c_uint,
    ) callconv(.c) ?*anyopaque;
    extern fn terminal_host_gtk_bridge_dispatch_ops(
        bridge: *anyopaque,
    ) callconv(.c) ?*const DispatchOps;
    extern fn terminal_host_gtk_bridge_cancel(bridge: ?*anyopaque) callconv(.c) void;
    extern fn terminal_host_gtk_bridge_free(bridge: ?*anyopaque) callconv(.c) void;

    extern fn terminal_host_server_start(
        socket_path: [*:0]const u8,
        attached_session: [*:0]const u8,
        dispatch: *anyopaque,
    ) callconv(.c) ?*anyopaque;
    extern fn terminal_host_server_stop(server: ?*anyopaque) callconv(.c) void;
};

/// Which GTK pane creation the request asked for.
pub const PaneKind = enum { tab, split, window };

/// Bounded plain-text capture returned by `Hooks.capture`.
pub const CaptureResult = struct {
    text: []u8,
    truncated: bool,
};

/// Callbacks implemented by the GTK layer. Every one runs on the main context.
pub const Hooks = struct {
    user_data: ?*anyopaque = null,
    /// Create a tab/split/window whose pane identity is `pane`.
    create: *const fn (?*anyopaque, PaneKind, []const u8) bool,
    /// Send text to the pane's PTY; false when the pane is gone or read-only.
    send_input: *const fn (?*anyopaque, []const u8, []const u8) bool,
    focus: *const fn (?*anyopaque, []const u8) void,
    close: *const fn (?*anyopaque, []const u8) bool,
    rename: *const fn (?*anyopaque, []const u8, []const u8) bool,
    /// Capture bounded plain text from the pane; caller frees `text` with `alloc`.
    capture: ?*const fn (?*anyopaque, Allocator, []const u8, usize, usize) ?CaptureResult = null,
};

/// Per-pane identity handed to the surface that adopted it.
pub const Binding = struct {
    pane_id: [:0]u8,
    token: u64,
    /// Set for launched fork tabs until the child proves attachment.
    launch_id: ?[:0]u8 = null,
    nonce: ?[:0]u8 = null,

    pub fn deinit(self: *Binding, alloc: Allocator) void {
        alloc.free(self.pane_id);
        if (self.launch_id) |id| alloc.free(id);
        if (self.nonce) |nonce| alloc.free(nonce);
        self.* = undefined;
    }
};

const PendingPane = struct {
    pane_id: [:0]u8,
    launch_id: [:0]u8,
    nonce: [:0]u8,
};

const PaneEntry = struct {
    pane_id: [:0]u8,
    token: u64,
    launch_id: ?[:0]u8 = null,
    /// True until the pane's PTY foreground group is recorded for the launch.
    launch_pending: bool = false,
};

const Event = struct {
    cursor: u64,
    name: []u8,
    pane: []u8,
};

/// Bounded in-memory event log served by `query_events`.
const EventLog = struct {
    const max_events = 64;

    events: std.ArrayListUnmanaged(Event) = .empty,
    next_cursor: u64 = 1,
    /// Cursor of the oldest retained event; older cursors require a resync.
    oldest_cursor: u64 = 1,

    fn deinit(self: *EventLog, alloc: Allocator) void {
        for (self.events.items) |event| {
            alloc.free(event.name);
            alloc.free(event.pane);
        }
        self.events.deinit(alloc);
    }

    fn push(self: *EventLog, alloc: Allocator, name: []const u8, pane: []const u8) void {
        const owned_name = alloc.dupe(u8, name) catch return;
        const owned_pane = alloc.dupe(u8, pane) catch {
            alloc.free(owned_name);
            return;
        };
        if (self.events.items.len >= max_events) {
            const dropped = self.events.orderedRemove(0);
            alloc.free(dropped.name);
            alloc.free(dropped.pane);
        }
        self.events.append(alloc, .{
            .cursor = self.next_cursor,
            .name = owned_name,
            .pane = owned_pane,
        }) catch {
            alloc.free(owned_name);
            alloc.free(owned_pane);
            return;
        };
        self.next_cursor += 1;
        if (self.events.items.len > 0) self.oldest_cursor = self.events.items[0].cursor;
    }
};

pub const Host = struct {
    alloc: Allocator,
    io: std.Io,
    hooks: Hooks,

    instance_id: [:0]u8,
    session_id: [:0]u8,
    generation: u64,
    socket_path: [:0]u8,
    socket_dir: [:0]u8,

    grants: ?*anyopaque = null,
    registry: ?*anyopaque = null,
    bridge: ?*anyopaque = null,
    dispatch: ?*anyopaque = null,
    server: ?*anyopaque = null,

    pane_seq: u64 = 1,
    events: EventLog = .{},

    /// Pane id -> entry. The server thread reads it (launch status), so every
    /// access is under `mutex`.
    panes: std.StringHashMapUnmanaged(PaneEntry) = .empty,
    /// GTK surface pointer -> pane id (borrowed from `panes`).
    surfaces: std.AutoHashMapUnmanaged(?*anyopaque, [:0]const u8) = .empty,
    /// Launches minted for panes the GTK layer has not created yet. Only
    /// touched from the main context (create_pane and child environment setup),
    /// because GTK serializes pane creation there.
    pending_panes: std.ArrayListUnmanaged(PendingPane) = .empty,
    mutex: std.Io.Mutex = .init,

    pub const env_socket = "ARXANT_TERMINAL_SOCKET";
    pub const env_instance = "ARXANT_TERMINAL_INSTANCE";
    pub const env_generation = "ARXANT_TERMINAL_GENERATION";
    pub const env_session = "ARXANT_TERMINAL_SESSION";
    pub const env_pane = "ARXANT_TERMINAL_PANE";
    pub const env_token = "ARXANT_TERMINAL_TOKEN";
    pub const env_launch_id = "ARXANT_TERMINAL_LAUNCH_ID";
    pub const env_launch_nonce = "ARXANT_TERMINAL_LAUNCH_NONCE";

    /// Every variable this host owns. Children strip all of them before the
    /// host-set values are applied, so an inherited identity never survives.
    pub const env_names = [_][]const u8{
        env_socket,
        env_instance,
        env_generation,
        env_session,
        env_pane,
        env_token,
        env_launch_id,
        env_launch_nonce,
    };

    /// Under the 30 s registry maximum so a host that stops polling still fails
    /// closed.
    const launch_ttl_ms: u32 = 15000;
    /// Bound for one GTK-facing callback before the caller is cancelled.
    const bridge_timeout_ms: c_uint = 5000;

    pub fn init(alloc: Allocator, hooks: Hooks) !*Host {
        const self = try alloc.create(Host);
        errdefer alloc.destroy(self);

        const io = global.io();
        const instance_id = try randomId(alloc, io, "inst");
        errdefer alloc.free(instance_id);
        const session_id = try randomId(alloc, io, "sess");
        errdefer alloc.free(session_id);
        // The socket name carries the instance id so a stale socket from a
        // crashed host that reused our PID cannot shadow this one.
        const paths = try privateSocketPath(alloc, global.environ(), instance_id);
        errdefer alloc.free(paths.path);
        errdefer alloc.free(paths.dir);

        self.* = .{
            .alloc = alloc,
            .io = io,
            .hooks = hooks,
            .instance_id = instance_id,
            .session_id = session_id,
            .generation = randomGeneration(io),
            .socket_path = paths.path,
            .socket_dir = paths.dir,
        };
        errdefer self.events.deinit(alloc);
        errdefer self.pending_panes.deinit(alloc);
        errdefer self.panes.deinit(alloc);
        errdefer self.surfaces.deinit(alloc);

        self.grants = host_c.terminal_host_grants_new(
            self.instance_id.ptr,
            geteuid(),
            self.generation,
        ) orelse return error.OutOfMemory;
        errdefer host_c.terminal_host_grants_free(self.grants);

        self.registry = host_c.terminal_host_launch_registry_new() orelse
            return error.OutOfMemory;
        errdefer host_c.terminal_host_launch_registry_free(self.registry);

        const host_ops: DispatchOps = .{
            .cancel_active = onCancelActive,
            .hello = onHello,
            .attach_launch = onAttachLaunch,
            .launch_status = onLaunchStatus,
            .create_tab = true,
            .create_split = true,
            .create_window = true,
            .create_pane = onCreatePane,
            .control_pane = onControlPane,
            .send_input = onSendInput,
            .capture = onCapture,
            .set_status = onSetStatus,
            .query_events = onQueryEvents,
        };

        const context: ?*anyopaque = @ptrCast(glib.MainContext.default());
        self.bridge = host_c.terminal_host_gtk_bridge_new(
            context,
            self.session_id.ptr,
            &host_ops,
            self,
            bridge_timeout_ms,
        ) orelse return error.OutOfMemory;
        errdefer host_c.terminal_host_gtk_bridge_free(self.bridge);

        const dispatch_ops = host_c.terminal_host_gtk_bridge_dispatch_ops(self.bridge.?) orelse
            return error.Unsupported;

        // The bridge is the dispatch user data: its callbacks marshal to the
        // main context and expect the bridge handle.
        self.dispatch = host_c.terminal_host_dispatch_new(
            self.instance_id.ptr,
            self.generation,
            self.grants.?,
            dispatch_ops,
            self.bridge,
        ) orelse return error.OutOfMemory;
        errdefer host_c.terminal_host_dispatch_free(self.dispatch);

        self.server = host_c.terminal_host_server_start(
            self.socket_path.ptr,
            self.session_id.ptr,
            self.dispatch.?,
        ) orelse return error.SocketUnavailable;

        log.info("arxant terminal host listening socket={s} instance={s} generation={}", .{
            self.socket_path,
            self.instance_id,
            self.generation,
        });
        return self;
    }

    pub fn deinit(self: *Host) void {
        const alloc = self.alloc;

        // The server is the only producer of dispatch calls, so it stops first.
        host_c.terminal_host_server_stop(self.server);
        self.server = null;
        host_c.terminal_host_gtk_bridge_cancel(self.bridge);
        host_c.terminal_host_launch_registry_cancel(self.registry);
        host_c.terminal_host_dispatch_free(self.dispatch);
        self.dispatch = null;
        host_c.terminal_host_gtk_bridge_free(self.bridge);
        self.bridge = null;
        host_c.terminal_host_launch_registry_free(self.registry);
        self.registry = null;
        host_c.terminal_host_grants_free(self.grants);
        self.grants = null;

        for (self.pending_panes.items) |pending| {
            alloc.free(pending.pane_id);
            alloc.free(pending.launch_id);
            alloc.free(pending.nonce);
        }
        self.pending_panes.deinit(alloc);
        var it = self.panes.iterator();
        while (it.next()) |entry| {
            alloc.free(entry.value_ptr.pane_id);
            if (entry.value_ptr.launch_id) |id| alloc.free(id);
        }
        self.panes.deinit(alloc);
        self.surfaces.deinit(alloc);
        self.events.deinit(alloc);

        _ = rmdir(self.socket_dir.ptr);
        alloc.free(self.instance_id);
        alloc.free(self.session_id);
        alloc.free(self.socket_path);
        alloc.free(self.socket_dir);
        alloc.destroy(self);
    }

    fn lock(self: *Host) void {
        self.mutex.lockUncancelable(self.io);
    }

    fn unlock(self: *Host) void {
        self.mutex.unlock(self.io);
    }

    //---------------------------------------------------------------
    // Pane identity

    fn nextPaneId(self: *Host) ![:0]u8 {
        const id = try self.alloc.printSentinel("pane-{d}", .{self.pane_seq}, 0);
        self.pane_seq += 1;
        return id;
    }

    /// Register a launch for a pane the GTK layer is about to create. The new
    /// surface adopts the launch when it builds its child environment.
    pub fn reserveLaunchPane(self: *Host, launch_id: []const u8, nonce: []const u8) ![]const u8 {
        const pane_id = try self.nextPaneId();
        errdefer self.alloc.free(pane_id);
        const owned_launch = try self.alloc.dupeSentinel(u8, launch_id, 0);
        errdefer self.alloc.free(owned_launch);
        const owned_nonce = try self.alloc.dupeSentinel(u8, nonce, 0);
        errdefer self.alloc.free(owned_nonce);

        try self.pending_panes.append(self.alloc, .{
            .pane_id = pane_id,
            .launch_id = owned_launch,
            .nonce = owned_nonce,
        });
        return pane_id;
    }

    /// Bind a GTK surface to a pane identity, taking over a reserved launch if
    /// one is queued. Called on the main context before the PTY is spawned.
    pub fn adoptPane(self: *Host, surface: ?*anyopaque) !Binding {
        self.lock();
        if (self.surfaces.get(surface)) |pane_id| {
            const binding = self.bindingForLocked(pane_id) orelse {
                self.unlock();
                return error.OutOfMemory;
            };
            self.unlock();
            return binding;
        }
        self.unlock();

        var launch_id: ?[:0]u8 = null;
        var nonce: ?[:0]u8 = null;
        var pane_id: [:0]u8 = undefined;
        if (self.pending_panes.items.len > 0) {
            const pending = self.pending_panes.orderedRemove(0);
            pane_id = pending.pane_id;
            launch_id = pending.launch_id;
            nonce = pending.nonce;
        } else {
            pane_id = try self.nextPaneId();
        }
        errdefer self.alloc.free(pane_id);
        errdefer if (launch_id) |id| self.alloc.free(id);
        errdefer if (nonce) |value| self.alloc.free(value);

        const token = host_c.terminal_host_grant(
            self.grants.?,
            self.session_id.ptr,
            pane_id.ptr,
        );
        if (token == 0) {
            log.warn("terminal_host_grant refused pane={s}", .{pane_id});
            return error.GrantRefused;
        }

        const binding_pane_id = try self.alloc.dupeSentinel(u8, pane_id, 0);
        errdefer self.alloc.free(binding_pane_id);
        const binding_launch_id: ?[:0]u8 = if (launch_id) |id|
            try self.alloc.dupeSentinel(u8, id, 0)
        else
            null;
        errdefer if (binding_launch_id) |id| self.alloc.free(id);

        self.lock();
        self.panes.put(self.alloc, pane_id, .{
            .pane_id = pane_id,
            .token = token,
            .launch_id = launch_id,
            .launch_pending = launch_id != null,
        }) catch |err| {
            self.unlock();
            return err;
        };
        self.surfaces.put(self.alloc, surface, pane_id) catch |err| {
            _ = self.panes.remove(pane_id);
            self.unlock();
            return err;
        };
        self.unlock();

        if (launch_id != null) self.events.push(self.alloc, "launch_requested", pane_id);

        return .{
            .pane_id = binding_pane_id,
            .token = token,
            .launch_id = binding_launch_id,
            .nonce = nonce,
        };
    }

    fn bindingForLocked(self: *Host, pane_id: [:0]const u8) ?Binding {
        const entry = self.panes.get(pane_id) orelse return null;
        const owned_pane = self.alloc.dupeSentinel(u8, entry.pane_id, 0) catch return null;
        errdefer self.alloc.free(owned_pane);
        return .{
            .pane_id = owned_pane,
            .token = entry.token,
            .launch_id = if (entry.launch_id) |id|
                self.alloc.dupeSentinel(u8, id, 0) catch return null
            else
                null,
        };
    }

    /// Drop a pane on surface teardown and revoke its grant, so a stale token
    /// cannot address a reused pane id.
    pub fn releasePane(self: *Host, surface: ?*anyopaque) void {
        self.lock();
        const surface_entry = self.surfaces.fetchRemove(surface) orelse {
            self.unlock();
            return;
        };
        const pane_id = surface_entry.value;
        const entry = self.panes.fetchRemove(pane_id);
        self.unlock();

        if (entry) |removed| {
            _ = host_c.terminal_host_grant_revoke(
                self.grants.?,
                self.session_id.ptr,
                removed.value.pane_id.ptr,
                removed.value.token,
            );
            if (removed.value.launch_id) |id| self.alloc.free(id);
            self.alloc.free(removed.value.pane_id);
        }
    }

    /// Drop a reserved pane whose GTK creation was refused.
    pub fn dropReservedPane(self: *Host, pane_id: []const u8) void {
        for (self.pending_panes.items, 0..) |pending, index| {
            if (!std.mem.eql(u8, pending.pane_id, pane_id)) continue;
            const removed = self.pending_panes.orderedRemove(index);
            self.alloc.free(removed.pane_id);
            self.alloc.free(removed.launch_id);
            self.alloc.free(removed.nonce);
            return;
        }
    }

    /// Pane id bound to a surface, borrowed.
    pub fn paneForSurface(self: *Host, surface: ?*anyopaque) ?[:0]const u8 {
        self.lock();
        defer self.unlock();
        return self.surfaces.get(surface);
    }

    //---------------------------------------------------------------
    // Child environment

    /// Export the identity a child PTY needs. `binding` is the surface's own
    /// pane identity, so a pane can only ever address itself.
    pub fn putEnv(self: *Host, env: *std.process.Environ.Map, binding: *const Binding) !void {
        var scratch: [24]u8 = undefined;
        const generation = try std.fmt.bufPrint(&scratch, "{d}", .{self.generation});
        var token_scratch: [24]u8 = undefined;
        const token = try std.fmt.bufPrint(&token_scratch, "{d}", .{binding.token});

        try env.put(env_socket, self.socket_path);
        try env.put(env_instance, self.instance_id);
        try env.put(env_generation, generation);
        try env.put(env_session, self.session_id);
        try env.put(env_pane, binding.pane_id);
        try env.put(env_token, token);

        if (binding.launch_id) |launch_id| {
            try env.put(env_launch_id, launch_id);
        } else {
            _ = env.orderedRemove(env_launch_id);
        }
        if (binding.nonce) |nonce| {
            try env.put(env_launch_nonce, nonce);
        } else {
            _ = env.orderedRemove(env_launch_nonce);
        }
    }

    //---------------------------------------------------------------
    // Launch handshake

    /// Record the pane's PTY foreground process group for its pending launch.
    /// Safe to call repeatedly; it is a no-op once recorded.
    pub fn registerForegroundGroup(self: *Host, surface: ?*anyopaque, pgid: u32) void {
        if (pgid == 0) return;
        const registry = self.registry orelse return;

        self.lock();
        const pane_id = self.surfaces.get(surface) orelse {
            self.unlock();
            return;
        };
        const entry = self.panes.getPtr(pane_id) orelse {
            self.unlock();
            return;
        };
        if (!entry.launch_pending) {
            self.unlock();
            return;
        }
        const launch_id = entry.launch_id orelse {
            self.unlock();
            return;
        };
        const owned = self.alloc.dupeSentinel(u8, launch_id, 0) catch {
            self.unlock();
            return;
        };
        self.unlock();
        defer self.alloc.free(owned);

        const rc = host_c.terminal_host_launch_set_foreground_group(
            registry,
            owned.ptr,
            @intCast(pgid),
        );

        self.lock();
        if (self.panes.getPtr(pane_id)) |live| live.launch_pending = false;
        self.unlock();

        if (rc != 0) {
            log.debug("launch {s} no longer accepts a foreground group", .{owned});
        } else {
            log.debug("launch {s} recorded foreground pgid={d}", .{ owned, pgid });
        }
    }

    /// True while the surface's launch still needs its foreground process
    /// group, so the GTK layer knows whether a PTY poll is worthwhile.
    pub fn launchNeedsForegroundGroup(self: *Host, surface: ?*anyopaque) bool {
        self.lock();
        defer self.unlock();
        const pane_id = self.surfaces.get(surface) orelse return false;
        const entry = self.panes.get(pane_id) orelse return false;
        return entry.launch_pending;
    }

    /// Fail a pending launch closed when the pane's child exits before the child
    /// attached, instead of waiting for the launch TTL.
    pub fn childExited(self: *Host, surface: ?*anyopaque) void {
        const registry = self.registry orelse return;

        self.lock();
        const pane_id = self.surfaces.get(surface) orelse {
            self.unlock();
            return;
        };
        const entry = self.panes.getPtr(pane_id) orelse {
            self.unlock();
            return;
        };
        const pending = entry.launch_pending;
        const launch_id = entry.launch_id;
        if (launch_id != null) entry.launch_pending = false;
        const owned = if (launch_id) |id| self.alloc.dupeSentinel(u8, id, 0) catch null else null;
        const owned_pane = self.alloc.dupeSentinel(u8, pane_id, 0) catch null;
        self.unlock();

        self.events.push(self.alloc, "child_exited", pane_id);

        const id = owned orelse {
            if (owned_pane) |value| self.alloc.free(value);
            return;
        };
        defer self.alloc.free(id);
        defer if (owned_pane) |value| self.alloc.free(value);

        if (host_c.terminal_host_launch_child_exited(registry, id.ptr) == 0) {
            if (pending) log.info("launch {s} failed closed on early child exit", .{id});
        } else {
            log.debug("launch {s} was not pending at child exit", .{id});
        }
    }

    //---------------------------------------------------------------
    // Dispatch callbacks

    fn userData(data: ?*anyopaque) *Host {
        return @ptrCast(@alignCast(data.?));
    }

    /// The dispatcher frees `code`/`msg` with `free()`, so the literals must be
    /// copied into C memory.
    fn fail(
        out_code: *?[*:0]u8,
        out_msg: *?[*:0]u8,
        code: []const u8,
        msg: []const u8,
    ) c_int {
        copyToC(out_code, code);
        copyToC(out_msg, msg);
        return -1;
    }

    fn copyToC(out: *?[*:0]u8, value: []const u8) void {
        const raw = malloc(value.len + 1) orelse return;
        const bytes: [*]u8 = @ptrCast(raw);
        @memcpy(bytes[0..value.len], value);
        bytes[value.len] = 0;
        out.* = @ptrCast(bytes);
    }

    fn onCancelActive(data: ?*anyopaque) callconv(.c) void {
        // The bridge owns cancellation of its own in-flight calls; the host has
        // no additional blocking operation to interrupt.
        _ = data;
    }

    fn onHello(
        data: ?*anyopaque,
        out_result: *?*json.Json,
        out_code: *?[*:0]u8,
        out_msg: *?[*:0]u8,
    ) callconv(.c) c_int {
        _ = out_code;
        _ = out_msg;
        const self = userData(data);

        var operations = json.Builder.array();
        for ([_][]const u8{
            "hello",
            "attach_launch",
            "launch_status",
            "create_tab",
            "create_split",
            "create_window",
            "focus",
            "rename",
            "close",
            "send_input",
            "capture",
            "set_status",
            "query_events",
        }) |name| {
            operations = operations.append(json.string(name));
            if (!operations.ok()) return -1;
        }

        const result = json.Builder.object()
            .set("instance", json.string(self.instance_id))
            .set("generation", json.json_integer(@intCast(self.generation)))
            .set("protocol_version", json.json_integer(1))
            .set("host", json.string("gtk"))
            .set("operations", operations.release());
        out_result.* = result.release() orelse return -1;
        return 0;
    }

    fn onAttachLaunch(
        data: ?*anyopaque,
        launch_id: [*:0]const u8,
        child_session: [*:0]const u8,
        nonce: [*:0]const u8,
        peer_pid: i32,
        out_result: *?*json.Json,
        out_code: *?[*:0]u8,
        out_msg: *?[*:0]u8,
    ) callconv(.c) c_int {
        const self = userData(data);
        const registry = self.registry orelse return fail(
            out_code,
            out_msg,
            "unsupported_operation",
            "no launch registry",
        );

        // Runs on the server thread: only the launch registry may be touched.
        if (host_c.terminal_host_launch_attach(
            registry,
            launch_id,
            child_session,
            nonce,
            peer_pid,
        ) != 0) {
            return fail(
                out_code,
                out_msg,
                "attach_rejected",
                "launch, child session, nonce or foreground group did not match",
            );
        }

        const result = json.Builder.object()
            .set("launch_id", json.string(std.mem.span(launch_id)))
            .set("child_session", json.string(std.mem.span(child_session)))
            .set("attachment_status", json.string("attached"))
            .set("attached_session", json.string(std.mem.span(child_session)));
        out_result.* = result.release() orelse return -1;
        return 0;
    }

    fn onLaunchStatus(
        data: ?*anyopaque,
        launch_id: [*:0]const u8,
        wait_ms: u32,
        out_result: *?*json.Json,
        out_code: *?[*:0]u8,
        out_msg: *?[*:0]u8,
    ) callconv(.c) c_int {
        const self = userData(data);
        const registry = self.registry orelse return fail(
            out_code,
            out_msg,
            "unsupported_operation",
            "no launch registry",
        );

        var status: LaunchStatus = std.mem.zeroes(LaunchStatus);
        if (host_c.terminal_host_launch_wait_status(registry, launch_id, wait_ms, &status) != 0) {
            return fail(out_code, out_msg, "launch_unknown", "unknown launch id");
        }

        const state: LaunchState = @enumFromInt(status.state);
        const attachment: []const u8 = switch (state) {
            .pending => "pending",
            .attached => "attached",
            .expired => "expired",
            .cancelled => "cancelled",
        };
        const child_session = std.mem.sliceTo(&status.child_session, 0);
        const attached_session = std.mem.sliceTo(&status.attached_session, 0);

        var result = json.Builder.object()
            .set("launch_id", json.string(std.mem.span(launch_id)))
            .set("child_session", json.string(child_session))
            .set("attachment_status", json.string(attachment));
        // `attached_session` is only reported after verified attachment.
        if (state == .attached and attached_session.len > 0) {
            result = result.set("attached_session", json.string(attached_session));
        }
        out_result.* = result.release() orelse return -1;
        return 0;
    }

    fn onCreatePane(
        data: ?*anyopaque,
        session: [*:0]const u8,
        pane: [*:0]const u8,
        op: [*:0]const u8,
        args: *const json.Json,
        out_result: *?*json.Json,
        out_code: *?[*:0]u8,
        out_msg: *?[*:0]u8,
    ) callconv(.c) c_int {
        _ = session;
        _ = pane;
        const self = userData(data);

        const method = std.mem.span(op);
        const kind: PaneKind = if (std.mem.eql(u8, method, "create_tab"))
            .tab
        else if (std.mem.eql(u8, method, "create_split"))
            .split
        else if (std.mem.eql(u8, method, "create_window"))
            .window
        else
            return fail(out_code, out_msg, "unsupported_operation", "unknown pane creation");

        const launch_node = json.json_object_get(args, "launch_id");
        const child_node = json.json_object_get(args, "child_session");
        if (json.json_is_string(launch_node) == 0 or json.json_is_string(child_node) == 0)
            return fail(
                out_code,
                out_msg,
                "invalid_launch_params",
                "create_pane requires launch_id and child_session",
            );

        const launch_value = json.json_string_value(launch_node.?) orelse return fail(
            out_code,
            out_msg,
            "invalid_launch_params",
            "launch_id must be a string",
        );
        const child_value = json.json_string_value(child_node.?) orelse return fail(
            out_code,
            out_msg,
            "invalid_launch_params",
            "child_session must be a string",
        );
        const launch_id = std.mem.span(launch_value);
        const child_session = std.mem.span(child_value);
        if (launch_id.len == 0 or launch_id.len >= 128 or
            child_session.len == 0 or child_session.len >= 128)
            return fail(out_code, out_msg, "invalid_launch_params", "launch identity is invalid");

        const registry = self.registry orelse return fail(
            out_code,
            out_msg,
            "unsupported_operation",
            "no launch registry",
        );

        // Reserve the nonce before the pane exists, so an early child exit
        // always finds a pending launch to fail closed.
        var nonce_buf: [66]u8 = std.mem.zeroes([66]u8);
        const launch_z = self.alloc.dupeSentinel(u8, launch_id, 0) catch return -1;
        defer self.alloc.free(launch_z);
        const child_z = self.alloc.dupeSentinel(u8, child_session, 0) catch return -1;
        defer self.alloc.free(child_z);

        if (host_c.terminal_host_launch_create(
            registry,
            launch_z.ptr,
            child_z.ptr,
            launch_ttl_ms,
            &nonce_buf,
        ) != 0) {
            return fail(out_code, out_msg, "launch_conflict", "launch id already exists");
        }
        const nonce = std.mem.sliceTo(&nonce_buf, 0);

        const pane_id = self.reserveLaunchPane(launch_id, nonce) catch {
            _ = host_c.terminal_host_launch_cancel(registry, launch_z.ptr);
            return -1;
        };

        if (!self.hooks.create(self.hooks.user_data, kind, pane_id)) {
            self.dropReservedPane(pane_id);
            _ = host_c.terminal_host_launch_cancel(registry, launch_z.ptr);
            return fail(out_code, out_msg, "surface_create_failed", "GTK refused the new pane");
        }

        const result = json.Builder.object()
            .set("launch_id", json.string(launch_id))
            .set("child_session", json.string(child_session))
            .set("pane", json.string(pane_id))
            .set("surface_status", json.string("created"))
            .set("attachment_status", json.string("pending"))
            .set("nonce", json.string(nonce));
        out_result.* = result.release() orelse return -1;
        return 0;
    }

    fn onControlPane(
        data: ?*anyopaque,
        session: [*:0]const u8,
        pane: [*:0]const u8,
        op: [*:0]const u8,
        args: *const json.Json,
        out_result: *?*json.Json,
        out_code: *?[*:0]u8,
        out_msg: *?[*:0]u8,
    ) callconv(.c) c_int {
        _ = session;
        const self = userData(data);
        const hooks = self.hooks;
        const pane_id = std.mem.span(pane);
        const method = std.mem.span(op);

        if (std.mem.eql(u8, method, "focus")) {
            hooks.focus(hooks.user_data, pane_id);
        } else if (std.mem.eql(u8, method, "close")) {
            if (!hooks.close(hooks.user_data, pane_id))
                return fail(out_code, out_msg, "close_rejected", "pane refused to close");
        } else if (std.mem.eql(u8, method, "rename")) {
            const title_node = json.json_object_get(args, "title");
            const title = if (json.json_is_string(title_node) != 0)
                if (json.json_string_value(title_node.?)) |value| std.mem.span(value) else ""
            else
                "";
            if (!hooks.rename(hooks.user_data, pane_id, title))
                return fail(out_code, out_msg, "rename_rejected", "pane has no title");
        } else {
            // `resize_split` stays unadvertised: a split is addressed by tree
            // position, not by pane id, so pane-scoped resizing would be a
            // wrong answer rather than an unsupported one.
            return fail(
                out_code,
                out_msg,
                "unsupported_operation",
                "unrecognized pane control",
            );
        }

        const result = json.Builder.object().set("pane", json.string(pane_id));
        out_result.* = result.release() orelse return -1;
        return 0;
    }

    fn onSendInput(
        data: ?*anyopaque,
        session: [*:0]const u8,
        pane: [*:0]const u8,
        args: *const json.Json,
        out_result: *?*json.Json,
        out_code: *?[*:0]u8,
        out_msg: *?[*:0]u8,
    ) callconv(.c) c_int {
        _ = session;
        const self = userData(data);
        const hooks = self.hooks;

        const text_node = json.json_object_get(args, "text");
        if (json.json_is_string(text_node) == 0)
            return fail(out_code, out_msg, "invalid_params", "send_input requires text");
        const text_value = json.json_string_value(text_node.?) orelse return fail(
            out_code,
            out_msg,
            "invalid_params",
            "text must be a string",
        );
        const text = std.mem.span(text_value);
        const pane_id = std.mem.span(pane);

        if (!hooks.send_input(hooks.user_data, pane_id, text))
            return fail(out_code, out_msg, "input_rejected", "pane is not accepting input");

        const result = json.Builder.object()
            .set("pane", json.string(pane_id))
            .set("bytes", json.json_integer(@intCast(text.len)));
        out_result.* = result.release() orelse return -1;
        return 0;
    }

    const default_capture_scrollback: usize = 4096;
    const max_capture_scrollback: i64 = 60000;
    const default_capture_bytes: usize = 56000;
    const max_capture_bytes: i64 = 56000;

    fn parseCaptureLimit(
        args: *const json.Json,
        key: [*:0]const u8,
        default_value: usize,
        min_value: i64,
        max_value: i64,
        out_code: *?[*:0]u8,
        out_msg: *?[*:0]u8,
    ) ?usize {
        const node = json.json_object_get(args, key) orelse return default_value;
        if (json.json_is_null(node)) return default_value;
        if (!json.json_is_integer(node)) {
            _ = fail(out_code, out_msg, "invalid_params", "capture limit must be an integer");
            return null;
        }
        const value = json.json_integer_value(node);
        return @intCast(std.math.clamp(value, min_value, max_value));
    }

    fn onCapture(
        data: ?*anyopaque,
        session: [*:0]const u8,
        pane: [*:0]const u8,
        args: *const json.Json,
        out_result: *?*json.Json,
        out_code: *?[*:0]u8,
        out_msg: *?[*:0]u8,
    ) callconv(.c) c_int {
        _ = session;
        const self = userData(data);
        const hooks = self.hooks;

        const capture_fn = hooks.capture orelse return fail(
            out_code,
            out_msg,
            "unsupported_operation",
            "capture is unavailable",
        );

        const scrollback = parseCaptureLimit(
            args,
            "scrollback",
            default_capture_scrollback,
            1,
            max_capture_scrollback,
            out_code,
            out_msg,
        ) orelse return -1;
        const max_bytes = parseCaptureLimit(
            args,
            "max_bytes",
            default_capture_bytes,
            1,
            max_capture_bytes,
            out_code,
            out_msg,
        ) orelse return -1;

        const pane_id = std.mem.span(pane);
        const captured = capture_fn(
            hooks.user_data,
            self.alloc,
            pane_id,
            scrollback,
            max_bytes,
        ) orelse return fail(
            out_code,
            out_msg,
            "capture_failed",
            "unable to capture pane",
        );
        defer self.alloc.free(captured.text);

        const result = json.Builder.object()
            .set("pane", json.string(pane_id))
            .set("text", json.string(captured.text))
            .set("bytes", json.json_integer(@intCast(captured.text.len)))
            .set("truncated", if (captured.truncated) json.json_true() else json.json_false());
        out_result.* = result.release() orelse return fail(
            out_code,
            out_msg,
            "capture_failed",
            "unable to encode captured text",
        );
        return 0;
    }

    fn onSetStatus(
        data: ?*anyopaque,
        session: [*:0]const u8,
        pane: [*:0]const u8,
        args: *const json.Json,
        out_result: *?*json.Json,
        out_code: *?[*:0]u8,
        out_msg: *?[*:0]u8,
    ) callconv(.c) c_int {
        _ = data;
        _ = session;
        _ = out_code;
        _ = out_msg;

        const status_node = json.json_object_get(args, "status");
        const status = if (json.json_is_string(status_node) != 0)
            if (json.json_string_value(status_node.?)) |value| std.mem.span(value) else ""
        else
            "";
        const result = json.Builder.object()
            .set("pane", json.string(std.mem.span(pane)))
            .set("status", json.string(status));
        out_result.* = result.release() orelse return -1;
        return 0;
    }

    fn onQueryEvents(
        data: ?*anyopaque,
        session: [*:0]const u8,
        pane: [*:0]const u8,
        cursor: u64,
        limit: usize,
        out_result: *?*json.Json,
        out_code: *?[*:0]u8,
        out_msg: *?[*:0]u8,
    ) callconv(.c) c_int {
        _ = session;
        _ = out_code;
        _ = out_msg;
        const self = userData(data);
        const pane_filter = std.mem.span(pane);

        var events = json.Builder.array();
        var emitted: usize = 0;
        var next_cursor = cursor;
        var has_more = false;

        for (self.events.events.items) |event| {
            if (event.cursor <= cursor) continue;
            if (pane_filter.len > 0 and !std.mem.eql(u8, event.pane, pane_filter)) {
                next_cursor = event.cursor;
                continue;
            }
            if (emitted == limit) {
                has_more = true;
                break;
            }
            const encoded = json.Builder.object()
                .set("cursor", json.json_integer(@intCast(event.cursor)))
                .set("name", json.string(event.name))
                .set("pane", json.string(event.pane));
            events = events.append(encoded.release());
            if (!events.ok()) return -1;
            next_cursor = event.cursor;
            emitted += 1;
        }

        // A cursor behind the retained window must be told to resync: the page
        // stays empty and final, and carries the cursor to adopt.
        const resync = cursor != 0 and cursor +% 1 < self.events.oldest_cursor;
        const result = if (resync) blk: {
            events.discard();
            break :blk json.Builder.object()
                .set("events", json.Builder.array().release())
                .set("next_cursor", json.json_integer(@intCast(self.events.oldest_cursor)))
                .set("has_more", json.json_false())
                .set("resync_required", json.json_true());
        } else json.Builder.object()
            .set("events", events.release())
            .set("next_cursor", json.json_integer(@intCast(next_cursor)))
            .set("has_more", if (has_more) json.json_true() else json.json_false());

        out_result.* = result.release() orelse return -1;
        return 0;
    }
};

//---------------------------------------------------------------
// Helpers

/// Mint a random lowercase identifier for the host instance or attached
/// session. Never derived from the environment or a request.
fn randomId(alloc: Allocator, io: std.Io, prefix: []const u8) ![:0]u8 {
    var bytes: [8]u8 = undefined;
    const rng_impl: std.Random.IoSource = .{ .io = io };
    rng_impl.interface().bytes(&bytes);
    return alloc.printSentinel("{s}-{x}{x}", .{ prefix, bytes[0..4].*, bytes[4..8].* }, 0);
}

/// A nonzero generation for the grant table and dispatch. Dispatch requires
/// 1..LLONG_MAX.
fn randomGeneration(io: std.Io) u64 {
    var bytes: [8]u8 = undefined;
    const rng_impl: std.Random.IoSource = .{ .io = io };
    rng_impl.interface().bytes(&bytes);
    var value: u64 = @bitCast(bytes);
    value &= 0x7fff_ffff_ffff_ffff;
    return if (value == 0) 1 else value;
}

const SocketPath = struct { path: [:0]u8, dir: [:0]u8 };

/// Private socket path under the user runtime directory. The directory is
/// created 0700 and re-verified with chmod; `terminal_host_listen` refuses a
/// socket outside a private directory, so a shared runtime dir must fail here
/// rather than silently exposing pane grants.
fn privateSocketPath(
    alloc: Allocator,
    environ: std.process.Environ,
    instance_id: []const u8,
) !SocketPath {
    const runtime = environ.getPosix("XDG_RUNTIME_DIR") orelse return error.NoRuntimeDir;
    if (runtime.len == 0 or runtime[0] != '/') return error.NoRuntimeDir;

    const dir = try alloc.printSentinel("{s}/arxant-terminal", .{runtime}, 0);
    errdefer alloc.free(dir);

    // EEXIST is expected on reuse; the chmod below proves the directory exists
    // and that we may restrict it.
    _ = mkdir(dir.ptr, 0o700);
    if (chmod(dir.ptr, 0o700) != 0) {
        log.warn("host socket directory is unavailable: {s}", .{dir});
        return error.NoRuntimeDir;
    }

    const path = try alloc.printSentinel("{s}/host-{d}-{s}.sock", .{
        dir,
        getpid(),
        instance_id,
    }, 0);
    return .{ .path = path, .dir = dir };
}
