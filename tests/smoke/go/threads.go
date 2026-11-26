// 4つの goroutine が1コアでも正しく終わること（procLimit と cpuSetLimit）。
package main

import (
	"fmt"
	"sync"
	"sync/atomic"
)

func main() {
	var done atomic.Int32
	var wg sync.WaitGroup
	for i := 0; i < 4; i++ {
		wg.Add(1)
		go func() {
			defer wg.Done()
			var s int64
			for j := 0; j < 10000000; j++ {
				s += int64(j)
			}
			if s > 0 {
				done.Add(1)
			}
		}()
	}
	wg.Wait()
	fmt.Println(done.Load(), "ok")
}
