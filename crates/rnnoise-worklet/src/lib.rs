//! One RNNoise instance per AudioWorklet node. The contiguous frame buffers
//! are borrowed by JavaScript between calls into the module.
#![cfg(target_arch = "wasm32")]

use nnnoiseless::DenoiseState;

const FRAME: usize = DenoiseState::FRAME_SIZE;

struct Processor {
    denoiser: Box<DenoiseState<'static>>,
    frame: [f32; FRAME * 2],
}

thread_local! {
    static PROCESSOR: std::cell::RefCell<Processor> = std::cell::RefCell::new(Processor {
        denoiser: DenoiseState::new(),
        frame: [0.0; FRAME * 2],
    });
}

#[unsafe(no_mangle)]
pub extern "C" fn frame_buffer() -> *mut f32 {
    PROCESSOR.with(|processor| processor.borrow_mut().frame.as_mut_ptr())
}

#[unsafe(no_mangle)]
pub extern "C" fn denoise() {
    PROCESSOR.with(|processor| {
        let mut processor = processor.borrow_mut();
        let Processor { denoiser, frame } = &mut *processor;
        let (input, output) = frame.split_at_mut(FRAME);
        denoiser.process_frame(output, input);
    });
}
