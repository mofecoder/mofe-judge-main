// 4スレッド（Dispatch）が1コアでも正しく終わること（procLimit と cpuSetLimit）。Foundation も読めること。
import Foundation

final class Counter: @unchecked Sendable {
    private let lock = NSLock()
    private(set) var value = 0
    func add() {
        lock.lock()
        value += 1
        lock.unlock()
    }
}

let counter = Counter()
let group = DispatchGroup()
for _ in 0..<4 {
    DispatchQueue.global().async(group: group) {
        var s = 0
        for j in 0..<10_000_000 { s &+= j }
        if s > 0 { counter.add() }
    }
}
group.wait()
print(counter.value, "ok")
