//! Compressor and downward expander for native microphone PCM.

use crate::MicrophoneDynamics;

pub(crate) struct Processor {
    settings: MicrophoneDynamics,
    rate: u32,
    envelope: f32,
    gain: f32,
    attack: f32,
    release: f32,
}

impl Processor {
    pub(crate) fn new(settings: MicrophoneDynamics) -> Self {
        Self {
            settings,
            rate: 0,
            envelope: 0.0,
            gain: 1.0,
            attack: 0.0,
            release: 0.0,
        }
    }

    pub(crate) fn process(&mut self, rate: u32, samples: &mut [f32]) {
        if rate == 0 || (!self.settings.compressor && !self.settings.expander) {
            return;
        }
        if self.rate != rate {
            self.rate = rate;
            self.attack = 1.0 - (-1.0 / (0.004 * rate as f32)).exp();
            self.release = 1.0 - (-1.0 / (0.12 * rate as f32)).exp();
        }
        for sample in samples {
            let peak = sample.abs() / 32768.0;
            self.envelope += (peak - self.envelope)
                * if peak > self.envelope {
                    self.attack
                } else {
                    self.release
                };
            let expanding = self.settings.expander && self.envelope < 0.004;
            let target = if self.settings.compressor && self.envelope > 0.126 {
                (0.126 / self.envelope).powf(2.0 / 3.0)
            } else if expanding {
                (self.envelope / 0.004).sqrt().max(0.251)
            } else {
                1.0
            };
            self.gain += (target - self.gain) * if expanding { self.release } else { self.attack };
            *sample *= if self.settings.compressor {
                self.gain.min(0.98 / peak.max(0.98))
            } else {
                self.gain
            };
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn outgoing_microphone_dynamics_reduce_loud_and_quiet_levels_respectively() {
        for (settings, input, limit) in [
            (
                MicrophoneDynamics {
                    compressor: true,
                    expander: false,
                },
                26_000.0,
                10_000.0,
            ),
            (
                MicrophoneDynamics {
                    compressor: false,
                    expander: true,
                },
                32.0,
                22.0,
            ),
            (MicrophoneDynamics::default(), 32.0, 32.0),
        ] {
            let mut processor = Processor::new(settings);
            let mut frame = [input; 480];
            for _ in 0..100 {
                frame.fill(input);
                processor.process(48_000, &mut frame);
            }
            assert!(frame[479] > 0.0 && frame[479] <= limit);
        }
    }
}
