import assert from 'node:assert/strict';
import fs from 'node:fs';
import vm from 'node:vm';
const source = fs.readFileSync(new URL('../../crates/voice-engine/src/noise_gate.js', import.meta.url), 'utf8');
const wasm = new WebAssembly.Module(fs.readFileSync(process.argv[2] ?? new URL('../../target/wasm32-unknown-unknown/release/rnnoise_worklet.wasm', import.meta.url)));
assert.equal(WebAssembly.Module.imports(wasm).length, 0);
const processors = {};
const context = {
  AudioWorkletProcessor: class {
    port = {
      messages: [],
      postMessage(value) { this.messages.push(value); },
    };
  },
  WebAssembly, Float32Array, Math, sampleRate: 48000,
  registerProcessor: (name, implementation) => { processors[name] = implementation; },
};
for (const match of source.matchAll(/const (?:processor|playbackProcessor) = `([\s\S]+?)`;/g)) {
  vm.runInNewContext(match[1], context);
}
const mic = new processors['accordance-noise-gate']({ processorOptions: { rnnoise: wasm } });
assert(mic.rnnoise);
const input = new Float32Array(128);
const output = new Float32Array(128);
let seed = 123;
let wet = 0, dry = 0, low = 0;
for (let block = 0; block < 600; block++) {
  for (let i = 0; i < input.length; i++) {
    seed = (Math.imul(1664525, seed) + 1013904223) >>> 0;
    low = 0.98 * low + 0.16 * ((seed >>> 16) / 65535 - 0.5) * (6000 / 32768);
    input[i] = low;
  }
  mic.process([[input]], [[output]], { threshold: [0], denoise: [1] });
  if (block > 380) {
    for (let i = 0; i < input.length; i++) {
      dry += input[i] ** 2;
      wet += output[i] ** 2;
    }
  }
}
assert(wet < dry * 0.05, `noise retained: ${wet / dry}`);
mic.process([[input]], [[output]], { threshold: [0], denoise: [0] });
assert.deepEqual(input, output);
mic.process([[input]], [[output]], { threshold: [1], denoise: [0] });
assert(output.every((value) => value === 0));

const Microphone = processors['accordance-noise-gate'];
const speechGate = new Microphone({ processorOptions: { rnnoise: wasm, speechGate: true } });
assert(speechGate.rnnoise);
const speechGateOnly = { threshold: [0], denoise: [0] };
for (let block = 0; block < 40; block++) {
  input.fill(0);
  if (block === 12) input[0] = 0.8;
  speechGate.process([[input]], [[output]], speechGateOnly);
  assert(output.every((value) => value === 0), 'a lone impulse opened the speech gate');
}

function level(compressor, expander, amplitude) {
  const worklet = new Microphone({ processorOptions: { compressor, expander } });
  input.fill(amplitude);
  for (let i = 0; i < 510; i++) {
    worklet.process([[input]], [[output]], { threshold: [0], denoise: [0] });
  }
  return output[127];
}
assert(level(true, false, 0.8) < 0.3);
assert(level(true, false, 0.05) > 0.049);
assert(level(false, true, 0.001) < 0.00065);
assert(level(false, true, 0.05) > 0.049);
assert(Math.abs(level(false, false, 0.8) - 0.8) < 1e-6);
const clipping = new Microphone({ processorOptions: { compressor: true } });
const openGate = { threshold: [0], denoise: [0] };
input.fill(0.8);
clipping.process([[input]], [[output]], openGate);
assert.equal(clipping.port.messages.length, 0);
input[0] = -1;
clipping.process([[input]], [[output]], openGate);
assert.equal(clipping.port.messages.length, 1);
assert(Math.abs(output[0]) < 1);
clipping.process([[input]], [[output]], openGate);
assert.equal(clipping.port.messages.length, 1);
clipping.port.onmessage();
clipping.process([[input]], [[output]], openGate);
assert.equal(clipping.port.messages.length, 2);
console.log('RNNoise, gate, and outgoing microphone dynamics passed.');

class AudioNode {
  connections = [];

  connect(node) {
    this.connections.push(node);
    return node;
  }
}

const graph = vm.runInNewContext(
  source.replace(/^export /gm, '') + '\nconnectPlayback',
);
const sourceNode = new AudioNode();
const gain = new AudioNode();
const destination = Object.assign(new AudioNode(), { stream: {} });
const [stream, adjustableGain] = graph({
  createGain: () => gain,
  createMediaStreamDestination: () => destination,
}, sourceNode);
assert.equal(stream, destination.stream);
assert.equal(adjustableGain, gain);
assert.equal(sourceNode.connections[0], gain);
assert.equal(gain.connections[0], destination);
console.log('Member playback retains the volume control.');
