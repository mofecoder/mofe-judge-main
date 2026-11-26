# 4スレッドが1コアでも正しく終わること（procLimit と cpuSetLimit）。
my atomicint $done = 0;
my @ts = (^4).map: {
    Thread.start: {
        my int $s = 0;
        $s += $_ for ^1_000_000;
        $done⚛++ if $s > 0;
    }
};
.finish for @ts;
say "$done ok";
