//! Mix soundboard clips into desktop speaker output.
use crate::soundboard;
use accordance_api::types::SoundboardClip;
use std::sync::{
    Arc, Mutex,
    atomic::{AtomicBool, AtomicU8, Ordering},
};

#[derive(Default)]
pub(crate) struct SoundboardOutput {
    pending: AtomicU8,
    recording: Mutex<Arc<[i16]>>,
    pub(crate) muted: AtomicBool,
}

const RECORDING: u8 = u8::MAX;
const RECORDING_RATE: usize = 48_000;

impl SoundboardOutput {
    pub(crate) fn play_recording(&self, samples: Arc<[i16]>) {
        if !self.muted.load(Ordering::Relaxed) {
            *self.recording.lock().unwrap() = samples;
            self.pending.store(RECORDING, Ordering::Release);
        }
    }

    pub(crate) fn play(&self, clip: SoundboardClip) {
        if !self.muted.load(Ordering::Relaxed) {
            self.pending.store(clip as u8 + 1, Ordering::Relaxed);
        }
    }
}

pub(crate) fn processor(
    soundboard: Arc<SoundboardOutput>,
) -> impl FnMut(u32, usize, &mut [i16]) + Send {
    let mut playing = 0;
    let mut elapsed = 0.0;
    let mut recording_position = 0;
    move |rate, channels, samples| {
        if rate == 0 || channels == 0 {
            return;
        }
        let pending = soundboard.pending.swap(0, Ordering::AcqRel);
        if soundboard.muted.load(Ordering::Relaxed) {
            playing = 0;
        } else if pending != 0 {
            playing = pending;
            elapsed = 0.0;
            recording_position = 0;
        }
        if playing == 0 {
            return;
        }
        // The speaker callback skips a block rather than waiting for the UI
        // to replace a recording. Recording storage stays owned by the slot.
        let recording = if playing == RECORDING {
            let Ok(recording) = soundboard.recording.try_lock() else {
                return;
            };
            Some(recording)
        } else {
            None
        };
        let preset = SoundboardClip::ALL.get(usize::from(playing.wrapping_sub(1)));
        let dt = 1.0 / rate as f32;
        for frame in samples.chunks_exact_mut(channels) {
            let value = if let Some(recording) = &recording {
                let Some(sample) = recording.get(recording_position / rate as usize) else {
                    playing = 0;
                    break;
                };
                recording_position += RECORDING_RATE;
                f32::from(*sample)
            } else if let Some(&clip) = preset {
                if elapsed >= soundboard::SECONDS {
                    playing = 0;
                    break;
                }
                soundboard::sample(clip, elapsed) * 32768.0
            } else {
                playing = 0;
                break;
            };
            // Link stereo channels and leave room for the clip without a hard
            // clip. When the voice mix already has room, leave its gain alone.
            let peak = f32::from(
                frame
                    .iter()
                    .map(|sample| sample.unsigned_abs())
                    .max()
                    .unwrap_or(0),
            );
            let headroom = (f32::from(i16::MAX) - value.abs()).max(0.0);
            let gain = headroom / peak.max(headroom).max(1.0);
            for sample in frame {
                *sample = (f32::from(*sample) * gain + value).round() as i16;
            }
            elapsed += dt;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn soundboard_is_mixed_and_stops_on_deafen() {
        let soundboard = Arc::new(SoundboardOutput::default());
        let mut process = processor(Arc::clone(&soundboard));
        let mut buffer = [0; 480];
        soundboard.play(SoundboardClip::Chime);
        process(48_000, 1, &mut buffer);
        assert!(buffer.iter().any(|&sample| sample != 0));
        soundboard.muted.store(true, Ordering::Relaxed);
        buffer.fill(0);
        process(48_000, 1, &mut buffer);
        assert_eq!(buffer, [0; 480]);
    }

    #[test]
    fn loud_voice_leaves_enough_headroom_for_a_recording() {
        let soundboard = Arc::new(SoundboardOutput::default());
        let mut process = processor(Arc::clone(&soundboard));
        soundboard.play_recording(Arc::from([16_384]));
        let mut stereo = [30_000, 15_000];
        process(48_000, 2, &mut stereo);
        assert_eq!(stereo, [32_767, 24_576]);
    }

    #[test]
    fn recorded_soundboard_audio_is_mixed_and_ends() {
        let soundboard = Arc::new(SoundboardOutput::default());
        let mut process = processor(Arc::clone(&soundboard));
        soundboard.play_recording(Arc::from([100, 200]));
        let mut buffer = [10; 4];
        process(48_000, 1, &mut buffer);
        assert_eq!(buffer, [110, 210, 10, 10]);
    }
}
