// Compare native and WASM scores with the 10 ms ONNX reference stream.
import { readFileSync } from 'node:fs';
import assert from 'node:assert/strict';

const [wasm, input, reference, native] = process.argv.slice(2);
const pcm = readFileSync(input);
const read = path => readFileSync(path, 'utf8').trim().split(/\s+/).map(Number);
const expected = read(reference);
assert.equal(expected.length * 320, pcm.length);
assert.ok(pcm.length >= 1024);
const { instance } = await WebAssembly.instantiate(readFileSync(wasm));
const { input: pointer, memory, process: run } = instance.exports;
const address = pointer();
const samples = new Float32Array(memory.buffer, address, 512);
const scores = [];
const times = [];
let offset = 0;
let score = -1;
const start = performance.now();
for (let end = 320; end <= pcm.length; end += 320) {
  if (offset + 1024 <= end) {
    const before = performance.now();
    for (let i = 0; i < 512; i++, offset += 2) samples[i] = pcm.readInt16LE(offset) / 32768;
    score = run();
    times.push(performance.now() - before);
  }
  scores.push(score);
}
const elapsedMs = performance.now() - start;
times.sort((a, b) => a - b);
console.log({ elapsedMs, p99Ms: times[Math.floor(times.length * 0.99)], wasmBytes: memory.buffer.byteLength });
for (const [name, actual] of [['native', read(native)], ['wasm', scores]]) {
  assert.equal(actual.length, expected.length);
  let maxError = 0;
  for (const [i, p] of actual.entries()) {
    maxError = Math.max(maxError, Math.abs(p - expected[i]));
    for (const threshold of [0, 0.25, 0.30, 0.50, 0.60]) {
      assert.equal(p >= threshold, expected[i] >= threshold, name + ' threshold mismatch at ' + i);
    }
  }
  console.log({ name, frames: actual.length, maxError });
  assert.ok(maxError < 0.0001);
}
