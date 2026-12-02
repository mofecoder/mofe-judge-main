# 4つの fiber が1コアでも正しく終わること。Crystal のデフォルトは1スレッドなので、fiber で並行に動かす。
ch = Channel(Int64).new
4.times do
  spawn do
    s = 0_i64
    10_000_000.times do |j|
      s += j
      Fiber.yield if j % 1_000_000 == 0
    end
    ch.send(s)
  end
end
done = 4.times.count { ch.receive > 0 }
puts "#{done} ok"
