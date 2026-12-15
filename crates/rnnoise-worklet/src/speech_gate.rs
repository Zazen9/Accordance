//! Applies a speech-probability gate to 10 ms RNNoise frames at 48 kHz.
//!
//! Audio is held back [`LOOKAHEAD`] frames (10 ms each) so the gate is already
//! open when a phrase's first syllable leaves. Shared by the desktop capture
//! processor and the browser worklet. Tuned with `examples/mic_chain.rs`
//! (docs/PLAN-NOTES.md, "Speech-aware gate tuning").

const SPEECH_START: f32 = 0.60;
const SPEECH_CONTINUE: f32 = 0.30;
const HOLD_FRAMES: u8 = 20;
const LOOKAHEAD: usize = 1;
/// gain change per sample at 48 kHz: open in 2 ms, close in 80 ms
const OPEN_STEP: f32 = 1.0 / 96.0;
const CLOSE_STEP: f32 = 1.0 / 3840.0;
const FRAME: usize = nnnoiseless::DenoiseState::FRAME_SIZE;

pub(crate) struct SpeechGate {
    raw_delay: [f32; FRAME],
    pending: [[f32; FRAME]; LOOKAHEAD],
    next: usize,
    hold: u8,
    gain: f32,
}

impl Default for SpeechGate {
    fn default() -> Self {
        Self {
            raw_delay: [0.0; FRAME],
            pending: [[0.0; FRAME]; LOOKAHEAD],
            next: 0,
            hold: 0,
            gain: 0.0,
        }
    }
}

impl SpeechGate {
    /// Holds `output` back by the lookahead, or `input` by as much in all when
    /// `denoise` is off and RNNoise only decides whether to open.
    pub(crate) fn delay(&mut self, input: &[f32], output: &mut [f32], denoise: bool) {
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

    /// Applies the gate for the newest frame's `speech_probability` to audio that is
    /// at least 1 + [`LOOKAHEAD`] frames old.
    pub(crate) fn apply(&mut self, output: &mut [f32], speech_probability: f32) {
        if speech_probability >= SPEECH_START
            || (self.hold > 0 && speech_probability >= SPEECH_CONTINUE)
        {
            self.hold = HOLD_FRAMES;
        }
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
        fn process(&mut self, input: &[f32], output: &mut [f32], probability: f32, denoise: bool) {
            self.delay(input, output, denoise);
            self.apply(output, probability);
        }
    }

    #[test]
    fn speech_gate_rejects_loud_non_speech_and_opens_ahead_of_speech() {
        let mut gate = SpeechGate::default();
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
        gate.process(&loud, &mut output, SPEECH_CONTINUE, false);
        assert_eq!(output[FRAME - 1], 0.3);
        for _ in 0..usize::from(HOLD_FRAMES) + LOOKAHEAD + 10 {
            gate.process(&loud, &mut output, 0.0, false);
        }
        assert_eq!(output, [0.0; FRAME]);
    }
}
