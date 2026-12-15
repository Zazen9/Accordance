//! The layer types the networks are built from. Nothing here allocates after loading.

use crate::math::{fma, sigmoid_all, tanh_all};
use crate::weights::{LoadError, Weights};

/// Mel bands. Layers that work per band store their data as `[channel][band]`, so the
/// inner loops run over bands.
pub const BANDS: usize = 160;

const PANEL: usize = 32;
const ROWS: usize = 4;
const LANES: usize = if cfg!(target_arch = "aarch64") { 16 } else { 8 };

/// A linear map from `inputs` to `outputs` channels.
pub trait Linear {
    fn apply(&self, x: &[f32], y: &mut [f32]);
}

/// Matrix times one vector, plus a bias.
pub struct Dense {
    inputs: usize,
    /// `PANEL` outputs at a time: `[panel][input][PANEL]`, zero padded.
    weight: Vec<f32>,
    bias: Vec<f32>,
}

impl Dense {
    /// `weight` is `[outputs][inputs]`.
    pub fn new(weight: &[f32], bias: &[f32], inputs: usize) -> Self {
        let outputs = bias.len();
        assert_eq!(weight.len(), inputs * outputs);
        let panels = outputs.div_ceil(PANEL);
        let mut packed = vec![0.0; panels * inputs * PANEL];
        for (o, row) in weight.chunks_exact(inputs).enumerate() {
            let panel = &mut packed[(o / PANEL) * inputs * PANEL..];
            for (i, &w) in row.iter().enumerate() {
                panel[i * PANEL + o % PANEL] = w;
            }
        }
        let mut bias = bias.to_vec();
        bias.resize(panels * PANEL, 0.0);
        Self {
            inputs,
            weight: packed,
            bias,
        }
    }

    pub fn load(w: &Weights, name: &str, outputs: usize, inputs: usize) -> Result<Self, LoadError> {
        Self::load_scaled(w, name, outputs, inputs, &vec![1.0; inputs])
    }

    /// Loads a layer whose input is first multiplied by `scale`, as a 1x1 depthwise
    /// convolution in front of a pointwise one does.
    pub fn load_scaled(
        w: &Weights,
        name: &str,
        outputs: usize,
        inputs: usize,
        scale: &[f32],
    ) -> Result<Self, LoadError> {
        let mut weight = w.get(&format!("{name}.weight"), &[outputs, inputs])?;
        for row in weight.chunks_exact_mut(inputs) {
            row.iter_mut().zip(scale).for_each(|(w, s)| *w *= s);
        }
        let bias = w.get(&format!("{name}.bias"), &[outputs])?;
        Ok(Self::new(&weight, &bias, inputs))
    }
}

impl Linear for Dense {
    fn apply(&self, x: &[f32], y: &mut [f32]) {
        assert_eq!(x.len(), self.inputs);
        let panels = self.weight.chunks_exact(self.inputs * PANEL);
        let biases = self.bias.as_chunks::<PANEL>().0;
        for ((panel, bias), y) in panels.zip(biases).zip(y.chunks_mut(PANEL)) {
            let mut acc = *bias;
            for (w, &x) in panel.as_chunks::<PANEL>().0.iter().zip(x) {
                for l in 0..PANEL {
                    acc[l] = fma(w[l], x, acc[l]);
                }
            }
            y.copy_from_slice(&acc[..y.len()]);
        }
    }
}

/// The same matrix and bias applied to every band of `[channel][band]` data.
pub struct BandDense {
    inputs: usize,
    /// `ROWS` outputs at a time: `[tile][input][ROWS]`.
    weight: Vec<[f32; ROWS]>,
    bias: Vec<f32>,
}

impl BandDense {
    /// `weight` is `[outputs][inputs]`. Missing outputs of the last tile are zero.
    pub fn new(weight: &[f32], bias: &[f32], inputs: usize) -> Self {
        let outputs = bias.len();
        assert_eq!(weight.len(), inputs * outputs);
        let mut packed = vec![[0.0; ROWS]; outputs.div_ceil(ROWS) * inputs];
        for (o, row) in weight.chunks_exact(inputs).enumerate() {
            for (i, &w) in row.iter().enumerate() {
                packed[(o / ROWS) * inputs + i][o % ROWS] = w;
            }
        }
        Self {
            inputs,
            weight: packed,
            bias: bias.to_vec(),
        }
    }

    pub fn load(w: &Weights, name: &str, outputs: usize, inputs: usize) -> Result<Self, LoadError> {
        let weight = w.get(&format!("{name}.weight"), &[outputs, inputs])?;
        let bias = w.get(&format!("{name}.bias"), &[outputs])?;
        Ok(Self::new(&weight, &bias, inputs))
    }
}

impl Linear for BandDense {
    fn apply(&self, x: &[f32], y: &mut [f32]) {
        let x = x.as_chunks::<BANDS>().0;
        let y = y.as_chunks_mut::<BANDS>().0;
        assert_eq!(x.len(), self.inputs);
        assert_eq!(y.len(), self.bias.len());
        let tiles = self.weight.chunks_exact(self.inputs);
        for ((tile, bias), y) in tiles.zip(self.bias.chunks(ROWS)).zip(y.chunks_mut(ROWS)) {
            for start in (0..BANDS).step_by(LANES) {
                let mut acc = [[0.0f32; LANES]; ROWS];
                for (w, x) in tile.iter().zip(x) {
                    let x = x[start..].first_chunk::<LANES>().unwrap();
                    for (acc, &w) in acc.iter_mut().zip(w) {
                        for l in 0..LANES {
                            acc[l] = fma(x[l], w, acc[l]);
                        }
                    }
                }
                for ((y, acc), bias) in y.iter_mut().zip(&acc).zip(bias) {
                    for l in 0..LANES {
                        y[start + l] = acc[l] + bias;
                    }
                }
            }
        }
    }
}

/// A GRU with the reset gate applied after the recurrent product.
pub struct Gru<L> {
    input: L,
    recurrent: L,
    pub hidden: Vec<f32>,
    from_input: Vec<f32>,
    from_hidden: Vec<f32>,
}

impl Gru<Dense> {
    pub fn load(w: &Weights, name: &str, inputs: usize, size: usize) -> Result<Self, LoadError> {
        Self::load_with(w, name, inputs, size, 1, Dense::new)
    }
}

impl Gru<BandDense> {
    pub fn load(w: &Weights, name: &str, inputs: usize, size: usize) -> Result<Self, LoadError> {
        Self::load_with(w, name, inputs, size, BANDS, BandDense::new)
    }
}

impl<L: Linear> Gru<L> {
    fn load_with(
        w: &Weights,
        name: &str,
        inputs: usize,
        size: usize,
        batch: usize,
        make: fn(&[f32], &[f32], usize) -> L,
    ) -> Result<Self, LoadError> {
        let part = |matrix: &str, bias: &str, columns| {
            Ok(make(
                &w.get(&format!("{name}.{matrix}"), &[3 * size, columns])?,
                &w.get(&format!("{name}.{bias}"), &[3 * size])?,
                columns,
            ))
        };
        Ok(Self {
            input: part("w", "wb", inputs)?,
            recurrent: part("r", "rb", size)?,
            hidden: vec![0.0; size * batch],
            from_input: vec![0.0; 3 * size * batch],
            from_hidden: vec![0.0; 3 * size * batch],
        })
    }

    /// Advances one step; the output is the new `hidden`.
    pub fn step(&mut self, x: &[f32]) {
        self.input.apply(x, &mut self.from_input);
        self.recurrent.apply(&self.hidden, &mut self.from_hidden);
        let n = self.hidden.len();
        let (gates, candidate) = self.from_input.split_at_mut(2 * n);
        let (gates_h, candidate_h) = self.from_hidden.split_at(2 * n);
        gates.iter_mut().zip(gates_h).for_each(|(g, h)| *g += h);
        sigmoid_all(gates);
        let (reset, update) = gates.split_at(n);
        for ((c, h), r) in candidate.iter_mut().zip(candidate_h).zip(reset) {
            *c = fma(*h, *r, *c);
        }
        tanh_all(candidate);
        for ((h, c), z) in self.hidden.iter_mut().zip(candidate).zip(update) {
            *h = fma(*z, *h - *c, *c);
        }
    }
}

const NORM_EPSILON: f32 = 1e-5;

/// Layer normalisation over one vector.
pub struct LayerNorm {
    weight: Vec<f32>,
    bias: Vec<f32>,
}

impl LayerNorm {
    pub fn load(w: &Weights, name: &str, size: usize) -> Result<Self, LoadError> {
        Ok(Self {
            weight: w.get(&format!("{name}.weight"), &[size])?,
            bias: w.get(&format!("{name}.bias"), &[size])?,
        })
    }

    pub fn apply(&self, x: &mut [f32]) {
        let n = x.len() as f32;
        let mean = x.iter().sum::<f32>() / n;
        let variance = x.iter().map(|v| (v - mean) * (v - mean)).sum::<f32>() / n;
        let scale = 1.0 / (variance + NORM_EPSILON).sqrt();
        for ((v, w), b) in x.iter_mut().zip(&self.weight).zip(&self.bias) {
            *v = (*v - mean) * scale * w + b;
        }
    }

    /// Normalises over the channels of `[channel][band]` data, separately per band.
    pub fn apply_per_band(&self, x: &[f32], y: &mut [f32]) {
        let x = x.as_chunks::<BANDS>().0;
        let y = y.as_chunks_mut::<BANDS>().0;
        let n = x.len() as f32;
        let mut mean = [0.0f32; BANDS];
        for x in x {
            mean.iter_mut().zip(x).for_each(|(m, v)| *m += v);
        }
        mean.iter_mut().for_each(|m| *m /= n);
        let mut scale = [0.0f32; BANDS];
        for x in x {
            for b in 0..BANDS {
                let d = x[b] - mean[b];
                scale[b] = fma(d, d, scale[b]);
            }
        }
        for s in &mut scale {
            *s = 1.0 / (*s / n + NORM_EPSILON).sqrt();
        }
        for (((y, x), w), bias) in y.iter_mut().zip(x).zip(&self.weight).zip(&self.bias) {
            for b in 0..BANDS {
                y[b] = (x[b] - mean[b]) * scale[b] * w + bias;
            }
        }
    }
}

/// A matrix whose rows are mostly zero outside one short range, such as a mel filter
/// bank.
pub struct Banded {
    rows: Vec<(usize, Vec<f32>)>,
}

impl Banded {
    /// Builds the matrix that maps `bins` to `BANDS` from weights `[bins][BANDS]`.
    pub fn from_columns(weight: &[f32]) -> Self {
        let rows = (0..BANDS)
            .map(|band| {
                let column: Vec<f32> = weight.iter().skip(band).step_by(BANDS).copied().collect();
                let start = column.iter().position(|&v| v != 0.0).unwrap_or(0);
                let end = column.iter().rposition(|&v| v != 0.0).map_or(0, |i| i + 1);
                (start, column[start..end.max(start)].to_vec())
            })
            .collect();
        Self { rows }
    }

    pub fn apply(&self, x: &[f32], y: &mut [f32]) {
        for ((start, w), y) in self.rows.iter().zip(y) {
            *y = w.iter().zip(&x[*start..]).map(|(w, x)| w * x).sum();
        }
    }
}

/// `y += x`
pub fn add(y: &mut [f32], x: &[f32]) {
    y.iter_mut().zip(x).for_each(|(y, x)| *y += x);
}
