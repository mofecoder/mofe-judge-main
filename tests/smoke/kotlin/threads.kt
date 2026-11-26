// 4スレッドが1コアでも正しく終わること（procLimit と cpuSetLimit）。
import java.util.concurrent.atomic.AtomicInteger
import kotlin.concurrent.thread

fun main() {
    val done = AtomicInteger()
    val ts = List(4) {
        thread {
            var s = 0L
            for (j in 0 until 10000000) s += j
            if (s > 0) done.incrementAndGet()
        }
    }
    ts.forEach { it.join() }
    println("${done.get()} ok")
}
