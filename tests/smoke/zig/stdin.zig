const std = @import("std");

pub fn main(init: std.process.Init) !void {
    var in_buf: [4096]u8 = undefined;
    var r: std.Io.File.Reader = .init(.stdin(), init.io, &in_buf);
    var out_buf: [256]u8 = undefined;
    var w: std.Io.File.Writer = .init(.stdout(), init.io, &out_buf);

    const line = (try r.interface.takeDelimiter('\n')).?;
    var it = std.mem.tokenizeScalar(u8, line, ' ');
    const a = try std.fmt.parseInt(i64, it.next().?, 10);
    const b = try std.fmt.parseInt(i64, it.next().?, 10);
    const s = (try r.interface.takeDelimiter('\n')).?;
    try w.interface.print("{d}\n{s}\n", .{ a + b, s });
    try w.interface.flush();
}
