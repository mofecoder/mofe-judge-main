// 実行時のヒープの上限（-Xmx）が問題のメモリ上限に追従するか。stdin はメモリ上限のバイト数。
// Serial GC の maxMemory は survivor 1 つ分を除くので、上限の 85〜100% を OK にする。実測値を出す（範囲内なら `OK <バイト数>`、外なら `NG <バイト数>`）。
import java.util.Scanner;

public class Main {
  public static void main(String[] args) {
    long limit = new Scanner(System.in).nextLong();
    long max = Runtime.getRuntime().maxMemory();
    boolean ok = max >= limit / 100 * 85 && max <= limit;
    System.out.println((ok ? "OK " : "NG ") + max);
  }
}
