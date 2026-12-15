//! The refinement network of the hybrid model: from the noisy spectrum and the first
//! stage's result to a correction that is added to that result.
//!
//! It alternates convolutions across bands with GRUs that run over time, one per band.

use crate::BINS;
use crate::layers::{BANDS, BandDense, Banded, Dense, Gru, LayerNorm, Linear, add};
use crate::math::{fma, silu_all};
use crate::weights::{LoadError, Weights};

const WIDTH: usize = 64;
const KERNEL: usize = 9;
const FEATURES: usize = 6;

struct BandConv {
    norm: LayerNorm,
    kernels: Vec<f32>,
    bias: Vec<f32>,
    widen: BandDense,
    narrow: BandDense,
}

impl BandConv {
    fn load(w: &Weights, index: usize) -> Result<Self, LoadError> {
        let name = format!("stage2.blocks.{index}");
        Ok(Self {
            norm: LayerNorm::load(w, &format!("{name}.norm"), WIDTH)?,
            kernels: w.get(&format!("{name}.depthwise.weight"), &[WIDTH, KERNEL])?,
            bias: w.get(&format!("{name}.depthwise.bias"), &[WIDTH])?,
            widen: BandDense::load(w, &format!("{name}.pointwise.0"), 2 * WIDTH, WIDTH)?,
            narrow: BandDense::load(w, &format!("{name}.pointwise.3"), WIDTH, 2 * WIDTH)?,
        })
    }

    fn apply(&self, x: &mut [f32], a: &mut [f32], wide: &mut [f32]) {
        self.norm.apply_per_band(x, a);
        let kernels = self.kernels.as_chunks::<KERNEL>().0;
        for ((row, kernel), &bias) in a
            .as_chunks_mut::<BANDS>()
            .0
            .iter_mut()
            .zip(kernels)
            .zip(&self.bias)
        {
            let mut padded = [0.0; BANDS + KERNEL - 1];
            padded[KERNEL / 2..][..BANDS].copy_from_slice(row);
            row.fill(bias);
            for (k, &w) in kernel.iter().enumerate() {
                for (y, &x) in row.iter_mut().zip(&padded[k..]) {
                    *y = fma(x, w, *y);
                }
            }
        }
        self.widen.apply(a, wide);
        silu_all(wide);
        self.narrow.apply(wide, a);
        add(x, a);
    }
}

struct BandGru {
    norm: LayerNorm,
    gru: Gru<BandDense>,
    output: BandDense,
}

impl BandGru {
    fn load(w: &Weights, index: usize, gru: &str) -> Result<Self, LoadError> {
        let name = format!("stage2.blocks.{index}");
        Ok(Self {
            norm: LayerNorm::load(w, &format!("{name}.norm"), WIDTH)?,
            gru: Gru::<BandDense>::load(w, gru, WIDTH, WIDTH)?,
            output: BandDense::load(w, &format!("{name}.proj"), WIDTH, WIDTH)?,
        })
    }

    fn apply(&mut self, x: &mut [f32], a: &mut [f32]) {
        self.norm.apply_per_band(x, a);
        self.gru.step(a);
        self.output.apply(&self.gru.hidden, a);
        add(x, a);
    }
}

pub struct Stage2 {
    mel: Banded,
    input: BandDense,
    convs: [BandConv; 3],
    grus: [BandGru; 2],
    norm: LayerNorm,
    output: BandDense,
    to_bins: Dense,
    x: Vec<f32>,
    a: Vec<f32>,
    wide: Vec<f32>,
}

impl Stage2 {
    pub fn load(w: &Weights) -> Result<Self, LoadError> {
        let to_bins = w.get("stage2.mel_to_linear.weight", &[BINS, BANDS])?;
        Ok(Self {
            mel: Banded::from_columns(&w.get("stage2.mel_analysis", &[BINS, BANDS])?),
            input: BandDense::load(w, "stage2.input_projection", WIDTH, FEATURES)?,
            convs: [
                BandConv::load(w, 0)?,
                BandConv::load(w, 2)?,
                BandConv::load(w, 4)?,
            ],
            grus: [
                BandGru::load(w, 1, "stage2.gru1")?,
                BandGru::load(w, 3, "stage2.gru2")?,
            ],
            norm: LayerNorm::load(w, "stage2.output_norm", WIDTH)?,
            output: BandDense::load(w, "stage2.output_projection", 2, WIDTH)?,
            to_bins: Dense::new(&to_bins, &[0.0; BINS], BANDS),
            x: vec![0.0; WIDTH * BANDS],
            a: vec![0.0; WIDTH * BANDS],
            wide: vec![0.0; 2 * WIDTH * BANDS],
        })
    }

    /// Adds the correction to the first stage's result `re`, `im`.
    pub fn step(&mut self, noisy: [&[f32; BINS]; 3], re: &mut [f32; BINS], im: &mut [f32; BINS]) {
        let magnitude: [f32; BINS] =
            std::array::from_fn(|k| (re[k] * re[k] + im[k] * im[k]).sqrt());
        let [noisy_re, noisy_im, noisy_magnitude] = noisy;
        let spectra = [noisy_re, noisy_im, &*re, &*im, noisy_magnitude, &magnitude];
        let mut features = [0.0; FEATURES * BANDS];
        for (row, spectrum) in features.as_chunks_mut::<BANDS>().0.iter_mut().zip(spectra) {
            self.mel.apply(spectrum, row);
        }
        let Self { x, a, wide, .. } = self;
        self.input.apply(&features, x);
        self.convs[0].apply(x, a, wide);
        self.grus[0].apply(x, a);
        self.convs[1].apply(x, a, wide);
        self.grus[1].apply(x, a);
        self.convs[2].apply(x, a, wide);
        self.norm.apply_per_band(x, a);
        let mut bands = [0.0; 2 * BANDS];
        self.output.apply(a, &mut bands);
        let mut bins = [0.0; BINS];
        for (part, out) in bands.as_chunks::<BANDS>().0.iter().zip([re, im]) {
            self.to_bins.apply(part, &mut bins);
            add(out, &bins);
        }
    }
}
