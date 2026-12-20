use crate::model::Vad;

/// Only the detector sees the downsampled signal. Capture stays at 48 kHz.
pub(super) struct Detector {
    model: Vad,
    filter: Decimator,
    filled: usize,
    latest: Option<f32>,
}

impl Detector {
    pub fn new() -> Option<Self> {
        Some(Self {
            model: Vad::new()?,
            filter: Decimator::new(),
            filled: 0,
            latest: None,
        })
    }

    // Each 10 ms frame adds 160 samples. Use only completed 32 ms windows
    // and carry the remainder into the next window without delaying audio.
    pub fn update(&mut self, frame: &[f32; 480]) -> Option<f32> {
        for sample in self.filter.process(frame) {
            self.model.input()[self.filled] = sample;
            self.filled += 1;
            if self.filled == 512 {
                let score = self.model.process();
                self.latest = (0.0..=1.0).contains(&score).then_some(score);
                self.filled = 0;
            }
        }
        self.latest
    }
}

struct Decimator {
    taps: [f32; 63],
    buffer: [f32; 62 + 480],
}

impl Decimator {
    fn new() -> Self {
        // A 7.2 kHz low-pass with a Hamming window before 3:1 decimation.
        // Group delay is 31 input samples (0.65 ms) on the detector path.
        let mut taps = std::array::from_fn(|i| {
            let t = (i as f32 - 31.0) * std::f32::consts::PI;
            let sinc = if i == 31 { 0.3 } else { (0.3 * t).sin() / t };
            sinc * (0.54 + 0.46 * (t / 31.0).cos())
        });
        let scale = 1.0 / (32768.0 * taps.iter().sum::<f32>());
        for tap in &mut taps {
            *tap *= scale;
        }
        Self {
            taps,
            buffer: [0.0; 542],
        }
    }

    fn process(&mut self, frame: &[f32; 480]) -> [f32; 160] {
        self.buffer[62..].copy_from_slice(frame);
        let out = std::array::from_fn(|i| {
            let start = 3 * i + 2;
            self.taps
                .iter()
                .zip(&self.buffer[start..start + 63])
                .map(|(a, b)| a * b)
                .sum()
        });
        self.buffer.copy_within(480.., 0);
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn filter_preserves_level_and_rejects_aliases_across_blocks() {
        let mut filter = Decimator::new();
        let mut high = Decimator::new();
        let ultrasonic = std::array::from_fn(|i| [0., 16384., 0., -16384.][i % 4]);
        for block in 0..3 {
            let dc = filter.process(&[16384.; 480]);
            let alias = high.process(&ultrasonic);
            if block > 0 {
                assert!(dc.iter().all(|s| (s - 0.5).abs() < 0.00001));
                assert!(alias.iter().all(|s| s.abs() < 0.001));
            }
        }
    }

    #[test]
    fn windows_span_blocks_and_reset_for_each_stream() {
        let mut detector = Detector::new().unwrap();
        let mut last = None;
        for frame in 1..=32 {
            let score = detector.update(&[0.; 480]);
            assert_eq!(detector.filled, frame * 160 % 512);
            assert_eq!(score.is_some(), frame >= 4);
            if detector.filled >= 160 {
                assert_eq!(score, last);
            }
            last = score;
        }
        assert_eq!(Detector::new().unwrap().update(&[0.; 480]), None);
    }
}
