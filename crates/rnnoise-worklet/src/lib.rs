//! One RNNoise instance per AudioWorklet node. The contiguous frame buffers
//! are borrowed by JavaScript between calls into the module.
#![cfg(target_arch = "wasm32")]

use nnnoiseless::DenoiseState;
mod speech_gate;

const FRAME: usize = DenoiseState::FRAME_SIZE;

struct Processor {
    denoiser: Box<DenoiseState<'static>>,
    gate: speech_gate::SpeechGate,
    frame: [f32; FRAME * 2],
}

thread_local! {
    static PROCESSOR: std::cell::RefCell<Processor> = std::cell::RefCell::new(Processor {
        denoiser: DenoiseState::new(),
        gate: speech_gate::SpeechGate::default(),
        frame: [0.0; FRAME * 2],
    });
}

#[unsafe(no_mangle)]
pub extern "C" fn frame_buffer() -> *mut f32 {
    PROCESSOR.with(|processor| processor.borrow_mut().frame.as_mut_ptr())
}

#[unsafe(no_mangle)]
pub extern "C" fn denoise(suppress_noise: u32, speech_gate: u32) {
    PROCESSOR.with(|processor| {
        let mut processor = processor.borrow_mut();
        let Processor {
            denoiser,
            gate,
            frame,
        } = &mut *processor;
        let (input, output) = frame.split_at_mut(FRAME);
        let speech_probability = denoiser.process_frame(output, input);
        if speech_gate != 0 {
            gate.delay(input, output, suppress_noise != 0);
            gate.apply(output, speech_probability);
        }
    });
}
