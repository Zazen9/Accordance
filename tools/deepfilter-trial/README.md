# DeepFilterNet trial

Offline comparison of DeepFilterNet3 with the RNNoise chain Accordance ships.
Its own workspace and lockfile; nothing here is linked into the app.
Results: [PLAN-NOTES](../../docs/PLAN-NOTES.md#deepfilternet-desktop-trial).

Models are the ONNX archives in the DeepFilterNet repository at the tag the
crate uses:

    git clone --depth 1 --branch v0.5.6 https://github.com/Rikorose/DeepFilterNet.git
    M=DeepFilterNet/models

## Synthetic mix, scored

    cargo run --release -p voice-engine --example mic_chain -- --snr 5 --out mix <speech.wav>...
    cargo run --release -- --noisy mix/noisy.wav --out mix \
        dfn3=$M/DeepFilterNet3_onnx.tar.gz dfn3-ll=$M/DeepFilterNet3_ll_onnx.tar.gz
    cargo run --release -p voice-engine --example mic_chain -- --snr 5 --out mix <speech.wav>... \
        --score dfn3-ll=mix/dfn3-ll.wav --score dfn3-ll+gate=mix/dfn3-ll+gate.wav

## Your own microphone, for listening

Record about 30 s of talking with typing, a fan or other room noise:

    pw-record --rate 48000 --channels 1 --format s16 me.wav
    cargo run --release -p voice-engine --example mic_chain -- --recording me.wav --out me
    cargo run --release -- --noisy me.wav --out me dfn3-ll=$M/DeepFilterNet3_ll_onnx.tar.gz

Then compare `me/rnnoise+gate.wav` with `me/dfn3-ll.wav` and `me/dfn3-ll+gate.wav`.
