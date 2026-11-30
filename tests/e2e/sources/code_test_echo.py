# コードテスト（S10）: 標準入力をそのまま返し、stderr に文字数を書く。
import sys

d = sys.stdin.read()
sys.stdout.write(d)
sys.stderr.write(f"err: {len(d)}\n")
