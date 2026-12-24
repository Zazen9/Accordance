// Build time only. Pin the exact graph since trial.rs uses its initializer order.
const { createHash } = require('node:crypto');
const { readFileSync, writeFileSync } = require('node:fs');
const { resolve } = require('node:path');
const [dir, path] = process.argv.slice(2);
const data = readFileSync(path);
if (createHash('sha256').update(data).digest('hex') !==
    '59892301a48e373121ff29ef512598b4e5ff7ebba1a461e05d490fb3c21b354b') {
  throw new Error('Expected the pinned silero_vad_16k_op15.onnx');
}
const { onnx } = require(resolve(dir, 'node_modules/onnxruntime-web/lib/onnxjs/ort-schema/protobuf/onnx.js'));
const { graph } = onnx.ModelProto.decode(data);
const weights = Buffer.concat(graph.initializer.map(tensor => tensor.rawData));
writeFileSync(resolve(dir, 'silero.bin'), weights);
