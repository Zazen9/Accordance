//! Runs speech plus synthetic room noise through the desktop microphone chain's Rust
//! half (noise cancellation, the speech-aware gate, dynamics) offline, writes WAV files to listen
//! to, and prints how much speech and noise came through.
//!
//! `cargo run --release -p voice-engine --example mic_chain -- --out <dir> <speech.wav>...`
//!
//! Each speech file must be 48 kHz mono 16-bit PCM, for example from
//! `ffmpeg -i in.wav -ar 48000 -ac 1 -c:a pcm_s16le speech.wav`. The clips are joined
//! with pauses of 0.3 to 2 s, then mixed with a fan, mains hum and keyboard clicks
//! (`--snr <dB>`, default 10) and, with `--noise <wav>`, a looped recording. The
//! output directory gets `clean.wav`, `noisy.wav` and one WAV per configuration.
//! `--recording <wav>` instead processes a real microphone recording (48 kHz mono
//! 16-bit) with each configuration and writes the WAVs, without scores.
//! `--score <name>=<wav>` adds another processor's output for the same `noisy.wav`
//! (the same arguments make the same mix) to the table.
//! Timing includes startup blocks and scheduling delays, excluding setup and file I/O.
//! `--vad <scores.txt>` compares isolation + RNNoise gating against isolation
//! gated by one external speech probability per 10 ms of this mix. A negative
//! score means unavailable. See tools/web-voice-check/ten-vad-trial.mjs.
//! WebRTC's echo canceller, gain control and level gate are not part of the chain.

use std::path::{Path, PathBuf};
use voice_engine::{MicrophoneDynamics, offline_capture_chain};

const RATE: usize = 48_000;
const BLOCK: usize = 480;

fn read_wav(path: &Path) -> Vec<f32> {
    let bytes = std::fs::read(path).unwrap_or_else(|e| panic!("{}: {e}", path.display()));
    assert!(
        &bytes[0..4] == b"RIFF" && &bytes[8..12] == b"WAVE",
        "not a WAV file"
    );
    let (mut at, mut format) = (12, None);
    while at + 8 <= bytes.len() {
        let id = &bytes[at..at + 4];
        let size = u32::from_le_bytes(bytes[at + 4..at + 8].try_into().unwrap()) as usize;
        let body = &bytes[at + 8..(at + 8 + size).min(bytes.len())];
        if id == b"fmt " {
            let channels = u16::from_le_bytes([body[2], body[3]]);
            let rate = u32::from_le_bytes(body[4..8].try_into().unwrap());
            let bits = u16::from_le_bytes([body[14], body[15]]);
            format = Some((channels, rate, bits));
        } else if id == b"data" {
            assert_eq!(
                format,
                Some((1, RATE as u32, 16)),
                "{}: needs 48 kHz mono 16-bit PCM",
                path.display()
            );
            return body
                .as_chunks::<2>()
                .0
                .iter()
                .map(|&pair| f32::from(i16::from_le_bytes(pair)))
                .collect();
        }
        at += 8 + size + (size & 1);
    }
    panic!("{}: no data chunk", path.display());
}

fn write_wav(path: &Path, samples: &[f32]) {
    let mut bytes = Vec::with_capacity(44 + samples.len() * 2);
    let data = (samples.len() * 2) as u32;
    bytes.extend_from_slice(b"RIFF");
    bytes.extend_from_slice(&(36 + data).to_le_bytes());
    bytes.extend_from_slice(b"WAVEfmt ");
    bytes.extend_from_slice(&16u32.to_le_bytes());
    bytes.extend_from_slice(&1u16.to_le_bytes());
    bytes.extend_from_slice(&1u16.to_le_bytes());
    bytes.extend_from_slice(&(RATE as u32).to_le_bytes());
    bytes.extend_from_slice(&(RATE as u32 * 2).to_le_bytes());
    bytes.extend_from_slice(&2u16.to_le_bytes());
    bytes.extend_from_slice(&16u16.to_le_bytes());
    bytes.extend_from_slice(b"data");
    bytes.extend_from_slice(&data.to_le_bytes());
    for sample in samples {
        bytes.extend_from_slice(&(sample.round().clamp(-32768.0, 32767.0) as i16).to_le_bytes());
    }
    std::fs::write(path, bytes).unwrap();
}

struct Random(u32);

impl Random {
    /// uniform in -1..1
    fn next(&mut self) -> f32 {
        self.0 = self.0.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
        f32::from((self.0 >> 16) as u16) / 32_768.0 - 1.0
    }
}

fn energy(samples: &[f32]) -> f64 {
    samples.iter().map(|&s| f64::from(s) * f64::from(s)).sum()
}

fn db(ratio: f64) -> f64 {
    10.0 * ratio.max(1e-12).log10()
}

fn process(
    name: &str,
    noisy: &[f32],
    dynamics: MicrophoneDynamics,
    gate: bool,
    denoise: bool,
    isolate: bool,
) -> Vec<f32> {
    let mut chain = offline_capture_chain(dynamics, gate, denoise, isolate);
    let mut processed = noisy.to_vec();
    let mut times = Vec::with_capacity(noisy.len() / BLOCK);
    for block in processed.as_chunks_mut::<BLOCK>().0 {
        let start = std::time::Instant::now();
        chain(block);
        times.push(start.elapsed().as_secs_f64() * 1000.0);
    }
    if !times.is_empty() {
        times.sort_unstable_by(f64::total_cmp);
        let mean = times.iter().sum::<f64>() / times.len() as f64;
        let p99 = times[(times.len() * 99).div_ceil(100) - 1];
        let over = times.iter().filter(|&&ms| ms > 10.0).count();
        eprintln!(
            "{name}: wall ms/10 ms block, mean {mean:.3}, p99 {p99:.3}, over 10 ms {over}/{}",
            times.len()
        );
    }
    processed
}

/// Processes a real microphone recording with each configuration, for listening;
/// without clean speech there is nothing to score.
fn process_recording(noisy: &[f32], out: &Path) {
    let noisy = &noisy[..noisy.len() / BLOCK * BLOCK];
    for (name, denoise, gate, isolate) in [
        ("rnnoise", true, false, false),
        ("gate", false, true, false),
        ("rnnoise+gate", true, true, false),
        ("isolation", true, false, true),
        ("isolation+gate", true, true, true),
    ] {
        let processed = process(
            name,
            noisy,
            MicrophoneDynamics::default(),
            gate,
            denoise,
            isolate,
        );
        write_wav(&out.join(format!("{name}.wav")), &processed);
    }
    println!("wrote {}", out.display());
}

fn main() {
    let mut out = None;
    let mut snr = 10.0f32;
    let mut noise_file = None;
    let mut recording = None;
    let mut speech = Vec::new();
    let mut scored = Vec::new();
    let mut vad = None;
    let mut args = std::env::args().skip(1);
    while let Some(arg) = args.next() {
        match arg.as_str() {
            "--out" => out = args.next().map(PathBuf::from),
            "--snr" => {
                snr = args
                    .next()
                    .and_then(|v| v.parse().ok())
                    .expect("--snr <dB>")
            }
            "--noise" => noise_file = args.next().map(PathBuf::from),
            "--recording" => recording = args.next().map(PathBuf::from),
            "--vad" => vad = Some(args.next().expect("--vad <scores.txt>")),
            "--score" => {
                let arg = args.next().expect("--score <name>=<wav>");
                let (name, path) = arg.split_once('=').expect("--score <name>=<wav>");
                scored.push((name.to_owned(), read_wav(Path::new(path))));
            }
            _ => speech.push(read_wav(Path::new(&arg))),
        }
    }
    let out = out.expect("--out <dir>");
    std::fs::create_dir_all(&out).unwrap();
    if let Some(path) = recording {
        assert!(vad.is_none(), "--vad requires a scored mix");
        process_recording(&read_wav(&path), &out);
        return;
    }
    assert!(!speech.is_empty(), "give at least one speech WAV");

    // clean speech: each clip three times, separated by pauses of varied length
    let pauses = [0.3, 2.0, 0.6, 1.2, 0.4, 1.6];
    let mut clean = vec![0.0f32; RATE];
    for (i, clip) in speech.iter().cycle().take(speech.len() * 3).enumerate() {
        clean.extend_from_slice(clip);
        clean.extend(std::iter::repeat_n(
            0.0,
            (pauses[i % pauses.len()] * RATE as f32) as usize,
        ));
    }
    clean.extend(std::iter::repeat_n(0.0, RATE));
    clean.truncate(clean.len() / BLOCK * BLOCK);

    // speech activity per block, from the clean signal
    let peak_block = clean.chunks(BLOCK).map(energy).fold(0.0, f64::max);
    let active: Vec<bool> = clean
        .chunks(BLOCK)
        .map(|block| db(energy(block) / peak_block) > -40.0)
        .collect();

    // noise: fan rumble, 100 Hz hum and its harmonics, keyboard clicks
    let mut random = Random(7);
    let (mut fan, mut fan2) = (0.0f32, 0.0f32);
    let mut noise: Vec<f32> = (0..clean.len())
        .map(|n| {
            fan = 0.995 * fan + 0.05 * random.next();
            fan2 = 0.9 * fan2 + 0.1 * fan;
            let t = n as f32 / RATE as f32;
            let hum = (2.0 * std::f32::consts::PI * 100.0 * t).sin()
                + 0.5 * (2.0 * std::f32::consts::PI * 200.0 * t).sin()
                + 0.25 * (2.0 * std::f32::consts::PI * 300.0 * t).sin();
            fan2 * 4.0 + hum * 0.05
        })
        .collect();
    let mut at = RATE / 3;
    while at + RATE / 50 < noise.len() {
        let loudness = 0.6 + 0.4 * random.next().abs();
        for k in 0..RATE / 50 {
            noise[at + k] += random.next() * loudness * (-(k as f32) / 120.0).exp() * 3.0;
        }
        at += RATE / 12 + (random.next().abs() * (RATE / 4) as f32) as usize;
    }
    if let Some(path) = noise_file {
        let recorded = read_wav(&path);
        let scale = (energy(&noise) / energy(&recorded) * (recorded.len() as f64)
            / (noise.len() as f64))
            .sqrt() as f32;
        for (n, sample) in noise.iter_mut().enumerate() {
            *sample += recorded[n % recorded.len()] * scale;
        }
    }
    let speech_power = energy(&clean) / active.iter().filter(|&&a| a).count() as f64;
    let noise_power = energy(&noise) / active.len() as f64;
    let gain = (speech_power / noise_power / 10f64.powf(f64::from(snr) / 10.0)).sqrt() as f32;
    let noisy: Vec<f32> = clean
        .iter()
        .zip(&noise)
        .map(|(s, n)| s + n * gain)
        .collect();
    write_wav(&out.join("clean.wav"), &clean);
    write_wav(&out.join("noisy.wav"), &noisy);

    println!(
        "{:.1} s at {snr} dB SNR; speech kept and noise left in dB (0 is all of it), onset and tail: \
         share of the first 50 ms and last 150 ms of each phrase that came through",
        clean.len() as f32 / RATE as f32
    );
    println!(
        "{:<28} {:>11} {:>11} {:>8} {:>8} {:>9}",
        "configuration", "speech dB", "noise dB", "onset", "tail", "SI-SDR dB"
    );
    let configurations = [
        ("rnnoise", true, false, MicrophoneDynamics::default(), false),
        ("gate", false, true, MicrophoneDynamics::default(), false),
        (
            "rnnoise+gate",
            true,
            true,
            MicrophoneDynamics::default(),
            false,
        ),
        (
            "isolation",
            true,
            false,
            MicrophoneDynamics::default(),
            true,
        ),
        (
            "isolation+gate",
            true,
            true,
            MicrophoneDynamics::default(),
            true,
        ),
        (
            "rnnoise+gate+dynamics",
            true,
            true,
            MicrophoneDynamics {
                compressor: true,
                expander: true,
            },
            false,
        ),
    ];
    let mut outputs = vec![("noisy (unprocessed)".to_owned(), noisy.clone(), false)];
    let compare_vad = vad.is_some();
    if let Some(path) = vad {
        let scores: Vec<f32> = std::fs::read_to_string(path)
            .unwrap()
            .lines()
            .map(|line| line.parse().expect("expected one probability per line"))
            .collect();
        assert_eq!(
            scores.len(),
            noisy.len() / BLOCK,
            "score count differs from mix length"
        );
        let mut scores = scores.into_iter();
        let mut external = voice_engine::offline_capture_with_detector(
            MicrophoneDynamics::default(),
            true,
            true,
            true,
            move |_| scores.next(),
        );
        let mut processed = noisy.clone();
        for block in processed.as_chunks_mut::<BLOCK>().0 {
            external(block);
        }
        outputs.push(("isolation+external".to_owned(), processed, true));
        let mut baseline = voice_engine::offline_capture_with_detector(
            MicrophoneDynamics::default(),
            true,
            true,
            true,
            |_| None,
        );
        let mut processed = noisy.clone();
        for block in processed.as_chunks_mut::<BLOCK>().0 {
            baseline(block);
        }
        outputs.push(("isolation+rnnoise-gate".to_owned(), processed, true));
    }
    for (name, denoise, gate, dynamics, isolate) in configurations {
        if compare_vad && !(isolate && gate) {
            continue;
        }
        let processed = process(name, &noisy, dynamics, gate, denoise, isolate);
        outputs.push((name.to_owned(), processed, true));
    }
    // other processors' output for the same noisy.wav, e.g. tools/deepfilter-trial
    for (name, mut processed) in scored {
        processed.resize(noisy.len(), 0.0);
        outputs.push((name, processed, false));
    }
    for (name, mut processed, write) in outputs {
        // processing is a block or more late (RNNoise, the gate's lookahead, other
        // models): align the output with the clean speech
        let delay = (0..12 * BLOCK)
            .step_by(BLOCK)
            .max_by(|&a, &b| {
                let correlation = |d: usize| -> f64 {
                    clean
                        .iter()
                        .zip(&processed[d..])
                        .map(|(&c, &p)| f64::from(c * p))
                        .sum()
                };
                correlation(a).total_cmp(&correlation(b))
            })
            .unwrap();
        processed.drain(..delay);
        processed.extend(std::iter::repeat_n(0.0, delay));
        if write {
            write_wav(&out.join(format!("{name}.wav")), &processed);
        }

        let (mut speech_in, mut speech_out, mut noise_in, mut noise_out) = (0.0, 0.0, 0.0, 0.0);
        for (i, active) in active.iter().enumerate() {
            let range = i * BLOCK..(i + 1) * BLOCK;
            if *active {
                speech_in += energy(&clean[range.clone()]);
                speech_out += energy(&processed[range]);
            } else {
                noise_in += energy(&noisy[range.clone()]);
                noise_out += energy(&processed[range]);
            }
        }
        // phrases: runs of active blocks after at least 250 ms of inactivity
        let (mut onset, mut tail) = ((0.0, 0.0), (0.0, 0.0));
        let mut i = 0;
        while i < active.len() {
            if active[i] && (i < 25 || active[i - 25..i].iter().all(|a| !a)) {
                let end = (i..active.len())
                    .find(|&j| active[j..(j + 25).min(active.len())].iter().all(|a| !a))
                    .unwrap_or(active.len());
                let (head, last) = (
                    i * BLOCK..(i + 5) * BLOCK,
                    (end.saturating_sub(15)).max(i) * BLOCK..end * BLOCK,
                );
                let ratio = |range: std::ops::Range<usize>| {
                    (
                        energy(&clean[range.clone()]),
                        energy(&processed[range.clone()]).min(energy(&noisy[range])),
                    )
                };
                let (a, b) = ratio(head);
                onset = (onset.0 + a, onset.1 + b);
                let (a, b) = ratio(last);
                tail = (tail.0 + a, tail.1 + b);
                i = end;
            }
            i += 1;
        }
        // scale-invariant signal-to-distortion ratio over the whole clip: residual
        // noise and speech distortion together, higher is better
        let dot: f64 = clean
            .iter()
            .zip(&processed)
            .map(|(&c, &p)| f64::from(c) * f64::from(p))
            .sum();
        let scale = dot / energy(&clean);
        let error: f64 = clean
            .iter()
            .zip(&processed)
            .map(|(&c, &p)| (scale * f64::from(c) - f64::from(p)).powi(2))
            .sum();
        println!(
            "{name:<28} {:>11.1} {:>11.1} {:>7.0}% {:>7.0}% {:>9.1}",
            db(speech_out / speech_in),
            db(noise_out / noise_in),
            onset.1 / onset.0 * 100.0,
            tail.1 / tail.0 * 100.0,
            db(scale * scale * energy(&clean) / error),
        );
    }
    println!("wrote {}", out.display());
}
