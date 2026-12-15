# rustyedge-ultra

Our Rust engine for voice isolation: removes background noise from 48 kHz mono
speech, live, with the [GigaEdge Enhance](https://github.com/salute-developers/giga-edge-enhance)
`quality48` model. `voice-engine` runs it in the desktop microphone chain.

`Stream` takes any block size, works in place on samples of full scale ±1, and does
not allocate while processing. Output lags by 30 ms for 480-sample blocks. Use one
`Stream` per microphone channel. The model itself works on 16 ms hops, so the cost
of a hop falls in some blocks and not others.

Differences from upstream: everything below about 45 Hz is removed, because the
model lets rumble there through (`Denoiser::set_rumble_cut(false)` gives upstream's
output). Resampling, gain control and echo cancellation are left out.

`cargo test --release -p rustyedge-ultra` checks the output against the original
model in ONNX Runtime, to within 1e-5 of full scale. `tools/convert.py` made the
weights and `tools/reference.py` the reference audio, from upstream commit
`48e5ddf0313dbca7c10110af533da81063163ae3`.

The engine also runs upstream's larger `hybrid48` model; its weights are not kept
here. Measurements: `docs/PLAN-NOTES.md`, "Enhanced voice isolation".

The weights and test clip are copyright (c) 2026 Giga, MIT:
`weights/LICENSE-GigaEdge.txt`.
