//! Framing: windowed transforms with overlap-add, and adapting block sizes.

use crate::{BINS, HOP, LoadError, Network, WINDOW};
use realfft::num_complex::Complex;
use realfft::{ComplexToReal, RealFftPlanner, RealToComplex};
use std::collections::VecDeque;
use std::sync::Arc;

/// The lowest bins, centred on 0 and 31 Hz. The voice's fundamental is above them.
const RUMBLE_BINS: usize = 2;

/// Enhances one audio stream, [`HOP`] samples at a time.
///
/// Output lags input by one hop: each call returns the enhanced previous hop, and the
/// first call returns silence.
pub struct Denoiser {
    network: Network,
    rumble_cut: bool,
    forward: Arc<dyn RealToComplex<f32>>,
    inverse: Arc<dyn ComplexToReal<f32>>,
    scratch: Vec<Complex<f32>>,
    window: Vec<f32>,
    /// Undoes both windows and the transform's scale in the overlap.
    gain: Vec<f32>,
    previous_input: Option<[f32; HOP]>,
    tail: [f32; HOP],
    time: [f32; WINDOW],
    spectrum: [Complex<f32>; BINS],
}

impl Denoiser {
    /// `model` is the contents of a file made by `tools/convert.py`.
    pub fn new(model: &[u8]) -> Result<Self, LoadError> {
        let mut planner = RealFftPlanner::new();
        let forward = planner.plan_fft_forward(WINDOW);
        let inverse = planner.plan_fft_inverse(WINDOW);
        let scratch = forward.get_scratch_len().max(inverse.get_scratch_len());
        let window: Vec<f32> = (0..WINDOW)
            .map(|n| {
                let phase = std::f64::consts::TAU * n as f64 / WINDOW as f64;
                (0.5 - 0.5 * phase.cos()) as f32
            })
            .collect();
        let gain = (0..HOP)
            .map(|n| {
                let overlap = window[n].powi(2) + window[n + HOP].powi(2);
                1.0 / (overlap * WINDOW as f32)
            })
            .collect();
        Ok(Self {
            network: Network::load(model)?,
            rumble_cut: true,
            forward,
            inverse,
            scratch: vec![Complex::ZERO; scratch],
            window,
            gain,
            previous_input: None,
            tail: [0.0; HOP],
            time: [0.0; WINDOW],
            spectrum: [Complex::ZERO; BINS],
        })
    }

    /// Whether to remove everything below about 45 Hz, which is on by default. The models
    /// let rumble at those frequencies through; turn this off for upstream's exact output.
    pub fn set_rumble_cut(&mut self, on: bool) {
        self.rumble_cut = on;
    }

    /// Takes the next hop of input (full scale is ±1) and writes a hop of output.
    pub fn process(&mut self, input: &[f32; HOP], output: &mut [f32; HOP]) {
        let first = self.previous_input.is_none();
        let (old, new) = self.time.split_at_mut(HOP);
        match &self.previous_input {
            Some(previous) => old.copy_from_slice(previous),
            None => {
                // Mirror the first hop into the past, as upstream does.
                old[0] = 0.0;
                old[1..]
                    .iter_mut()
                    .zip(input[1..].iter().rev())
                    .for_each(|(o, i)| *o = *i);
            }
        }
        new.copy_from_slice(input);
        self.previous_input = Some(*input);

        self.apply_window();
        self.forward
            .process_with_scratch(&mut self.time, &mut self.spectrum, &mut self.scratch)
            .expect("buffer sizes are fixed");
        self.network.step(&mut self.spectrum);
        if self.rumble_cut {
            self.spectrum[..RUMBLE_BINS].fill(Complex::ZERO);
        }
        self.spectrum[0].im = 0.0;
        self.spectrum[BINS - 1].im = 0.0;
        self.inverse
            .process_with_scratch(&mut self.spectrum, &mut self.time, &mut self.scratch)
            .expect("buffer sizes are fixed");
        self.apply_window();

        for n in 0..HOP {
            output[n] = if first {
                0.0
            } else {
                (self.tail[n] + self.time[n]) * self.gain[n]
            };
        }
        self.tail.copy_from_slice(&self.time[HOP..]);
    }

    fn apply_window(&mut self) {
        for (v, w) in self.time.iter_mut().zip(&self.window) {
            *v *= w;
        }
    }
}

/// Runs a [`Denoiser`] on blocks of a fixed size other than [`HOP`].
pub struct Stream {
    denoiser: Denoiser,
    block: usize,
    input: [f32; HOP],
    filled: usize,
    ready: VecDeque<f32>,
}

impl Stream {
    pub fn new(denoiser: Denoiser, block: usize) -> Self {
        assert!(block > 0, "the block size must not be zero");
        // Enough silence up front that a block never finds the queue short.
        let lead = HOP - gcd(block, HOP);
        let mut ready = VecDeque::with_capacity(lead + block + 2 * HOP);
        ready.resize(lead, 0.0);
        Self {
            denoiser,
            block,
            input: [0.0; HOP],
            filled: 0,
            ready,
        }
    }

    /// Samples by which the output lags the input.
    pub fn latency(&self) -> usize {
        2 * HOP - gcd(self.block, HOP)
    }

    /// Enhances one block in place. Most of the work happens in whichever call
    /// completes a hop, so the cost per call is uneven.
    ///
    /// # Panics
    ///
    /// If `samples` is not the block size given to [`Stream::new`].
    pub fn process(&mut self, samples: &mut [f32]) {
        assert_eq!(samples.len(), self.block, "unexpected block size");
        let mut rest = &*samples;
        while !rest.is_empty() {
            let (now, later) = rest.split_at(rest.len().min(HOP - self.filled));
            self.input[self.filled..][..now.len()].copy_from_slice(now);
            self.filled += now.len();
            rest = later;
            if self.filled == HOP {
                let mut output = [0.0; HOP];
                self.denoiser.process(&self.input, &mut output);
                self.ready.extend(output);
                self.filled = 0;
            }
        }
        for (s, v) in samples.iter_mut().zip(self.ready.drain(..self.block)) {
            *s = v;
        }
    }
}

fn gcd(a: usize, b: usize) -> usize {
    if b == 0 { a } else { gcd(b, a % b) }
}
