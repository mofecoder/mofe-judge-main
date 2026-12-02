// 10^6 段の再帰（stackLimit が効いていること）。実行時に決まる値を掛けて、最適化で再帰がループにならないようにする。
let one = Int(CommandLine.arguments.count > 100 ? 2 : 1)

@inline(never)
func f(_ n: Int) -> Int {
    if n == 0 { return 0 }
    return n + f(n - 1) * one
}

print(f(1_000_000))
