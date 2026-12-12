// 実行時のヒープの上限（-Xmx）が問題のメモリ上限に追従するか。stdin はメモリ上限のバイト数。
// Serial GC の maxMemory は survivor 1 つ分を除くので、上限の 85〜100% を OK にする。
import java.util.Scanner;

public class Main {
  public static void main(String[] args) {
    long limit = new Scanner(System.in).nextLong();
    long max = Runtime.getRuntime().maxMemory();
    if (max >= limit / 100 * 85 && max <= limit) {
      System.out.println("OK");
    } else {
      System.out.println("NG " + max);
    }
  }
}
