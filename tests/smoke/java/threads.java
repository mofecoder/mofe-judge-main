// 4スレッドが1コアでも正しく終わること（procLimit と cpuSetLimit）。
import java.util.concurrent.atomic.AtomicInteger;

public class Main {
  public static void main(String[] args) throws InterruptedException {
    AtomicInteger done = new AtomicInteger();
    Thread[] ts = new Thread[4];
    for (int i = 0; i < 4; i++) {
      ts[i] = new Thread(() -> {
        long s = 0;
        for (int j = 0; j < 10000000; j++) s += j;
        if (s > 0) done.incrementAndGet();
      });
      ts[i].start();
    }
    for (Thread t : ts) t.join();
    System.out.println(done.get() + " ok");
  }
}
