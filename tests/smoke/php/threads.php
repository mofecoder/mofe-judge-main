<?php
// PHP にスレッドは無いので、4プロセス（pcntl_fork）が1コアでも正しく終わることを確かめる。
$pids = [];
for ($i = 0; $i < 4; $i++) {
    $pid = pcntl_fork();
    if ($pid === -1) {
        exit(1);
    }
    if ($pid === 0) {
        $s = 0;
        for ($j = 0; $j < 1000000; $j++) {
            $s += $j;
        }
        exit($s > 0 ? 0 : 1);
    }
    $pids[] = $pid;
}
$done = 0;
foreach ($pids as $pid) {
    pcntl_waitpid($pid, $status);
    if (pcntl_wifexited($status) && pcntl_wexitstatus($status) === 0) {
        $done++;
    }
}
echo "$done ok\n";
