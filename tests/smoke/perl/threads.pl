# Perl は threads を有効にしないでビルドしたので、4プロセス（fork）が1コアでも正しく終わることを確かめる。
my @pids;
for (1 .. 4) {
  my $pid = fork() // die "fork: $!";
  if ($pid == 0) {
    my $s = 0;
    $s += $_ for 0 .. 999999;
    exit($s > 0 ? 0 : 1);
  }
  push @pids, $pid;
}
my $done = 0;
for (@pids) {
  waitpid($_, 0);
  $done++ if $? == 0;
}
print "$done ok\n";
