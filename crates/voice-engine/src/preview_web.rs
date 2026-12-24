use super::{Operation, Processing};
use js_sys::{Float32Array, Object};
use wasm_bindgen::prelude::*;

pub type Samples = Float32Array;
pub type Stop = Object;

#[wasm_bindgen(module = "/src/noise_gate.js")]
extern "C" {
    #[wasm_bindgen(catch, js_name = recordPreview)]
    async fn record_preview(stop: &Object, device: Option<String>)
    -> Result<Float32Array, JsValue>;
    #[wasm_bindgen(catch, js_name = playPreview)]
    async fn play_preview(
        stop: &Object,
        device: Option<String>,
        samples: &Float32Array,
        threshold: f32,
        denoise: bool,
        speech: bool,
        compressor: bool,
        expander: bool,
        wasm: &[u8],
    ) -> Result<(), JsValue>;
    #[wasm_bindgen(js_name = stopPreview)]
    pub fn stop(stop: &Object);
}

pub(super) async fn record(job: Operation, input: Option<String>) -> Result<Samples, &'static str> {
    record_preview(&job.stop, input)
        .await
        .map_err(|_| "No audio captured. Check the microphone and browser permissions.")
}

pub(super) async fn play(
    job: Operation,
    output: Option<String>,
    clip: &Samples,
    processing: Option<Processing>,
) -> Result<(), &'static str> {
    let (threshold, denoise, speech, compressor, expander) =
        processing.map_or((0., false, false, false, false), |p| {
            (
                p.microphone.level_gate_power(),
                p.microphone.voice_isolation,
                p.microphone.speech_gate,
                p.dynamics.compressor,
                p.dynamics.expander,
            )
        });
    play_preview(
        &job.stop,
        output,
        clip,
        threshold,
        denoise,
        speech,
        compressor,
        expander,
        crate::web::WORKLET,
    )
    .await
    .map_err(|_| "Playback unavailable. Check the selected speakers and browser audio support.")
}
