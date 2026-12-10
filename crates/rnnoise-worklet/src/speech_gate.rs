//! Applies a speech-probability gate to 10 ms RNNoise frames at 48 kHz.

const SPEECH_START: f32 = 0.60;
const SPEECH_CONTINUE: f32 = 0.40;
const HOLD_FRAMES: u8 = 15;
const FRAME: usize = nnnoiseless::DenoiseState::FRAME_SIZE;

pub(crate) struct SpeechGate {
    raw_delay: [f32; FRAME],
    hold: u8,
    gain: f32,
}

impl Default for SpeechGate {
    fn default() -> Self {
        Self {
            raw_delay: [0.0; FRAME],
            hold: 0,
            gain: 0.0,
        }
    }
}

impl SpeechGate {
    pub(crate) fn process(
        &mut self,
        input: &[f32],
        output: &mut [f32],
        speech_probability: f32,
        denoise: bool,
    ) {
        // RNNoise overlap-add outputs the preceding frame. Delay raw audio
        // equally when using the model only to decide whether to open.
        if !denoise {
            output.copy_from_slice(&self.raw_delay);
        }
        self.raw_delay.copy_from_slice(input);

        if speech_probability >= SPEECH_START
            || (self.hold > 0 && speech_probability >= SPEECH_CONTINUE)
        {
            self.hold = HOLD_FRAMES;
        }
        let open = self.hold > 0;
        self.hold = self.hold.saturating_sub(1);
        for sample in output {
            if open {
                self.gain = (self.gain + 1.0 / 96.0).min(1.0);
            } else {
                self.gain = (self.gain - 1.0 / 1920.0).max(0.0);
            }
            *sample *= self.gain;
        }
    }
}

#[cfg(all(test, not(target_arch = "wasm32")))]
mod tests {
    use super::*;

    #[test]
    fn speech_gate_rejects_loud_non_speech_and_preserves_the_previous_frame() {
        let mut gate = SpeechGate::default();
        let loud = [0.8; FRAME];
        let mut output = [0.0; FRAME];
        gate.process(&loud, &mut output, 0.10, false);
        gate.process(&loud, &mut output, 0.10, false);
        assert_eq!(output, [0.0; FRAME]);

        let onset = [0.1; FRAME];
        let speech = [0.3; FRAME];
        gate.process(&onset, &mut output, 0.1, false);
        gate.process(&speech, &mut output, 0.85, false);
        assert_eq!(output[FRAME - 1], 0.1);

        gate.process(&loud, &mut output, 0.45, false);
        assert_eq!(output[FRAME - 1], 0.3);
        for _ in 0..HOLD_FRAMES + 5 {
            gate.process(&loud, &mut output, 0.0, false);
        }
        assert_eq!(output, [0.0; FRAME]);
    }
}
