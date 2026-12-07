//! Local call earcons and soundboard previews, independent of voice capture.
//! Join and leave reverse a soft bell interval. The invite has its own motif.

use accordance_api::types::SoundboardClip;
use std::f32::consts::TAU;

const RATE: u32 = 48_000;
const SAMPLES: usize = 11_520; // 240 ms
const RING_SAMPLES: usize = 148_800; // 3.10 seconds

pub(crate) enum Cue {
    Join,
    Leave,
    MemberJoin,
    MemberLeave,
    Ring,
    Soundboard(SoundboardClip),
    Recording(std::sync::Arc<[i16]>),
}

fn sample_count(cue: &Cue) -> usize {
    match cue {
        Cue::Join | Cue::Leave | Cue::MemberJoin | Cue::MemberLeave => SAMPLES,
        Cue::Ring => RING_SAMPLES,
        Cue::Soundboard(_) => (voice_engine::SOUNDBOARD_SECONDS * RATE as f32) as usize,
        Cue::Recording(samples) => samples.len(),
    }
}

fn samples(cue: Cue) -> impl Iterator<Item = f32> {
    (0..sample_count(&cue)).map(move |i| {
        let t = i as f32 / RATE as f32;
        let (first, second, gain) = match &cue {
            Cue::Join => (523.25, 659.25, 1.0),
            Cue::Leave => (659.25, 523.25, 1.0),
            Cue::MemberJoin => (587.33, 739.99, 0.7),
            Cue::MemberLeave => (739.99, 587.33, 0.7),
            Cue::Ring => return ring(t),

            Cue::Soundboard(clip) => return voice_engine::soundboard_sample(*clip, t),
            Cue::Recording(samples) => return f32::from(samples[i]) / 32768.0,
        };
        (bell(t, first, 0.13) * 0.10 + bell(t - 0.085, second, 0.15) * 0.13) * gain
    })
}

fn ring(time: f32) -> f32 {
    const STEP: f32 = 0.18;
    // Two bars in C major. The lead climbs in the second phrase and
    // resolves on the last beat.
    const LEAD: &[(u8, f32, f32)] = &[
        (0, 659.25, 0.16),
        (1, 783.99, 0.16),
        (2, 880.00, 0.28),
        (4, 783.99, 0.16),
        (5, 587.33, 0.16),
        (6, 659.25, 0.29),
        (8, 659.25, 0.16),
        (9, 880.00, 0.16),
        (10, 1046.50, 0.28),
        (12, 987.77, 0.16),
        (13, 783.99, 0.16),
        (14, 523.25, 0.40),
    ];
    let lead = |time| {
        LEAD.iter()
            .map(|&(step, hz, length)| ring_note(time - f32::from(step) * STEP, hz, length))
            .sum::<f32>()
    };
    let mut backing = 0.0;
    for (step, root, chord) in [
        (0, 130.81, [261.63, 329.63, 392.00]),
        (4, 98.00, [246.94, 293.66, 392.00]),
        (8, 110.00, [261.63, 329.63, 440.00]),
        (12, 87.31, [261.63, 349.23, 440.00]),
    ] {
        let t = time - step as f32 * STEP;
        for hz in chord {
            backing += 0.012 * ring_note(t - STEP, hz, 0.46);
        }
        backing += 0.048 * ring_note(t, root * 2.0, 0.16);
        backing += 0.040 * ring_note(t - 2.0 * STEP, root, 0.19);
        backing += 0.032 * ring_note(t - 3.0 * STEP, root * 2.0, 0.15);
    }

    0.132 * lead(time) + 0.038 * lead(time - 0.135) + backing
}

fn ring_note(time: f32, frequency: f32, duration: f32) -> f32 {
    if !(0.0..duration).contains(&time) {
        return 0.0;
    }

    let phase = TAU * frequency * time;
    let attack = (time / 0.006).min(1.0);
    let tail = (1.0 - time / duration).powi(2);
    // Band-limited pulse harmonics and a slightly detuned second oscillator.
    let brightness = (-13.0 * time).exp();
    let pulse = (phase * 3.0).sin() / 3.0 + (phase * 5.0).sin() / 5.0;
    (phase.sin() * 0.76 + (phase * 1.007).sin() * 0.24 + pulse * brightness) * attack * tail
}

fn bell(time: f32, frequency: f32, duration: f32) -> f32 {
    if !(0.0..duration).contains(&time) {
        return 0.0;
    }

    let phase = TAU * frequency * time;
    let attack = (time / 0.008).min(1.0);
    let tail = (1.0 - time / duration).powi(2);
    let overtone = (phase * 2.0).sin() * 0.22 * (-27.0 * time).exp();

    (phase.sin() + overtone) * attack * tail
}

#[cfg(any(windows, target_os = "macos"))]
fn wave(cue: Cue) -> Vec<u8> {
    let data_size = (sample_count(&cue) as u32) * 2;
    let mut bytes = Vec::with_capacity(44 + data_size as usize);
    bytes.extend_from_slice(b"RIFF");
    bytes.extend_from_slice(&(36 + data_size).to_le_bytes());
    bytes.extend_from_slice(b"WAVEfmt ");
    bytes.extend_from_slice(&16_u32.to_le_bytes());
    bytes.extend_from_slice(&1_u16.to_le_bytes());
    bytes.extend_from_slice(&1_u16.to_le_bytes());
    bytes.extend_from_slice(&RATE.to_le_bytes());
    bytes.extend_from_slice(&(RATE * 2).to_le_bytes());
    bytes.extend_from_slice(&2_u16.to_le_bytes());
    bytes.extend_from_slice(&16_u16.to_le_bytes());
    bytes.extend_from_slice(b"data");
    bytes.extend_from_slice(&data_size.to_le_bytes());
    bytes.extend(pcm(cue));
    bytes
}

#[cfg(any(windows, target_os = "linux", target_os = "macos"))]
fn pcm(cue: Cue) -> impl Iterator<Item = u8> {
    samples(cue).flat_map(|sample| ((sample * f32::from(i16::MAX)).round() as i16).to_le_bytes())
}

#[cfg(not(target_arch = "wasm32"))]
#[derive(Default)]
pub(crate) struct Player;

#[cfg(not(target_arch = "wasm32"))]
impl Player {
    pub(crate) fn prepare(&self) {}

    pub(crate) fn play(&self, cue: Cue) {
        use std::sync::{OnceLock, mpsc};

        // Serialize cues so a leave followed immediately by a join stays audible.
        // Limit the backlog when several members arrive or leave together.
        static OUTPUT: OnceLock<Option<mpsc::SyncSender<Cue>>> = OnceLock::new();
        let output = OUTPUT.get_or_init(|| {
            let (send, receive) = mpsc::sync_channel(2);
            std::thread::Builder::new()
                .name("call-cues".into())
                .spawn(move || {
                    while let Ok(cue) = receive.recv() {
                        play_system(cue);
                    }
                })
                .ok()
                .map(|_| send)
        });
        if let Some(output) = output {
            let _ = output.try_send(cue);
        }
    }
}

#[cfg(target_os = "linux")]
fn play_system(cue: Cue) {
    use std::{
        io::{Seek, Write},
        process::{Command, Stdio},
        time::{Duration, Instant},
    };

    // A seekable temporary file avoids blocking on a pipe if a player never
    // starts consuming inputs. All fallbacks share a single deadline.
    let Ok(mut audio) = tempfile::tempfile() else {
        return;
    };
    let data: Vec<_> = pcm(cue).collect();
    if audio.write_all(&data).is_err() {
        return;
    }

    let id = voice_engine::LINUX_CALL_CUE_APP_ID;
    let property = format!("application.id={id}");
    let pipewire = format!("{{ application.id = \"{id}\" }}");
    let deadline = Instant::now() + Duration::from_secs(6);
    for (program, args) in [
        (
            "pw-play",
            &[
                "--raw",
                "--rate=48000",
                "--channels=1",
                "--format=s16",
                "--media-role=Notification",
                "--properties",
                &pipewire,
                "-",
            ][..],
        ),
        (
            "paplay",
            &[
                "--raw",
                "--rate=48000",
                "--channels=1",
                "--format=s16le",
                "--stream-name=Accordance call cue",
                "--property",
                &property,
            ][..],
        ),
        (
            "aplay",
            &["-q", "-t", "raw", "-f", "S16_LE", "-r", "48000", "-c", "1"][..],
        ),
    ] {
        if Instant::now() >= deadline || audio.rewind().is_err() {
            return;
        }
        let Ok(input) = audio.try_clone() else { return };
        let Ok(mut child) = Command::new(program)
            .args(args)
            .env("PULSE_PROP", &property)
            .stdin(Stdio::from(input))
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
        else {
            continue;
        };

        match wait_for_player(&mut child, deadline) {
            Ok(true) | Err(_) => return,
            Ok(false) => {}
        }
    }
}

#[cfg(target_os = "linux")]
fn wait_for_player(
    child: &mut std::process::Child,
    deadline: std::time::Instant,
) -> std::io::Result<bool> {
    use std::{
        io,
        time::{Duration, Instant},
    };

    let error = loop {
        match child.try_wait() {
            Ok(Some(status)) => return Ok(status.success()),
            Ok(None) if Instant::now() < deadline => std::thread::sleep(Duration::from_millis(10)),
            Ok(None) => break io::Error::new(io::ErrorKind::TimedOut, "audio player did not exit"),
            Err(error) => break error,
        }
    };
    let _ = child.kill();
    let _ = child.wait();
    Err(error)
}

#[cfg(windows)]
fn play_system(cue: Cue) {
    use windows::{
        Win32::Media::Audio::{PlaySoundW, SND_MEMORY, SND_NODEFAULT, SND_SYNC},
        core::PCWSTR,
    };

    let bytes = wave(cue);
    // SND_MEMORY treats the pointer as a WAV buffer. SND_SYNC keeps it
    // borrowed only until this call returns.
    unsafe {
        let _ = PlaySoundW(
            PCWSTR::from_raw(bytes.as_ptr().cast()),
            None,
            SND_MEMORY | SND_NODEFAULT | SND_SYNC,
        );
    }
}

#[cfg(target_os = "macos")]
fn play_system(cue: Cue) {
    use std::io::Write;

    if let Ok(mut file) = tempfile::Builder::new().suffix(".wav").tempfile()
        && file.write_all(&wave(cue)).is_ok()
    {
        let _ = std::process::Command::new("/usr/bin/afplay")
            .arg(file.path())
            .status();
    }
}

#[cfg(not(any(
    target_arch = "wasm32",
    target_os = "linux",
    target_os = "macos",
    windows
)))]
fn play_system(_: Cue) {}

#[cfg(target_arch = "wasm32")]
#[derive(Default)]
pub(crate) struct Player {
    context: std::cell::RefCell<Option<web_sys::AudioContext>>,
    queued_until: std::cell::Cell<f64>,
}

#[cfg(target_arch = "wasm32")]
impl Player {
    pub(crate) fn prepare(&self) {
        let mut context = self.context.borrow_mut();
        if context.is_none() {
            *context = web_sys::AudioContext::new().ok();
        }
        if let Some(context) = context.as_ref()
            && context.state() == web_sys::AudioContextState::Suspended
        {
            let _ = context.resume();
        }
    }

    pub(crate) fn play(&self, cue: Cue) {
        let context = self.context.borrow();
        let Some(context) = context.as_ref() else {
            return;
        };
        let now = context.current_time();
        let start = now.max(self.queued_until.get());
        if start - now > 0.48
            && matches!(
                cue,
                Cue::Join | Cue::Leave | Cue::MemberJoin | Cue::MemberLeave | Cue::Ring
            )
        {
            return;
        }

        let frames = sample_count(&cue);
        let Ok(buffer) = context.create_buffer(1, frames as u32, RATE as f32) else {
            return;
        };
        let pcm: Vec<_> = samples(cue).collect();
        if buffer.copy_to_channel(&pcm, 0).is_err() {
            return;
        }
        let Ok(source) = context.create_buffer_source() else {
            return;
        };
        source.set_buffer(Some(&buffer));
        if source
            .connect_with_audio_node(&context.destination())
            .is_ok()
            && source.start_with_when(start).is_ok()
        {
            self.queued_until
                .set(start + frames as f64 / f64::from(RATE));
        }
    }
}

#[cfg(target_arch = "wasm32")]
impl Drop for Player {
    fn drop(&mut self) {
        if let Some(context) = self.context.get_mut().take() {
            let _ = context.close();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[cfg(target_os = "linux")]
    #[test]
    fn stalled_player_is_killed_and_reaped() {
        use std::{
            io,
            process::Command,
            time::{Duration, Instant},
        };
        let mut child = Command::new("sleep").arg("60").spawn().unwrap();
        let result = wait_for_player(&mut child, Instant::now() + Duration::from_millis(25));
        assert_eq!(result.unwrap_err().kind(), io::ErrorKind::TimedOut);
        assert!(child.try_wait().unwrap().is_some());
    }

    #[test]
    fn local_soundboard_preview_uses_only_the_requested_clip() {
        for clip in SoundboardClip::ALL {
            let preview: Vec<_> = samples(Cue::Soundboard(clip)).collect();
            assert_eq!(preview.len(), RATE as usize);
            assert!(preview.iter().any(|sample| *sample != 0.0));
            assert!(preview.iter().enumerate().all(|(i, sample)| {
                *sample == voice_engine::soundboard_sample(clip, i as f32 / RATE as f32)
            }));
        }
    }

    #[test]
    fn invite_ring_has_a_full_hook_a_quiet_delay_and_headroom() {
        let pcm: Vec<_> = samples(Cue::Ring).collect();
        assert_eq!(pcm.len(), RING_SAMPLES);
        assert_eq!(pcm[0], 0.0);
        assert_eq!(pcm[RING_SAMPLES - 1], 0.0);
        let peak = |start: usize, end: usize| {
            pcm[start..end]
                .iter()
                .map(|sample| sample.abs())
                .fold(0.0, f32::max)
        };
        assert!(peak(0, 2_400) > 0.08);
        assert!(peak(69_120, 76_800) > 0.08);
        assert!(peak(120_960, 127_680) > 0.08);
        let delayed_tail = peak(139_680, 145_440);
        assert!(delayed_tail > 0.001 && delayed_tail < 0.035);
        assert!(peak(0, RING_SAMPLES) < 0.25);
    }

    #[test]
    fn cues_have_opposite_intervals_and_smooth_headroom() {
        fn fundamental_strength(pcm: &[f32], offset: usize, frequency: f32) -> f32 {
            let (sin, cos) = pcm[offset..offset + 1_920].iter().enumerate().fold(
                (0.0, 0.0),
                |(sin, cos), (i, &sample)| {
                    let phase = TAU * frequency * i as f32 / RATE as f32;
                    (sin + sample * phase.sin(), cos + sample * phase.cos())
                },
            );
            sin.hypot(cos)
        }

        for (cue, first, second, max_peak) in [
            (Cue::Join, 523.25, 659.25, 0.25),
            (Cue::Leave, 659.25, 523.25, 0.25),
            (Cue::MemberJoin, 587.33, 739.99, 0.09),
            (Cue::MemberLeave, 739.99, 587.33, 0.09),
        ] {
            let pcm: Vec<_> = samples(cue).collect();
            assert_eq!(pcm.len(), SAMPLES);
            assert_eq!(pcm[0], 0.0);
            assert_eq!(pcm[SAMPLES - 1], 0.0);
            assert!(pcm.iter().all(|sample| sample.abs() < max_peak));
            assert!(
                fundamental_strength(&pcm, 480, first)
                    > 3.0 * fundamental_strength(&pcm, 480, second)
            );
            assert!(
                fundamental_strength(&pcm, 6_480, second)
                    > 3.0 * fundamental_strength(&pcm, 6_480, first)
            );
        }
    }
}
