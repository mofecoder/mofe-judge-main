// 実行時の GC ヒープの上限（DOTNET_GCHeapHardLimit）が問題のメモリ上限に追従するか。stdin はメモリ上限のバイト数。
// TotalAvailableMemoryBytes はハードリミットがあればその値なので、上限の 90〜100% を OK にする。実測値を出す（範囲内なら `OK <バイト数>`、外なら `NG <バイト数>`）。
var limit = long.Parse(Console.ReadLine()!.Trim());
GC.Collect();
var max = GC.GetGCMemoryInfo().TotalAvailableMemoryBytes;
Console.WriteLine($"{(max >= limit / 100 * 90 && max <= limit ? "OK" : "NG")} {max}");
