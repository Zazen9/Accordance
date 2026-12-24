//! One RNNoise instance per AudioWorklet node. The contiguous frame buffers
//! are borrowed by JavaScript between calls into the module.
#![cfg(target_arch = "wasm32")]

use nnnoiseless::DenoiseState;

const FRAME: usize = DenoiseState::FRAME_SIZE;

struct Processor {
    denoiser: Box<DenoiseState<'static>>,
    gate: speech_gate::SpeechGate,
    frame: [f32; FRAME * 2],
}

thread_local! {
    static PROCESSOR: std::cell::RefCell<Processor> = std::cell::RefCell::new(Processor {
        denoiser: DenoiseState::new(),
        gate: speech_gate::SpeechGate::rnnoise(),
        frame: [0.0; FRAME * 2],
    });
}

#[unsafe(no_mangle)]
pub extern "C" fn frame_buffer(speech_gate: u32) -> *mut f32 {
    PROCESSOR.with(|processor| {
        let mut processor = processor.borrow_mut();
        // Initialize before JS borrows linear memory and before rendering starts.
        if speech_gate != 0 {
            processor.gate = speech_gate::SpeechGate::default();
        }
        processor.frame.as_mut_ptr()
    })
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
        let (input, output) = frame.split_first_chunk_mut::<FRAME>().unwrap();
        let speech_probability = denoiser.process_frame(output, input);
        if speech_gate != 0 {
            gate.prepare(input, output, suppress_noise != 0, speech_probability);
            gate.apply(output);
        }
    });
}
