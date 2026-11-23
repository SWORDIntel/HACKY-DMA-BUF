//! Frame lifecycle wrapper for ARXANT backend.
const Self = @This();

const std = @import("std");
const Renderer = @import("../generic.zig").Renderer(Arxant);
const Arxant = @import("../Arxant.zig");
const Target = @import("Target.zig");
const RenderPass = @import("RenderPass.zig");
const Health = @import("../../renderer.zig").Health;

const log = std.log.scoped(.arxant);

pub const Options = struct {
    submitted: bool = true,
};

renderer: *Renderer,
target: *Target,
submitted: bool = true,

pub fn begin(
    opts: Options,
    renderer: *Renderer,
    target: *Target,
) !Self {
    return .{
        .renderer = renderer,
        .target = target,
        .submitted = opts.submitted,
    };
}

pub inline fn renderPass(
    self: *const Self,
    attachments: []const RenderPass.Options.Attachment,
) RenderPass {
    _ = self;
    return RenderPass.begin(.{ .attachments = attachments });
}

pub fn complete(self: *const Self, sync: bool) void {
    _ = sync;

    var health: Health = .healthy;
    if (self.submitted) {
        if (self.renderer.api.present(
            self.target.*,
            self.renderer.presentationHealth(),
        )) |frame| {
            self.renderer.pushFrame(frame);
            _ = self.renderer.surface_mailbox.push(.redraw, .{ .forever = {} });
        } else |err| switch (err) {
            error.NotReady => {},
            else => {
                log.warn("failed to present arxant render target: err={}", .{err});
                health = .unhealthy;
            },
        }
    }

    self.renderer.frameCompleted(health);
}
