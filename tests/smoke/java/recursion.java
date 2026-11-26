// 10^6 段の再帰（-Xss と stackLimit が効いていること）。
public class Main {
  static long f(int n) {
    return n == 0 ? 0 : n + f(n - 1);
  }

  public static void main(String[] args) {
    System.out.println(f(1000000));
  }
}
