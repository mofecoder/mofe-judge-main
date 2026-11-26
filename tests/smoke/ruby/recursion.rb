# 10^6 段の再帰（RUBY_THREAD_VM_STACK_SIZE と stackLimit が効いていること）。
def f(n)
  n == 0 ? 0 : n + f(n - 1)
end

puts f(1_000_000)
