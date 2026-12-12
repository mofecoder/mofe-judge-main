// 実行時のヒープの上限（--max-old-space-size）が問題のメモリ上限に追従するか。stdin はメモリ上限のバイト数。
// heap_size_limit は old space に young generation を足した値なので、上限〜上限 + 256 MiB を OK にする。
const limit = Number(require("fs").readFileSync(0, "utf8").trim());
const max = require("v8").getHeapStatistics().heap_size_limit;
console.log(max >= limit && max <= limit + 256 * 1024 * 1024 ? "OK" : `NG ${max}`);
