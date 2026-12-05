//! Short, synthesized clips shared by desktop and browser playback.
use accordance_api::types::SoundboardClip;
use std::f32::consts::TAU;

pub(crate) const SECONDS: f32 = 1.0;

pub(crate) fn sample(clip: SoundboardClip, seconds: f32) -> f32 {
    let note = |frequency: f32, length: f32| {
        if seconds >= length {
            return 0.0;
        }
        let gain = (seconds / 0.008).min(1.0) * (1.0 - seconds / length).powi(2);
        (TAU * frequency * seconds).sin() * gain
    };
    match clip {
        SoundboardClip::Chime => (note(880.0, 0.55) + 0.4 * note(1320.0, 0.32)) * 0.16,
        SoundboardClip::Drumroll => {
            let beat = if seconds < 0.72 {
                (seconds * 12.0).fract()
            } else {
                (seconds - 0.72) / 0.28
            };
            note(138.0, SECONDS) * (1.0 - beat).powi(2) * 0.25
        }
        SoundboardClip::Fanfare => {
            let frequencies = [523.25, 659.25, 783.99, 1046.50];
            let index = ((seconds * 4.0) as usize).min(frequencies.len() - 1);
            let within = (seconds * 4.0).fract() / 4.0;
            let phase = TAU * frequencies[index] * within;
            let gain = (within / 0.012).min(1.0) * ((0.25 - within) / 0.05).min(1.0);
            (phase.sin() + 0.25 * (phase * 2.0).sin()) * gain * 0.16
        }
    }
}
