//! Desktop speaker processing, after WebRTC's mix.
use crate::{PlaybackDynamics, soundboard};
use accordance_api::types::SoundboardClip;
use std::sync::{
    Arc,
    atomic::{AtomicBool, AtomicU8, Ordering},
};

#[derive(Default)]
pub(crate) struct SoundboardOutput {
    pending: AtomicU8,
    pub(crate) muted: AtomicBool,
}

impl SoundboardOutput {
    pub(crate) fn play(&self, clip: SoundboardClip) {
        if !self.muted.load(Ordering::Relaxed) {
            self.pending.store(clip as u8 + 1, Ordering::Relaxed);
        }
    }
}

pub(crate) fn processor(
    settings: PlaybackDynamics,
    soundboard: Arc<SoundboardOutput>,
) -> impl FnMut(u32, usize, &mut [i16]) + Send {
    let (mut envelope, mut gain) = (0.0_f32, 1.0_f32);
    let (mut rate, mut attack, mut release) = (0, 0.0_f32, 0.0_f32);
    let mut playing = None;
    let mut elapsed = 0.0;
    move |sample_rate, channels, samples| {
        if sample_rate == 0 || channels == 0 {
            return;
        }
        let pending = soundboard.pending.swap(0, Ordering::Relaxed);
        if soundboard.muted.load(Ordering::Relaxed) {
            playing = None;
        } else if let Some(clip) = SoundboardClip::ALL.get(usize::from(pending.wrapping_sub(1))) {
            playing = Some(*clip);
            elapsed = 0.0;
        }
        if !settings.compressor && !settings.expander && playing.is_none() {
            return;
        }
        if rate != sample_rate {
            rate = sample_rate;
            attack = 1.0 - (-1.0 / (0.004 * rate as f32)).exp();
            release = 1.0 - (-1.0 / (0.12 * rate as f32)).exp();
        }
        let dt = 1.0 / rate as f32;
        for frame in samples.chunks_exact_mut(channels) {
            let peak = frame
                .iter()
                .map(|sample| sample.unsigned_abs())
                .max()
                .unwrap_or(0) as f32
                / 32768.0;
            envelope += (peak - envelope) * if peak > envelope { attack } else { release };
            let expanding = settings.expander && envelope < 0.004;
            let target = if settings.compressor && envelope > 0.126 {
                (0.126 / envelope).powf(2.0 / 3.0)
            } else if expanding {
                (envelope / 0.004).sqrt().max(0.251)
            } else {
                1.0
            };
            gain += (target - gain) * if expanding { release } else { attack };
            let gain = if settings.compressor {
                gain.min(0.98 / peak.max(0.98))
            } else {
                gain
            };
            let clip = if let Some(clip) = playing {
                let value = soundboard::sample(clip, elapsed);
                elapsed += dt;
                if elapsed >= soundboard::SECONDS {
                    playing = None;
                }
                value * 32768.0
            } else {
                0.0
            };
            for sample in frame {
                *sample = (f32::from(*sample) * gain + clip).round() as i16;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn compressor_reduces_loud_audio_and_expander_reduces_quiet_audio() {
        for (settings, input, limit) in [
            (
                PlaybackDynamics {
                    compressor: true,
                    expander: false,
                },
                26_000,
                10_000,
            ),
            (
                PlaybackDynamics {
                    compressor: false,
                    expander: true,
                },
                32,
                22,
            ),
        ] {
            let mut process = processor(settings, Arc::default());
            let mut buffer = [0; 960];
            for _ in 0..100 {
                for frame in buffer.chunks_exact_mut(2) {
                    frame.copy_from_slice(&[input, input / 2]);
                }
                process(48_000, 2, &mut buffer);
            }
            assert!(buffer[958] > 0 && buffer[958] < limit);
            assert!((buffer[958] - 2 * buffer[959]).abs() <= 1);
        }
    }

    #[test]
    fn soundboard_is_mixed_and_stops_on_deafen() {
        let soundboard = Arc::new(SoundboardOutput::default());
        let mut process = processor(PlaybackDynamics::default(), Arc::clone(&soundboard));
        let mut buffer = [0; 480];
        soundboard.play(SoundboardClip::Chime);
        process(48_000, 1, &mut buffer);
        assert!(buffer.iter().any(|&sample| sample != 0));
        soundboard.muted.store(true, Ordering::Relaxed);
        buffer.fill(0);
        process(48_000, 1, &mut buffer);
        assert_eq!(buffer, [0; 480]);
    }
}
