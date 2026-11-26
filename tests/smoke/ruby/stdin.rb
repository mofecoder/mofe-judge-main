# gem（rbtree）が使えることも確かめる。
require "rbtree"
a, b = gets.split.map(&:to_i)
s = gets.chomp
t = RBTree.new
t[a + b] = s
t.each { |k, v| puts k, v }
