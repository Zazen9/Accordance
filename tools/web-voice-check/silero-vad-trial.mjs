// Offline only. Use the same 16 kHz mono PCM16 mix as ten-vad-trial.mjs.
// npm install --prefix <trial> --ignore-scripts onnxruntime-web@1.23.2
// node silero-vad-trial.mjs <trial> silero_vad_16k_op15.onnx input.pcm > scores.txt
// Repeat mic_chain on the same clips and SNR with --vad scores.txt.
import { readFileSync } from 'node:fs';
import { createRequire } from 'node:module';
import { resolve } from 'node:path';

const [prefix, model, input] = process.argv.slice(2);
if (!prefix || !model || !input) throw new Error('Expected runtime directory, model and input.pcm');
const ort = createRequire(resolve(prefix, 'package.json'))('onnxruntime-web/wasm');
const audio = readFileSync(input);
const hop = 160;
if (!audio.length || audio.length % (hop * 2)) throw new Error('Expected whole 10 ms mono PCM16 frames');
ort.env.wasm.numThreads = 1;
const init = performance.now();
const session = await ort.InferenceSession.create(readFileSync(model), { executionProviders: ['wasm'] });
const initMs = performance.now() - init;

// Silero's streaming wrapper uses 64 samples of history and a recurrent state.
const window = 512;
const history = 64;
const samples = new Float32Array(history + window);
const feeds = {
  input: new ort.Tensor('float32', samples, [1, samples.length]),
  state: new ort.Tensor('float32', new Float32Array(256), [2, 1, 128]),
  sr: new ort.Tensor('int64', BigInt64Array.of(16000n), []),
};
const scores = [];
const times = [];
let consumed = 0;
let score = -1;
const start = process.cpuUsage();
try {
  // Only use completed windows. Keep RNNoise until the first result, then
  // hold each score through the next 3 or 4 gate blocks. Never backfill.
  for (let end = hop; end <= audio.length / 2; end += hop) {
    if (consumed + window <= end) {
      const before = performance.now();
      for (let i = 0; i < window; i++) {
        samples[history + i] = audio.readInt16LE(2 * (consumed + i)) / 32768;
      }
      const { output, stateN } = await session.run(feeds);
      feeds.state = stateN;
      score = output.data[0];
      if (!(score >= 0 && score <= 1)) throw new Error('Invalid Silero probability');
      samples.copyWithin(0, window);
      consumed += window;
      times.push(performance.now() - before);
    }
    scores.push(score);
  }
  const cpu = process.cpuUsage(start);
  if (!times.length) throw new Error('No complete Silero window');
  times.sort((a, b) => a - b);
  console.error(JSON.stringify({
    frames: scores.length, windows: times.length, fallback: scores.filter(p => p < 0).length,
    initMs, cpuMs: (cpu.user + cpu.system) / 1000,
    p99Ms: times[Math.floor(times.length * 0.99)], peakRssKiB: process.resourceUsage().maxRSS,
  }));
  console.log(scores.join('\n'));
} finally {
  await session.release();
}
