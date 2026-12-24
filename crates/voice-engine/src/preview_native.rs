use super::{Operation, Processing};
use libwebrtc::peer_connection_factory::private_audio;
use std::sync::{
    Arc,
    atomic::{AtomicBool, Ordering},
};

pub type Samples = Vec<f32>;
pub type Stop = Arc<AtomicBool>;
const FRAME: usize = 480;
const MAX: usize = 5 * 48_000;

pub fn stop(flag: &Stop) {
    flag.store(true, Ordering::Release);
}

pub(super) async fn record(job: Operation, input: Option<String>) -> Result<Samples, &'static str> {
    tokio::task::spawn_blocking(move || {
        let _busy = job._lease;
        let mut samples = vec![0.; MAX];
        let count = private_audio(input.unwrap_or_default(), &mut samples, false, job.stop);
        if count < FRAME {
            return Err("No audio captured. Check the selected microphone and its permissions.");
        }
        samples.truncate(count);
        Ok(samples)
    })
    .await
    .map_err(|_| "Microphone test failed.")?
}

pub(super) async fn play(
    job: Operation,
    output: Option<String>,
    clip: &Samples,
    processing: Option<Processing>,
) -> Result<(), &'static str> {
    let mut samples = clip.clone();
    tokio::task::spawn_blocking(move || {
        let _busy = job._lease;
        if let Some(settings) = processing {
            // Drain the longest capture delay (30 ms for enhanced isolation).
            if settings.microphone.voice_isolation || settings.microphone.speech_gate {
                samples.resize(samples.len() + 3 * FRAME, 0.);
            }
            process(&mut samples, settings, &job.stop);
        }
        let count = private_audio(
            output.unwrap_or_default(),
            &mut samples,
            true,
            job.stop.clone(),
        );
        if count < samples.len() && !job.stop.load(Ordering::Acquire) {
            return Err("Playback failed. Check the selected speakers.");
        }
        Ok(())
    })
    .await
    .map_err(|_| "Microphone playback failed.")?
}

// Run the same capture processor on either side of the level gate, as in
// MicrophoneNoiseGate::Process. Device echo and gain require live capture.
fn process(samples: &mut [f32], settings: Processing, stop: &AtomicBool) {
    let mic = settings.microphone;
    let mut processor = crate::native::capture_processor(
        settings.dynamics,
        mic.speech_gate,
        Arc::new(AtomicBool::new(mic.enhanced_isolation)),
    );
    let threshold = mic.level_gate_power();
    let mut hold = 0;
    let mut gain: f32 = 0.;
    for block in samples.as_chunks_mut::<FRAME>().0 {
        if stop.load(Ordering::Acquire) {
            break;
        }
        processor(0, 48000, mic.voice_isolation, false, block);
        if threshold > 0. {
            let power = block.iter().map(|v| v * v).sum::<f32>() / (32768. * 32768. * FRAME as f32);
            if power >= threshold {
                hold = 7200;
            }
            for sample in block.iter_mut() {
                if hold > 0 {
                    hold -= 1;
                    gain = (gain + 1. / 240.).min(1.);
                } else {
                    gain = (gain - 1. / 1920.).max(0.);
                }
                *sample *= gain;
            }
        }
        processor(0, 48000, mic.voice_isolation, true, block);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reprocesses_the_same_raw_samples_with_current_gate_settings() {
        let raw = vec![100.; FRAME * 4];
        let mut config = Processing {
            microphone: crate::MicrophoneSettings {
                noise_gate: true,
                gate_threshold_dbfs: -20,
                speech_gate: false,
                voice_isolation: false,
                ..Default::default()
            },
            dynamics: Default::default(),
        };
        let mut processed = raw.clone();
        process(&mut processed, config, &AtomicBool::new(false));
        assert!(processed.iter().all(|v| *v == 0.));
        config.microphone.noise_gate = false;
        processed.clone_from(&raw);
        process(&mut processed, config, &AtomicBool::new(false));
        assert_eq!(processed, raw);
    }
}

#[cfg(test)]
#[tokio::test]
#[ignore = "needs isolated test devices with a synthetic microphone"]
async fn private_device_cycle() {
    let input = std::env::var("ACCORDANCE_PREVIEW_INPUT").unwrap();
    let output = std::env::var("ACCORDANCE_PREVIEW_OUTPUT").unwrap();
    let devices = crate::audio_devices().await.unwrap();
    assert!(
        devices.inputs.iter().any(|d| d.id == input),
        "test input missing"
    );
    assert!(
        devices.outputs.iter().any(|d| d.id == output),
        "test output missing"
    );
    assert!(
        Operation::begin(None)
            .unwrap()
            .record(Some("nonexistent-test-device".into()))
            .await
            .is_err()
    );
    let clip = Operation::begin(None)
        .unwrap()
        .record(Some(input.clone()))
        .await
        .unwrap();
    assert_eq!(clip.0.len(), MAX);
    assert!(clip.0.iter().any(|s| s.abs() > 100.));
    for processing in [
        None,
        Some(Processing {
            microphone: Default::default(),
            dynamics: Default::default(),
        }),
    ] {
        Operation::begin(None)
            .unwrap()
            .play(Some(output.clone()), &clip, processing)
            .await
            .unwrap();
    }
    let next = Operation::begin(None).unwrap();
    let stop = next.stopper();
    let (clip, _) = tokio::join!(next.record(Some(input)), async {
        tokio::time::sleep(std::time::Duration::from_millis(1200)).await;
        stop();
    });
    assert!((FRAME..MAX).contains(&clip.unwrap().0.len()));
}
