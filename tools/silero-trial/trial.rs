//! Compare the shipping detector's 16 kHz inference with the ONNX reference.
#[path = "../../crates/speech-gate/src/model.rs"]
mod model;
use model::Vad;

#[cfg(not(target_arch = "wasm32"))]
fn main() {
    let pcm = std::fs::read(std::env::args().nth(1).unwrap()).unwrap();
    assert!(
        pcm.len() >= 1024 && pcm.len() % 320 == 0,
        "expected whole 10 ms PCM16 blocks and at least one 32 ms window"
    );
    let mut v = Vad::new().unwrap();
    let mut scores = Vec::with_capacity(pcm.len() / 320);
    let mut offset = 0;
    let mut p = -1.;
    let mut times = Vec::with_capacity(pcm.len() / 1024);
    let start = std::time::Instant::now();
    for end in (320..=pcm.len()).step_by(320) {
        if offset + 1024 <= end {
            let now = std::time::Instant::now();
            for i in 0..512 {
                v.input()[i] = i16::from_le_bytes([pcm[offset], pcm[offset + 1]]) as f32 / 32768.;
                offset += 2;
            }
            p = v.process();
            times.push(now.elapsed().as_micros());
        }
        scores.push(p);
    }
    let elapsed = start.elapsed();
    times.sort_unstable();
    eprintln!("{elapsed:?} p99 {} us", times[times.len() * 99 / 100]);
    for p in scores {
        println!("{p}")
    }
}
#[cfg(target_arch = "wasm32")]
mod web {
    use super::*;
    thread_local! {
        static V: std::cell::RefCell<Vad> = std::cell::RefCell::new(Vad::new().unwrap());
    }
    #[unsafe(no_mangle)]
    pub extern "C" fn input() -> *mut f32 {
        V.with(|v| v.borrow_mut().input().as_mut_ptr())
    }
    #[unsafe(no_mangle)]
    pub extern "C" fn process() -> f32 {
        V.with(|v| v.borrow_mut().process())
    }
}
