//! Applies a speech-probability gate to 10 ms RNNoise frames at 48 kHz.
//!
//! Audio is held back [`LOOKAHEAD`] frames (10 ms each) so the gate is already
//! open when a phrase's first syllable leaves. Shared by the desktop capture
//! processor and the browser worklet. Tuned with `examples/mic_chain.rs`
//! (docs/PLAN-NOTES.md, "Speech-aware gate tuning").

mod detector;
mod model;

const RNNOISE: (f32, f32) = (0.60, 0.30);
const SILERO: (f32, f32) = (0.30, 0.25);
const HOLD_FRAMES: u8 = 20;
const LOOKAHEAD: usize = 1;
/// gain change per sample at 48 kHz: open in 2 ms, close in 80 ms
const OPEN_STEP: f32 = 1.0 / 96.0;
const CLOSE_STEP: f32 = 1.0 / 3840.0;
const FRAME: usize = 480;

pub struct SpeechGate {
    detector: Option<Box<detector::Detector>>,
    raw_delay: [f32; FRAME],
    pending: [[f32; FRAME]; LOOKAHEAD],
    next: usize,
    hold: u8,
    gain: f32,
}

impl Default for SpeechGate {
    fn default() -> Self {
        Self {
            detector: detector::Detector::new().map(Box::new),
            ..Self::rnnoise()
        }
    }
}

impl SpeechGate {
    /// Baseline for offline comparisons, also used when Silero is unavailable.
    pub fn rnnoise() -> Self {
        Self {
            detector: None,
            raw_delay: [0.0; FRAME],
            pending: [[0.0; FRAME]; LOOKAHEAD],
            next: 0,
            hold: 0,
            gain: 0.0,
        }
    }

    /// Holds `output` back by the lookahead, or `input` by as much in all when
    /// `denoise` is off and the detector only decides whether to open.
    pub fn prepare(
        &mut self,
        input: &[f32; FRAME],
        output: &mut [f32],
        denoise: bool,
        fallback: f32,
    ) {
        let prediction = self.detector.as_mut().and_then(|d| d.update(input));
        let (p, (start, keep)) = match prediction {
            Some(score) => (score, SILERO),
            None => (fallback, RNNOISE),
        };
        if p >= start || (self.hold > 0 && p >= keep) {
            self.hold = HOLD_FRAMES;
        }
        // RNNoise overlap-add outputs the preceding frame. Delay raw audio
        // equally when using the model only to decide whether to open.
        if !denoise {
            output.copy_from_slice(&self.raw_delay);
        }
        self.raw_delay.copy_from_slice(input);
        if let Some(pending) = self.pending.get_mut(self.next) {
            output.swap_with_slice(pending);
            self.next = (self.next + 1) % self.pending.len();
        }
    }

    /// Applies the latest gate decision after choosing the suppression model. Audio is
    /// at least 1 + [`LOOKAHEAD`] frames old.
    pub fn apply(&mut self, output: &mut [f32]) {
        let open = self.hold > 0;
        self.hold = self.hold.saturating_sub(1);
        for sample in output {
            if open {
                self.gain = (self.gain + OPEN_STEP).min(1.0);
            } else {
                self.gain = (self.gain - CLOSE_STEP).max(0.0);
            }
            *sample *= self.gain;
        }
    }
}

#[cfg(all(test, not(target_arch = "wasm32")))]
mod tests {
    use super::*;

    impl SpeechGate {
        fn process(
            &mut self,
            input: &[f32; FRAME],
            output: &mut [f32],
            probability: f32,
            denoise: bool,
        ) {
            self.prepare(input, output, denoise, probability);
            self.apply(output);
        }
    }

    #[test]
    fn rnnoise_covers_startup_then_silero_controls_the_gate() {
        let mut gate = SpeechGate::default();
        let mut output = [0.; FRAME];
        for _ in 0..3 {
            gate.process(&[0.; FRAME], &mut output, 0.9, false);
            assert_eq!(gate.hold, HOLD_FRAMES - 1);
        }
        for _ in 0..HOLD_FRAMES {
            gate.process(&[0.; FRAME], &mut output, 0.9, false);
        }
        assert_eq!(gate.hold, 0);
    }

    #[test]
    fn speech_gate_rejects_loud_non_speech_and_opens_ahead_of_speech() {
        let mut gate = SpeechGate::rnnoise();
        let loud = [0.8; FRAME];
        let mut output = [0.0; FRAME];
        for _ in 0..3 {
            gate.process(&loud, &mut output, 0.10, false);
            assert_eq!(output, [0.0; FRAME]);
        }

        // a quiet onset frame, then speech: the onset leaves 1 + LOOKAHEAD frames
        // later, by when the speech has opened the gate
        let onset = [0.1; FRAME];
        let speech = [0.3; FRAME];
        gate.process(&onset, &mut output, 0.1, false);
        gate.process(&speech, &mut output, 0.85, false);
        for _ in 0..LOOKAHEAD {
            gate.process(&speech, &mut output, 0.85, false);
        }
        assert_eq!(output[FRAME - 1], 0.1);

        // a pause the model is unsure of keeps it open; silence then closes it
        gate.process(&loud, &mut output, RNNOISE.1, false);
        assert_eq!(output[FRAME - 1], 0.3);
        for _ in 0..usize::from(HOLD_FRAMES) + LOOKAHEAD + 10 {
            gate.process(&loud, &mut output, 0.0, false);
        }
        assert_eq!(output, [0.0; FRAME]);
    }
}
