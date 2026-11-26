# 10^6 段の再帰（Perl の再帰はヒープを使う。Deep recursion の警告は -X で出さない）。
sub f {
  my $n = shift;
  return $n == 0 ? 0 : $n + f($n - 1);
}
print f(1000000), "\n";
