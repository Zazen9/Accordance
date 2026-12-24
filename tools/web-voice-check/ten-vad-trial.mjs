// Offline trial only. Supply an independently obtained TEN VAD lib/Web directory.
// Tested with d3bf5b1719f89e81c91d42c9bdc6b23fa5cf6a76. No model ships in the app.
// 1. Run mic_chain with public test clips. Convert the resulting mix to 16 kHz:
//    ffmpeg -i noisy.wav -ar 16000 -ac 1 -f s16le input.pcm
// 2. node ten-vad-trial.mjs /path/to/lib/Web input.pcm > scores.txt
// 3. Repeat mic_chain with the same arguments and --vad scores.txt.
import { readFileSync } from 'node:fs';
import { resolve } from 'node:path';
import { pathToFileURL } from 'node:url';

const [web, input] = process.argv.slice(2);
if (!web || !input) throw new Error('Expected TEN VAD lib/Web directory and input.pcm');
const hop = 160;
const audio = readFileSync(input);
if (!audio.length || audio.length % (hop * 2)) throw new Error('Expected whole 10 ms mono PCM16 frames');
const { default: init } = await import(pathToFileURL(resolve(web, 'ten_vad.js')));
const vad = await init({ wasmBinary: readFileSync(resolve(web, 'ten_vad.wasm')) });
const handle = vad._malloc(4);
const pcm = vad._malloc(hop * 2);
const probability = vad._malloc(4);
const flag = vad._malloc(4);
if (!handle || !pcm || !probability || !flag || vad._ten_vad_create(handle, hop, 0.5)) {
  throw new Error('Unable to initialize TEN VAD');
}

try {
  const instance = vad.HEAP32[handle / 4];
  const scores = [];
  const times = [];
  const start = process.cpuUsage();
  for (let offset = 0; offset < audio.length; offset += hop * 2) {
    vad.HEAPU8.set(audio.subarray(offset, offset + hop * 2), pcm);
    const before = performance.now();
    const status = vad._ten_vad_process(instance, pcm, hop, probability, flag);
    times.push(performance.now() - before);
    const score = vad.HEAPF32[probability / 4];
    scores.push(!status && score >= 0 && score <= 1 ? score : -1);
  }
  const cpu = process.cpuUsage(start);
  times.sort((a, b) => a - b);
  const fallback = scores.filter(score => score < 0).length;
  console.error({
    frames: scores.length, fallback, cpuMs: (cpu.user + cpu.system) / 1000,
    p99Ms: times[Math.floor(times.length * 0.99)], wasmHeapBytes: vad.HEAPU8.length,
  });
  if (fallback === scores.length) throw new Error('No valid TEN VAD scores');
  console.log(scores.join('\n'));
} finally {
  vad._ten_vad_destroy(handle);
  for (const ptr of [flag, probability, pcm, handle]) vad._free(ptr);
}
