//! The discriminative network: from the magnitude spectrum to a complex mask.
//!
//! Both models contain it. A full-band path (two GRUs) and a per-band path look at 160
//! mel bands, each adjusted by an estimate of that band's signal-to-noise ratio, and a
//! stack of convolution blocks merges them.

use crate::BINS;
use crate::layers::{BANDS, BandDense, Banded, Dense, Gru, LayerNorm, Linear, add};
use crate::math::{sigmoid, sigmoid_all, silu_all, sin_cos_turns, tanh_all};
use crate::weights::{LoadError, Weights};

const CHANNELS: usize = 2 * BANDS;
const HIDDEN: usize = 256;
const FLOOR: f32 = 1e-10;

/// Tracks the noise level of each band and from it an SNR estimate.
struct SnrTracker {
    noise: [f32; BANDS],
    last_ratio: [f32; BANDS],
}

impl SnrTracker {
    fn new() -> Self {
        Self {
            noise: [0.0; BANDS],
            last_ratio: [0.0; BANDS],
        }
    }

    /// Returns a log-compressed SNR estimate per band.
    fn step(&mut self, x: &[f32; BANDS]) -> [f32; BANDS] {
        std::array::from_fn(|b| {
            let power = (x[b] * x[b]).max(FLOOR);
            let ratio = (power / self.noise[b].max(FLOOR)).max(1.0);
            let speech = sigmoid(1.5 * (10.0 * ratio.log10() - 3.0));
            let snr = 0.95 * self.last_ratio[b] + 0.05 * (ratio - 1.0);
            self.noise[b] = 0.98 * self.noise[b] + 0.02 * power * (1.0 - speech);
            self.last_ratio[b] = ratio;
            (2.0 + snr).ln()
        })
    }
}

/// Two pointwise layers with activations and a residual connection, over channels.
struct ConvBlock {
    /// Weights for two frames ago, one frame ago and now, if the block looks back.
    temporal: Option<Vec<f32>>,
    /// The inputs two frames ago and one frame ago.
    past: [Vec<f32>; 2],
    first: Dense,
    second: Dense,
    slope1: Vec<f32>,
    slope2: Vec<f32>,
}

impl ConvBlock {
    fn load(w: &Weights, index: usize) -> Result<Self, LoadError> {
        let name = format!("blender.blocks.{index}");
        let looks_back = index == 1 || index == 3;
        let depth1 = format!("{name}.depthwise1.weight");
        let (temporal, scale1) = if looks_back {
            (Some(w.get(&depth1, &[CHANNELS, 3])?), vec![1.0; CHANNELS])
        } else {
            (None, w.get(&depth1, &[CHANNELS])?)
        };
        let scale2 = w.get(&format!("{name}.depthwise2.weight"), &[CHANNELS])?;
        let dense = |part: &str, scale: &[f32]| {
            Dense::load_scaled(w, &format!("{name}.{part}"), CHANNELS, CHANNELS, scale)
        };
        Ok(Self {
            temporal,
            past: [vec![0.0; CHANNELS], vec![0.0; CHANNELS]],
            first: dense("pointwise1", &scale1)?,
            second: dense("pointwise2", &scale2)?,
            slope1: w.get(&format!("{name}.act1.weight"), &[CHANNELS])?,
            slope2: w.get(&format!("{name}.act2.weight"), &[CHANNELS])?,
        })
    }

    fn apply(&mut self, x: &mut [f32; CHANNELS]) {
        let mut a = [0.0; CHANNELS];
        let mut b = [0.0; CHANNELS];
        if let Some(kernel) = &self.temporal {
            let [older, old] = &mut self.past;
            for (c, k) in kernel.as_chunks::<3>().0.iter().enumerate() {
                a[c] = k[0] * older[c] + k[1] * old[c] + k[2] * x[c];
            }
            std::mem::swap(older, old);
            old.copy_from_slice(x);
            self.first.apply(&a, &mut b);
        } else {
            self.first.apply(x, &mut b);
        }
        prelu(&mut b, &self.slope1);
        self.second.apply(&b, &mut a);
        add(x, &a);
        prelu(x, &self.slope2);
    }
}

fn prelu(x: &mut [f32], slope: &[f32]) {
    for (v, s) in x.iter_mut().zip(slope) {
        *v *= if *v < 0.0 { *s } else { 1.0 };
    }
}

pub struct Stage1 {
    mel: Banded,
    mel_gain: Vec<f32>,
    mel_offset: Vec<f32>,

    full_snr: SnrTracker,
    full_frequencies: Vec<f32>,
    full_embed: [Dense; 2],
    full_film: Dense,
    norm1: LayerNorm,
    gru1: Gru<Dense>,
    gru2: Gru<Dense>,
    full_output: Dense,
    norm2: LayerNorm,

    band_snr: SnrTracker,
    band_frequencies: Vec<f32>,
    band_embed: [BandDense; 2],
    band_film: BandDense,
    band_dense: [Dense; 2],

    blocks: Vec<ConvBlock>,
    to_real: Dense,
    to_imag: Dense,

    waves: Vec<f32>,
    embedded: Vec<f32>,
}

impl Stage1 {
    pub fn load(w: &Weights) -> Result<Self, LoadError> {
        let band_scale1 = w.get("blender.sb_processor.0.depthwise1.weight", &[BANDS])?;
        let band_scale2 = w.get("blender.sb_processor.0.depthwise2.weight", &[BANDS])?;
        let band_dense = |part: &str, scale: &[f32]| {
            let name = format!("blender.sb_processor.0.{part}");
            Dense::load_scaled(w, &name, BANDS, BANDS, scale)
        };
        // A two-group convolution: the first group makes the first half of the
        // outputs. Outputs alternate real and imaginary parts, bin by bin.
        let merge = w.get("blender.final.weight", &[2 * BINS, BANDS])?;
        let merge_bias = w.get("blender.final.bias", &[2 * BINS])?;
        let group = |half: usize| {
            let rows = half * BINS..(half + 1) * BINS;
            Dense::new(
                &merge[rows.start * BANDS..rows.end * BANDS],
                &merge_bias[rows],
                BANDS,
            )
        };
        Ok(Self {
            mel: Banded::from_columns(&w.get("mel_scale.fb", &[BINS, BANDS])?),
            mel_gain: w.get("fb_norm.gamma", &[BANDS])?,
            mel_offset: w.get("fb_norm.beta", &[BANDS])?,
            full_snr: SnrTracker::new(),
            full_frequencies: w.get("snr_emb_fb.fourier_B", &[48])?,
            full_embed: [
                Dense::load(w, "snr_emb_fb.proj.0", 64, 96)?,
                Dense::load(w, "snr_emb_fb.proj.2", 64, 64)?,
            ],
            full_film: Dense::load(w, "fb_film", 2 * BANDS, 64)?,
            norm1: LayerNorm::load(w, "fb_model.layer_norm1", BANDS)?,
            gru1: Gru::<Dense>::load(w, "gru1", BANDS, HIDDEN)?,
            gru2: Gru::<Dense>::load(w, "gru2", HIDDEN, HIDDEN)?,
            full_output: Dense::load(w, "fb_model.fc_output_layer", BANDS, HIDDEN)?,
            norm2: LayerNorm::load(w, "fb_model.layer_norm2", BANDS)?,
            band_snr: SnrTracker::new(),
            band_frequencies: w.get("snr_emb_sb.fourier_B", &[32])?,
            band_embed: [
                BandDense::load(w, "snr_emb_sb.proj.0", 32, 64)?,
                BandDense::load(w, "snr_emb_sb.proj.2", 32, 32)?,
            ],
            band_film: BandDense::load(w, "sb_film", 2, 32)?,
            band_dense: [
                band_dense("pointwise1", &band_scale1)?,
                band_dense("pointwise2", &band_scale2)?,
            ],
            blocks: (0..5)
                .map(|i| ConvBlock::load(w, i))
                .collect::<Result<_, _>>()?,
            to_real: group(0),
            to_imag: group(1),
            waves: vec![0.0; 64 * BANDS],
            embedded: vec![0.0; 32 * BANDS],
        })
    }

    /// Writes the mask as `[2 * BINS]` values, still in the network's compressed scale,
    /// alternating real and imaginary parts.
    pub fn step(&mut self, magnitude: &[f32; BINS], mask: &mut [f32]) {
        let mut mel = [0.0; BANDS];
        self.mel.apply(magnitude, &mut mel);
        for ((v, g), o) in mel.iter_mut().zip(&self.mel_gain).zip(&self.mel_offset) {
            *v = *v * g + o;
        }

        // Full-band path.
        let snr = self.full_snr.step(&mel);
        let film = self.full_band_film(&snr);
        let (gain, offset) = film.split_at(BANDS);
        let mut h: [f32; BANDS] = std::array::from_fn(|b| mel[b] * (1.0 + gain[b]) + offset[b]);
        self.norm1.apply(&mut h);
        self.gru1.step(&h);
        self.gru2.step(&self.gru1.hidden);
        let mut full = [0.0; BANDS];
        self.full_output.apply(&self.gru2.hidden, &mut full);
        tanh_all(&mut full);
        self.norm2.apply(&mut full);

        // Per-band path.
        let snr = self.band_snr.step(&mel);
        let film = self.per_band_film(&snr);
        let (gain, offset) = film.split_at(BANDS);
        for b in 0..BANDS {
            mel[b] = mel[b] * (1.0 + gain[b]) + offset[b];
            full[b] = full[b] * (1.0 + gain[b]) + offset[b];
        }
        let (mut a, mut band) = ([0.0; BANDS], [0.0; BANDS]);
        self.band_dense[0].apply(&mel, &mut a);
        a.iter_mut().for_each(|v| *v = v.max(0.0));
        self.band_dense[1].apply(&a, &mut band);
        add(&mut band, &mel);
        sigmoid_all(&mut band);

        // Merge.
        let mut x = [0.0; CHANNELS];
        for (pair, (f, b)) in x
            .as_chunks_mut::<2>()
            .0
            .iter_mut()
            .zip(full.iter().zip(&band))
        {
            *pair = [*f, *b];
        }
        for block in &mut self.blocks {
            block.apply(&mut x);
        }
        let (low, high) = x.split_at(BANDS);
        let (first, second) = mask.split_at_mut(BINS);
        self.to_real.apply(low, first);
        self.to_imag.apply(high, second);
    }

    fn full_band_film(&self, snr: &[f32; BANDS]) -> [f32; 2 * BANDS] {
        let mut mean = [0.0; 96];
        let (cosines, sines) = mean.split_at_mut(48);
        let (mut sin, mut cos) = ([0.0; BANDS], [0.0; BANDS]);
        for ((f, c), s) in self.full_frequencies.iter().zip(cosines).zip(sines) {
            sin_cos_turns(*f, snr, &mut sin, &mut cos);
            *c = cos.iter().sum::<f32>() / BANDS as f32;
            *s = sin.iter().sum::<f32>() / BANDS as f32;
        }
        let (mut a, mut b) = ([0.0; 64], [0.0; 64]);
        self.full_embed[0].apply(&mean, &mut a);
        silu_all(&mut a);
        self.full_embed[1].apply(&a, &mut b);
        let mut film = [0.0; 2 * BANDS];
        self.full_film.apply(&b, &mut film);
        film
    }

    fn per_band_film(&mut self, snr: &[f32; BANDS]) -> [f32; 2 * BANDS] {
        let (cosines, sines) = self.waves.split_at_mut(32 * BANDS);
        let rows = cosines
            .as_chunks_mut::<BANDS>()
            .0
            .iter_mut()
            .zip(sines.as_chunks_mut::<BANDS>().0);
        for (f, (cos, sin)) in self.band_frequencies.iter().zip(rows) {
            sin_cos_turns(*f, snr, sin, cos);
        }
        self.band_embed[0].apply(&self.waves, &mut self.embedded);
        silu_all(&mut self.embedded);
        let hidden = &mut self.waves[..32 * BANDS];
        self.band_embed[1].apply(&self.embedded, hidden);
        let mut film = [0.0; 2 * BANDS];
        self.band_film.apply(hidden, &mut film);
        film
    }
}
