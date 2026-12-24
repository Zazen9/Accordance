# Silero 16 kHz Rust inference trial

This standalone experiment uses the [Silero team's model](https://github.com/snakers4/silero-vad/tree/446da2ad95fc90d67a3b12e12ea3f5410b9b3ec4/src/silero_vad/data)
and reproduces its streaming inference in Rust. Keep the upstream
[MIT notice](https://github.com/snakers4/silero-vad/blob/446da2ad95fc90d67a3b12e12ea3f5410b9b3ec4/LICENSE)
with any distribution containing those weights. The packed weights and license are in `crates/speech-gate`.
Use a dedicated temporary directory for generated files.

Run from this directory with Node 26 and Rust including wasm32-unknown-unknown.
Set MODEL to the absolute path of silero_vad_16k_op15.onnx from the revision
above and PCM to a 16 kHz mono little-endian PCM16 file with whole 10 ms blocks.
The ONNX package supplies the build-time protobuf decoder and test oracle.
Both compiled inference paths use only Rust's standard library.

```sh
export SILERO_DIR="$(mktemp -d)"
npm install --prefix "$SILERO_DIR" --ignore-scripts --no-audit --no-fund onnxruntime-web@1.23.2
node extract.cjs "$SILERO_DIR" "$MODEL"
cmp "$SILERO_DIR/silero.bin" ../../crates/speech-gate/silero.bin
rustc -O --edition 2024 trial.rs -o "$SILERO_DIR/trial"
rustc -O --edition 2024 -C strip=symbols --target wasm32-unknown-unknown --crate-type cdylib trial.rs -o "$SILERO_DIR/trial.wasm"
node ../web-voice-check/silero-vad-trial.mjs "$SILERO_DIR" "$MODEL" "$PCM" > "$SILERO_DIR/reference.txt"
"$SILERO_DIR/trial" "$PCM" > "$SILERO_DIR/native.txt"
node check.mjs "$SILERO_DIR/trial.wasm" "$PCM" "$SILERO_DIR/reference.txt" "$SILERO_DIR/native.txt"
```

The CLI writes probabilities for mic_chain --vad. The first three scores
are -1 for RNNoise fallback. Each 32 ms prediction is held until the next
complete window. The WASM test uses a fresh instance per stream. Inference
keeps its own recurrent state and allocates no buffers after initialization.
Run each clip separately so past speech cannot affect another recording.
