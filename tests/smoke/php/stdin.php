<?php
[$a, $b] = array_map('intval', explode(' ', trim(fgets(STDIN))));
$s = trim(fgets(STDIN));
echo $a + $b, "\n", $s, "\n";
