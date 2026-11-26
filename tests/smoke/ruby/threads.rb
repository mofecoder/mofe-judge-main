# 4スレッドが1コアでも正しく終わること（procLimit と cpuSetLimit）。
done = 0
m = Mutex.new
ts = 4.times.map do
  Thread.new do
    s = 0
    1_000_000.times { |j| s += j }
    m.synchronize { done += 1 } if s > 0
  end
end
ts.each(&:join)
puts "#{done} ok"
