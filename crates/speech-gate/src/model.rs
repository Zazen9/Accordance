//! Streaming inference for the pinned Silero 16 kHz opset 15 graph.
//! See ../SILERO-LICENSE and tools/silero-trial for attribution and parity checks.

fn dot(a: &[f32], b: &[f32]) -> f32 {
    let b = &b[..a.len()];
    let mut v = [0.; 8];
    for (x, y) in a.as_chunks::<8>().0.iter().zip(b.as_chunks::<8>().0) {
        for i in 0..8 {
            v[i] += x[i] * y[i]
        }
    }
    let mut sum: f32 = v.iter().sum();
    for i in (a.len() / 8 * 8)..a.len() {
        sum += a[i] * b[i];
    }
    sum
}

// Channel-major convolution, kernel width 3, zero padding and ReLU.
fn conv(x: &[f32], n: usize, w: &[f32], b: &[f32], stride: usize, y: &mut [f32]) {
    let c = x.len() / n;
    let m = n.div_ceil(stride);
    let mut row = [0.; 129 * 3];
    for t in 0..m {
        for i in 0..c {
            for k in 0..3 {
                let idx = t * stride + k;
                row[3 * i + k] = if idx > 0 && idx <= n {
                    x[i * n + idx - 1]
                } else {
                    0.
                };
            }
        }
        for (o, filter) in w.chunks_exact(3 * c).enumerate() {
            let z = b[o] + dot(filter, &row);
            y[o * m + t] = z.max(0.);
        }
    }
}

fn sigmoid(x: f32) -> f32 {
    1. / (1. + (-x).exp())
}

pub struct Vad {
    weights: &'static [Vec<f32>; 15],
    h: [f32; 128],
    c: [f32; 128],
    buf: [f32; 640],
}
impl Vad {
    // Decode once during capture setup, never in the audio callback.
    pub fn new() -> Option<Self> {
        static WEIGHTS: std::sync::OnceLock<Option<[Vec<f32>; 15]>> = std::sync::OnceLock::new();
        let weights = WEIGHTS
            .get_or_init(|| {
                let sizes = [
                    66048, 49536, 128, 24576, 64, 12288, 64, 24576, 128, 65536, 65536, 512, 512,
                    128, 1,
                ];
                let mut data = include_bytes!("../silero.bin").as_slice();
                if data.len() != sizes.iter().sum::<usize>() * 4 {
                    return None;
                }
                let weights = sizes.map(|size| {
                    let (tensor, rest) = data.split_at(size * 4);
                    data = rest;
                    tensor
                        .as_chunks::<4>()
                        .0
                        .iter()
                        .copied()
                        .map(f32::from_le_bytes)
                        .collect::<Vec<_>>()
                });
                weights
                    .iter()
                    .flatten()
                    .all(|v| v.is_finite())
                    .then_some(weights)
            })
            .as_ref()?;
        Some(Self {
            weights,
            h: [0.; 128],
            c: [0.; 128],
            buf: [0.; 640],
        })
    }

    pub fn input(&mut self) -> &mut [f32] {
        &mut self.buf[64..576]
    }

    pub fn process(&mut self) -> f32 {
        let w = self.weights;
        // Reflect 64 samples on the right, then project four overlapping
        // windows onto the model's real and imaginary Fourier bases.
        for i in 0..64 {
            self.buf[576 + i] = self.buf[574 - i];
        }
        let mut spec = [0.; 516];
        for k in 0..129 {
            for t in 0..4 {
                let frame = &self.buf[t * 128..t * 128 + 256];
                let re = dot(frame, &w[0][k * 256..]);
                let im = dot(frame, &w[0][(129 + k) * 256..]);
                spec[k * 4 + t] = (re * re + im * im).sqrt();
            }
        }
        self.buf.copy_within(512..576, 0);
        let mut a = [0.; 512];
        let mut b = [0.; 128];
        let mut c = [0.; 64];
        let mut d = [0.; 128];
        conv(&spec, 4, &w[1], &w[2], 1, &mut a);
        conv(&a, 4, &w[3], &w[4], 2, &mut b);
        conv(&b, 2, &w[5], &w[6], 2, &mut c);
        conv(&c, 1, &w[7], &w[8], 1, &mut d);
        // LSTM gate order: input, forget, candidate, output. Both matrix
        // products must finish before replacing the previous hidden state.
        let mut gates = [0.; 512];
        for (i, g) in gates.iter_mut().enumerate() {
            *g = dot(&d, &w[9][i * 128..]) + w[11][i] + dot(&self.h, &w[10][i * 128..]) + w[12][i];
        }
        let mut z = w[14][0];
        for i in 0..128 {
            self.c[i] =
                sigmoid(gates[128 + i]) * self.c[i] + sigmoid(gates[i]) * gates[256 + i].tanh();
            self.h[i] = sigmoid(gates[384 + i]) * self.c[i].tanh();
            z += self.h[i].max(0.) * w[13][i];
        }
        sigmoid(z)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn streaming_state_matches_the_pinned_onnx_graph() {
        // Reference from silero-vad-trial.mjs on five synthetic sawtooth windows.
        let expected = [
            0.22188425,
            0.11962187,
            0.075222075,
            0.041857183,
            0.050341338,
        ];
        let mut model = Vad::new().unwrap();
        for (window, reference) in expected.into_iter().enumerate() {
            for (i, sample) in model.input().iter_mut().enumerate() {
                *sample = (((window * 512 + i) * 97 % 8192) as f32 - 4096.) / 32768.;
            }
            assert!((model.process() - reference).abs() < 0.0001);
        }
    }
}
