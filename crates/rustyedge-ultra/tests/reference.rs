//! Compares the engine with the original models run in ONNX Runtime
//! (`tools/reference.py`), and checks the framing.

use rustyedge_ultra::{Denoiser, HOP, Stream};
use std::alloc::{GlobalAlloc, Layout, System};
use std::cell::Cell;

const MODELS: [&str; 1] = ["quality48"];

/// Counts each thread's allocations.
struct Counting;

thread_local!(static ALLOCATIONS: Cell<usize> = const { Cell::new(0) });

// SAFETY: forwards to the system allocator.
unsafe impl GlobalAlloc for Counting {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        ALLOCATIONS.with(|n| n.set(n.get() + 1));
        // SAFETY: the caller upholds the contract of `alloc`.
        unsafe { System.alloc(layout) }
    }
    unsafe fn dealloc(&self, ptr: *mut u8, layout: Layout) {
        // SAFETY: `ptr` came from `System`.
        unsafe { System.dealloc(ptr, layout) }
    }
}

#[global_allocator]
static ALLOCATOR: Counting = Counting;

fn data(path: &str) -> Vec<u8> {
    std::fs::read(format!("{}/{path}", env!("CARGO_MANIFEST_DIR"))).unwrap()
}

fn noisy() -> Vec<f32> {
    // 16-bit mono after a plain 44-byte header
    let bytes = data("tests/data/noisy.wav");
    let samples = bytes[44..].as_chunks::<2>().0.iter();
    samples
        .map(|&s| f32::from(i16::from_le_bytes(s)) / 32768.0)
        .collect()
}

fn denoiser(model: &str) -> Denoiser {
    Denoiser::new(&data(&format!("weights/{model}.safetensors"))).unwrap()
}

#[test]
fn matches_the_original_models() {
    for model in MODELS {
        let reference = data(&format!("tests/data/{model}.f32"));
        let reference = reference.as_chunks::<4>().0.iter();
        let mut denoiser = denoiser(model);
        denoiser.set_rumble_cut(false);
        let mut output = Vec::new();
        for hop in noisy().as_chunks::<HOP>().0 {
            let mut out = [0.0; HOP];
            denoiser.process(hop, &mut out);
            output.extend(out);
        }
        let worst = output
            .iter()
            .zip(reference)
            .map(|(a, &b)| (a - f32::from_le_bytes(b)).abs())
            .fold(0.0, f32::max);
        assert!(output.iter().any(|v| v.abs() > 0.05), "{model} is silent");
        assert!(worst < 1e-5, "{model} differs by {worst}");
    }
}

#[test]
fn streaming_is_the_same_audio_later_for_any_block_size() {
    let input = noisy();
    let mut whole = Vec::new();
    let mut plain = denoiser("quality48");
    for hop in input.as_chunks::<HOP>().0 {
        let mut out = [0.0; HOP];
        plain.process(hop, &mut out);
        whole.extend(out);
    }
    for block in [1, 128, 441, 480, 768, 1000, 4096] {
        let mut stream = Stream::new(denoiser("quality48"), block);
        let extra = stream.latency() - HOP;
        let mut samples = input.clone();
        let before = ALLOCATIONS.with(Cell::get);
        for block in samples.chunks_exact_mut(block) {
            stream.process(block);
        }
        assert_eq!(ALLOCATIONS.with(Cell::get), before, "allocated at {block}");
        let length = samples.len() / block * block;
        assert!(samples[..extra].iter().all(|&v| v == 0.0));
        assert_eq!(samples[extra..length], whole[..length - extra], "{block}");
    }
}

#[test]
fn survives_silence_and_overload() {
    for model in MODELS {
        let mut denoiser = denoiser(model);
        let mut out = [0.0; HOP];
        for level in [0.0, 1e-20, 100.0, 0.0] {
            let hop = std::array::from_fn(|n| level * (n as f32 * 0.07).sin());
            for _ in 0..50 {
                denoiser.process(&hop, &mut out);
                assert!(out.iter().all(|v| v.is_finite()), "{model} at {level}");
            }
        }
        assert!(out.iter().all(|v| v.abs() < 1e-3), "{model} is not silent");
    }
}

#[test]
fn rejects_files_that_are_not_models() {
    assert!(Denoiser::new(b"not a model").is_err());
}
