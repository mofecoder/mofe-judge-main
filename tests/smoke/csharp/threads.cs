// 4スレッドが1コアでも正しく終わること（procLimit と cpuSetLimit）。
int done = 0;
var ts = Enumerable.Range(0, 4).Select(_ => new Thread(() =>
{
    long s = 0;
    for (int j = 0; j < 10000000; j++) s += j;
    if (s > 0) Interlocked.Increment(ref done);
})).ToList();
ts.ForEach(t => t.Start());
ts.ForEach(t => t.Join());
Console.WriteLine($"{done} ok");
