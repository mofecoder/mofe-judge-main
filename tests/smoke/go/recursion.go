// 10^6 段の再帰（goroutine のスタックは伸びるので stackLimit に依らない）。
package main

import "fmt"

func f(n int) int64 {
	if n == 0 {
		return 0
	}
	return int64(n) + f(n-1)
}

func main() {
	fmt.Println(f(1000000))
}
