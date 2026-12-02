// 10^6 段の再帰（--stack-size と stackLimit が効いていること）。ライブラリと型（/node_modules）も読めること。
import _ from "lodash";
function f(n: number): number {
  return n === 0 ? 0 : n + f(n - 1);
}
console.log(_.identity(f(1000000)));
