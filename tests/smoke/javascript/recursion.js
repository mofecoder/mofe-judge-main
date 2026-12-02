// 10^6 段の再帰（--stack-size と stackLimit が効いていること）。ライブラリ（/node_modules）も読めること。
const _ = require("lodash");
function f(n) {
  return n === 0 ? 0 : n + f(n - 1);
}
console.log(_.identity(f(1000000)));
