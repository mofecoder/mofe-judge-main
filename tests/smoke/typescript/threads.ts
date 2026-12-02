// 4つの worker_threads が1コアでも正しく終わること（procLimit と cpuSetLimit）。
import { Worker } from "worker_threads";
const code = `
const { parentPort } = require("worker_threads");
let s = 0;
for (let j = 0; j < 10000000; j++) s += j;
parentPort.postMessage(s > 0);
`;
let done = 0;
let finished = 0;
for (let i = 0; i < 4; i++) {
  const w = new Worker(code, { eval: true });
  w.on("message", (ok: boolean) => {
    if (ok) done++;
  });
  w.on("exit", () => {
    if (++finished === 4) console.log(`${done} ok`);
  });
}
