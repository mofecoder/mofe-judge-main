// 10^6 段の再帰（-Xss と stackLimit が効いていること）。
fun f(n: Int): Long = if (n == 0) 0L else n + f(n - 1)

fun main() {
    println(f(1000000))
}
