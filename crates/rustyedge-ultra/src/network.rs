//! One spectrum frame in, one enhanced spectrum frame out.

use crate::BINS;
use crate::stage1::Stage1;
use crate::stage2::Stage2;
use crate::weights::{LoadError, Weights};
use realfft::num_complex::Complex;

/// The network and its state for one audio stream.
pub struct Network {
    stage1: Stage1,
    stage2: Option<Stage2>,
    mask: Vec<f32>,
}

impl Network {
    pub fn load(model: &[u8]) -> Result<Self, LoadError> {
        let w = Weights::parse(model)?;
        Ok(Self {
            stage1: Stage1::load(&w)?,
            stage2: match w.contains("stage2.mel_analysis") {
                true => Some(Stage2::load(&w)?),
                false => None,
            },
            mask: vec![0.0; 2 * BINS],
        })
    }

    /// Replaces a noisy frame with the enhanced one.
    pub fn step(&mut self, frame: &mut [Complex<f32>; BINS]) {
        let noisy_re: [f32; BINS] = std::array::from_fn(|k| frame[k].re);
        let noisy_im: [f32; BINS] = std::array::from_fn(|k| frame[k].im);
        let magnitude: [f32; BINS] = std::array::from_fn(|k| frame[k].norm_sqr().sqrt());
        self.stage1.step(&magnitude, &mut self.mask);

        let (mut re, mut im) = ([0.0; BINS], [0.0; BINS]);
        for (k, m) in self.mask.as_chunks::<2>().0.iter().enumerate() {
            let mut m = Complex::new(expand(m[0]), expand(m[1]));
            if self.stage2.is_none() {
                // The single-stage model only ever attenuates.
                m /= m.norm_sqr().sqrt().max(1.0);
            }
            let y = frame[k] * m;
            (re[k], im[k]) = (y.re, y.im);
        }
        if let Some(stage2) = &mut self.stage2 {
            stage2.step([&noisy_re, &noisy_im, &magnitude], &mut re, &mut im);
        }
        for (k, v) in frame.iter_mut().enumerate() {
            *v = Complex::new(re[k], im[k]);
        }
    }
}

/// Undoes the compression the mask was trained with.
fn expand(m: f32) -> f32 {
    let m = m.clamp(-9.9, 9.9);
    10.0 * ((10.0 + m) / (10.0 - m)).ln()
}
