// 10^6 段の再帰（メインスレッドのスタックは stackLimit に従う）。ac-library-csharp が使えることも確かめる。
using AtCoder;

var d = new Dsu(2);
d.Merge(0, 1);
Console.WriteLine(d.Same(0, 1) ? F(1000000) : -1);

static long F(int n) => n == 0 ? 0 : n + F(n - 1);
