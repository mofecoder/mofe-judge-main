<?php
// 10^6 段の再帰（memory_limit = -1 と JIT で動くこと）。
function f(int $n): int {
    return $n === 0 ? 0 : $n + f($n - 1);
}
echo f(1000000), "\n";
