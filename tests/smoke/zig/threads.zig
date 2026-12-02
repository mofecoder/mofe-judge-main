// 4スレッドが1コアでも正しく終わること（procLimit と cpuSetLimit）。
const std = @import("std");

fn work(done: *std.atomic.Value(u32)) void {
    var s: u64 = 0;
    var j: u64 = 0;
    while (j < 10_000_000) : (j += 1) {
        std.mem.doNotOptimizeAway(&s);
        s += j;
    }
    if (s > 0) _ = done.fetchAdd(1, .monotonic);
}

pub fn main(init: std.process.Init) !void {
    var done = std.atomic.Value(u32).init(0);
    var ts: [4]std.Thread = undefined;
    for (&ts) |*t| t.* = try std.Thread.spawn(.{}, work, .{&done});
    for (ts) |t| t.join();
    var buf: [64]u8 = undefined;
    var w: std.Io.File.Writer = .init(.stdout(), init.io, &buf);
    try w.interface.print("{d} ok\n", .{done.load(.monotonic)});
    try w.interface.flush();
}
