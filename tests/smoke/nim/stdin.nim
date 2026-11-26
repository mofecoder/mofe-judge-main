# Nim-ACL が使えることも確かめる。
import std/[strutils, sequtils]
import atcoder/dsu

let ab = stdin.readLine.split.map(parseBiggestInt)
let s = stdin.readLine
var d = initDSU(2)
discard d.merge(0, 1)
if d.same(0, 1):
  echo ab[0] + ab[1]
  echo s
