// 10^6 段の再帰（stackLimit が効いていること）。volatile で最適化による再帰の除去を防ぐ。
const std = @import("std");

fn f(n: i64) i64 {
    var pad: [64]u8 = undefined;
    const p: *volatile u8 = &pad[0];
    p.* = @truncate(@as(u64, @bitCast(n)));
    if (n == 0) return p.*;
    return n + f(n - 1) + p.* - @as(i64, @as(u8, @truncate(@as(u64, @bitCast(n)))));
}

pub fn main(init: std.process.Init) !void {
    var buf: [64]u8 = undefined;
    var w: std.Io.File.Writer = .init(.stdout(), init.io, &buf);
    try w.interface.print("{d}\n", .{f(1_000_000)});
    try w.interface.flush();
}
