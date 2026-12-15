"""Run an original GigaEdge ONNX model over a 48 kHz mono 16-bit WAV, as upstream does.

usage: reference.py <model.onnx> <in.wav> <out.f32>

Writes raw little-endian f32 samples, one hop of silence first.
"""
import sys
import wave

import numpy as np
import onnxruntime as ort

HOP, N = 768, 1536
model, source, target = sys.argv[1:4]

with wave.open(source) as f:
    assert (f.getframerate(), f.getnchannels(), f.getsampwidth()) == (48000, 1, 2)
    x = np.frombuffer(f.readframes(f.getnframes()), "<i2").astype(np.float32) / 32768
x = np.pad(x, (0, -len(x) % HOP + HOP))

session = ort.InferenceSession(model, providers=["CPUExecutionProvider"])
inputs = session.get_inputs()
hybrid = inputs[0].name == "noisy_ri_in"
state = [np.zeros(i.shape, np.float32) for i in inputs[1:]]
window = (0.5 * (1 - np.cos(2 * np.pi * np.arange(N) / N))).astype(np.float32)
norm = window[:HOP] ** 2 + window[HOP:] ** 2
out, tail, previous = [], None, None
for chunk in x.reshape(-1, HOP):
    if previous is None:
        previous = np.concatenate([[0], chunk[:0:-1]])
    spectrum = np.fft.rfft(np.concatenate([previous, chunk]) * window)
    previous = chunk
    if hybrid:
        frame = np.stack([spectrum.real, spectrum.imag], -1)[None, :, None]
    else:
        frame = np.abs(spectrum)[None, None, :, None]
    feed = dict(zip([i.name for i in inputs], [frame.astype(np.float32), *state]))
    *state, result = session.run(None, feed)
    result = result[0, :, 0, 0] + 1j * result[0, :, 0, 1]
    if not hybrid:
        re, im = (np.clip(v, -9.9, 9.9) for v in (result.real, result.imag))
        mask = -10 * np.log((10 - re) / (10 + re)) - 10j * np.log((10 - im) / (10 + im))
        result = spectrum * mask / np.maximum(np.abs(mask), 1)
    result[[0, -1]] = result[[0, -1]].real
    y = np.fft.irfft(result) * window
    out.append(np.zeros(HOP) if tail is None else (tail + y[:HOP]) / norm)
    tail = y[HOP:]
np.concatenate(out).astype("<f4").tofile(target)
