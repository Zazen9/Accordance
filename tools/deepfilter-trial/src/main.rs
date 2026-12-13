//! Runs DeepFilterNet3 models frame by frame, as the desktop capture thread would,
//! on a noisy WAV from `voice-engine`'s `mic_chain` example. Prints the time each
//! 10 ms frame took and the model's delay, and writes the enhanced audio, alone and
//! with the speech-aware gate (RNNoise's speech probability on the raw input).
//! Score the WAVs with `mic_chain --score <name>=<wav>`.
//!
//! `cargo run --release -- --noisy <noisy.wav> --out <dir> [--atten <dB>]
//! <name>=<model.tar.gz>...`
//!
//! Models are the ONNX archives in the DeepFilterNet repository's `models/`.

use df::tract::{DfParams, DfTract, RuntimeParams};
use ndarray::Array2;
use nnnoiseless::DenoiseState;
use std::path::{Path, PathBuf};
use std::time::Instant;

const RATE: usize = 48_000;
const FRAME: usize = 480;

// the speech-aware gate's settings (crates/rnnoise-worklet/src/speech_gate.rs)
const SPEECH_START: f32 = 0.60;
const SPEECH_CONTINUE: f32 = 0.30;
const HOLD_FRAMES: u32 = 20;
const OPEN_STEP: f32 = 1.0 / 96.0;
const CLOSE_STEP: f32 = 1.0 / 3840.0;

fn read_wav(path: &Path) -> Vec<f32> {
    let bytes = std::fs::read(path).unwrap_or_else(|e| panic!("{}: {e}", path.display()));
    assert!(
        &bytes[0..4] == b"RIFF" && &bytes[8..12] == b"WAVE",
        "not a WAV file"
    );
    let mut at = 12;
    while at + 8 <= bytes.len() {
        let size = u32::from_le_bytes(bytes[at + 4..at + 8].try_into().unwrap()) as usize;
        if &bytes[at..at + 4] == b"data" {
            return bytes[at + 8..at + 8 + size]
                .chunks_exact(2)
                .map(|p| f32::from(i16::from_le_bytes([p[0], p[1]])))
                .collect();
        }
        at += 8 + size + (size & 1);
    }
    panic!("no data chunk");
}

fn write_wav(path: &Path, samples: &[f32]) {
    let data = (samples.len() * 2) as u32;
    let mut bytes = Vec::with_capacity(44 + samples.len() * 2);
    for part in [
        &b"RIFF"[..],
        &(36 + data).to_le_bytes(),
        b"WAVEfmt ",
        &16u32.to_le_bytes(),
        &1u16.to_le_bytes(),
        &1u16.to_le_bytes(),
        &(RATE as u32).to_le_bytes(),
        &(RATE as u32 * 2).to_le_bytes(),
        &2u16.to_le_bytes(),
        &16u16.to_le_bytes(),
        b"data",
        &data.to_le_bytes(),
    ] {
        bytes.extend_from_slice(part);
    }
    for s in samples {
        bytes.extend_from_slice(&(s.round().clamp(-32768.0, 32767.0) as i16).to_le_bytes());
    }
    std::fs::write(path, bytes).unwrap();
}

/// the speech-aware gate's gain for each input sample, from RNNoise's speech
/// probability for each frame, looking two frames ahead as the desktop gate does
fn gate_gains(noisy: &[f32]) -> Vec<f32> {
    let mut state = DenoiseState::new();
    let mut scratch = [0.0f32; FRAME];
    let probability: Vec<f32> = noisy
        .chunks_exact(FRAME)
        .map(|frame| state.process_frame(&mut scratch, frame))
        .collect();
    let (mut hold, mut gain) = (0u32, 0.0f32);
    let mut gains = Vec::with_capacity(noisy.len());
    for i in 0..probability.len() {
        let p = probability[(i + 2).min(probability.len() - 1)];
        if p >= SPEECH_START || (hold > 0 && p >= SPEECH_CONTINUE) {
            hold = HOLD_FRAMES;
        }
        let open = hold > 0;
        hold = hold.saturating_sub(1);
        for _ in 0..FRAME {
            gain = if open {
                (gain + OPEN_STEP).min(1.0)
            } else {
                (gain - CLOSE_STEP).max(0.0)
            };
            gains.push(gain);
        }
    }
    gains
}

fn percentile(sorted: &[f64], p: f64) -> f64 {
    sorted[((sorted.len() - 1) as f64 * p).round() as usize]
}

fn main() {
    let (mut noisy, mut out, mut atten) = (None, None, None);
    let mut models = Vec::new();
    let mut args = std::env::args().skip(1);
    while let Some(arg) = args.next() {
        match arg.as_str() {
            "--noisy" => noisy = args.next().map(PathBuf::from),
            "--out" => out = args.next().map(PathBuf::from),
            "--atten" => atten = args.next().and_then(|v| v.parse::<f32>().ok()),
            _ => {
                let (name, path) = arg.split_once('=').expect("<name>=<model.tar.gz>");
                models.push((name.to_owned(), PathBuf::from(path)));
            }
        }
    }
    let noisy = read_wav(&noisy.expect("--noisy <wav>"));
    let out = out.expect("--out <dir>");
    std::fs::create_dir_all(&out).unwrap();
    let noisy = &noisy[..noisy.len() / FRAME * FRAME];
    let gains = gate_gains(noisy);

    println!(
        "{:<16} {:>8} {:>8} {:>8} {:>8} {:>9} {:>8}",
        "model", "init ms", "p50 ms", "p99 ms", "max ms", "realtime", "delay ms"
    );
    for (name, path) in models {
        let started = Instant::now();
        let mut params = RuntimeParams::default_with_ch(1);
        if let Some(db) = atten {
            params = params.with_atten_lim(db);
        }
        let mut model = DfTract::new(DfParams::new(path).unwrap(), &params).unwrap();
        let init = started.elapsed().as_secs_f64() * 1e3;
        assert_eq!(
            model.hop_size, FRAME,
            "{name}: expects 10 ms hops at 48 kHz"
        );

        let mut enhanced = Vec::with_capacity(noisy.len());
        let mut times = Vec::new();
        let mut input = Array2::<f32>::zeros((1, FRAME));
        let mut output = Array2::<f32>::zeros((1, FRAME));
        for frame in noisy.chunks_exact(FRAME) {
            for (to, from) in input.iter_mut().zip(frame) {
                *to = from / 32768.0;
            }
            let started = Instant::now();
            model.process(input.view(), output.view_mut()).unwrap();
            times.push(started.elapsed().as_secs_f64() * 1e3);
            enhanced.extend(output.iter().map(|s| s * 32768.0));
        }
        let total: f64 = times.iter().sum();
        times.sort_by(f64::total_cmp);

        // the model's delay: the shift that best lines its output up with the input
        let delay = (0..=10 * FRAME)
            .step_by(FRAME / 4)
            .max_by(|&a, &b| {
                let c = |d: usize| -> f64 {
                    noisy
                        .iter()
                        .zip(&enhanced[d..])
                        .map(|(&x, &y)| f64::from(x * y))
                        .sum()
                };
                c(a).total_cmp(&c(b))
            })
            .unwrap();
        println!(
            "{name:<16} {init:>8.0} {:>8.2} {:>8.2} {:>8.2} {:>8.1}% {:>8.1}",
            percentile(&times, 0.5),
            percentile(&times, 0.99),
            times[times.len() - 1],
            total / (noisy.len() as f64 / RATE as f64 * 1e3) * 100.0,
            delay as f64 / RATE as f64 * 1e3,
        );
        write_wav(&out.join(format!("{name}.wav")), &enhanced);
        let gated: Vec<f32> = enhanced
            .iter()
            .enumerate()
            .map(|(n, s)| s * n.checked_sub(delay).map_or(0.0, |i| gains[i]))
            .collect();
        write_wav(&out.join(format!("{name}+gate.wav")), &gated);
    }
    println!("wrote {}", out.display());
}
