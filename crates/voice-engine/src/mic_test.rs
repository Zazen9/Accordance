//! A short-lived audio device module isolated from the call.
use crate::{MicrophoneDynamics, MicrophoneSettings, native::capture_processor};
use libwebrtc::peer_connection_factory::{PeerConnectionFactory, native::PeerConnectionFactoryExt};
use std::{
    sync::{
        Arc,
        atomic::{AtomicBool, AtomicI16, AtomicU32, Ordering},
    },
    time::{Duration, Instant},
};

const RATE: usize = 48000;
const LENGTH: usize = RATE * 5;
type Clip = Arc<[i16]>;
pub struct MicTest {
    raw: Clip,
    processed: Clip,
}

// Dropping the UI task also stops a running blocking worker.
struct Cancel(Arc<AtomicBool>);
impl Drop for Cancel {
    fn drop(&mut self) {
        self.0.store(true, Ordering::Release);
    }
}

async fn worker<T: Send + 'static>(
    run: impl FnOnce(&AtomicBool) -> Option<T> + Send + 'static,
) -> Option<T> {
    let cancel = Cancel(Arc::new(AtomicBool::new(false)));
    let flag = cancel.0.clone();
    tokio::task::spawn_blocking(move || run(&flag))
        .await
        .ok()
        .flatten()
}

fn run_device(
    factory: &PeerConnectionFactory,
    input: bool,
    device: Option<String>,
    done: &AtomicBool,
    cancel: &AtomicBool,
) -> bool {
    if cancel.load(Ordering::Acquire) || !factory.acquire_platform_adm() {
        return false;
    }
    factory.set_adm_recording_enabled(input);
    factory.set_adm_playout_enabled(!input);
    // WebRTC registers the ADM transport lazily. Keep this connection
    // unnegotiated, with no tracks, senders, signaling or ICE servers.
    let Ok(_local) = factory.create_peer_connection(Default::default()) else {
        factory.release_platform_adm();
        return false;
    };
    let started = if input {
        device.is_none_or(|id| factory.set_recording_device_by_guid(&id))
            && factory.init_recording()
            && factory.start_recording()
    } else {
        device.is_none_or(|id| factory.set_playout_device_by_guid(&id))
            && factory.init_playout()
            && factory.start_playout()
    };
    let start = Instant::now();
    while started
        && !cancel.load(Ordering::Acquire)
        && !done.load(Ordering::Acquire)
        && start.elapsed() < Duration::from_secs(7)
    {
        std::thread::sleep(Duration::from_millis(10));
    }
    if input {
        factory.stop_recording();
    } else {
        factory.stop_playout();
    }
    factory.release_platform_adm();
    started && done.load(Ordering::Acquire) && !cancel.load(Ordering::Acquire)
}

impl MicTest {
    pub async fn record(
        device: Option<String>,
        settings: MicrophoneSettings,
        dynamics: MicrophoneDynamics,
    ) -> Option<Self> {
        worker(move |cancel| {
            let factory = PeerConnectionFactory::default();
            let done = Arc::new(AtomicBool::new(false));
            let rate = Arc::new(AtomicU32::new(0));
            // Write once, read only after the final frame. No locks or allocation on capture.
            let pcm: Arc<[AtomicI16]> = (0..192000 * 5).map(|_| AtomicI16::new(0)).collect();
            let (buffer, finished, hz) = (pcm.clone(), done.clone(), rate.clone());
            let mut count = 0;
            if !factory.set_capture_observer(move |r, ch, data| {
                if finished.load(Ordering::Relaxed) {
                    return;
                }
                if count == 0 {
                    hz.store(r, Ordering::Relaxed);
                }
                if !(8000..=192000).contains(&r) || hz.load(Ordering::Relaxed) != r {
                    hz.store(0, Ordering::Relaxed);
                    finished.store(true, Ordering::Release);
                    return;
                }
                for frame in data.chunks_exact(ch) {
                    buffer[count].store(
                        (frame.iter().map(|&s| s as i32).sum::<i32>() / ch as i32) as i16,
                        Ordering::Relaxed,
                    );
                    count += 1;
                    if count == r as usize * 5 {
                        finished.store(true, Ordering::Release);
                        break;
                    }
                }
            }) || !run_device(&factory, true, device, &done, cancel)
            {
                return None;
            }
            let rate = rate.load(Ordering::Relaxed) as usize;
            if rate == 0 {
                return None;
            }
            let raw: Clip = (0..LENGTH)
                .map(|i| {
                    interpolate(i, rate, RATE, |index| {
                        pcm[index.min(rate * 5 - 1)].load(Ordering::Relaxed)
                    })
                })
                .collect();
            let processed = process(&raw, settings, dynamics, cancel)?;
            Some(Self { raw, processed })
        })
        .await
    }

    pub async fn play(&self, processed: bool, device: Option<String>) -> bool {
        let clip = if processed {
            self.processed.clone()
        } else {
            self.raw.clone()
        };
        worker(move |cancel| {
            let factory = PeerConnectionFactory::default();
            let done = Arc::new(AtomicBool::new(false));
            let finished = done.clone();
            let mut frame = 0usize;
            let installed = factory.set_playout_processor(move |rate, ch, data| {
                for out in data.chunks_exact_mut(ch) {
                    let sample = interpolate(frame, RATE, rate as usize, |i| {
                        clip.get(i).copied().unwrap_or_default()
                    });
                    out.fill(sample);
                    frame += 1;
                }
                if frame >= rate as usize * 5 {
                    finished.store(true, Ordering::Release);
                }
            });
            Some(installed && run_device(&factory, false, device, &done, cancel))
        })
        .await
        .unwrap_or(false)
    }
}

// Both versions share the same 48 kHz time base, including on 44.1 kHz devices.
fn interpolate(frame: usize, from: usize, to: usize, read: impl Fn(usize) -> i16) -> i16 {
    if from == to {
        return read(frame);
    }
    let position = frame as u64 * from as u64;
    let index = (position / to as u64) as usize;
    let fraction = (position % to as u64) as f32 / to as f32;
    let first = read(index) as f32;
    (first + (read(index + 1) as f32 - first) * fraction).round() as i16
}

fn process(
    raw: &[i16],
    settings: MicrophoneSettings,
    dynamics: MicrophoneDynamics,
    cancel: &AtomicBool,
) -> Option<Clip> {
    let mut chain = capture_processor(
        dynamics,
        settings.speech_gate,
        Arc::new(AtomicBool::new(settings.enhanced_isolation)),
    );
    let mut output = Vec::with_capacity(raw.len());
    let mut gain = 0f32;
    let mut hold = 0;
    let threshold = settings.level_gate_power();
    for block in raw.as_chunks::<480>().0 {
        if cancel.load(Ordering::Acquire) {
            return None;
        }
        let mut samples: [f32; 480] = std::array::from_fn(|i| block[i] as f32);
        chain(0, 48000, settings.voice_isolation, false, &mut samples);
        // Match MicrophoneNoiseGate's 150 ms hold, 5 ms attack and 40 ms release.
        if threshold > 0.0 {
            if samples.iter().map(|x| x * x).sum::<f32>() >= threshold * 32768.0 * 32768.0 * 480.0 {
                hold = 7200;
            }
            for sample in &mut samples {
                if hold > 0 {
                    hold -= 1;
                    gain = (gain + 1.0 / 240.0).min(1.0)
                } else {
                    gain = (gain - 1.0 / 1920.0).max(0.0)
                }
                *sample *= gain;
            }
        }
        chain(0, 48000, settings.voice_isolation, true, &mut samples);
        output.extend(samples.map(|s| s as i16));
    }
    Some(output.into())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn comparison_uses_same_pcm_and_respects_gates_and_cancel() {
        let raw = vec![20; LENGTH];
        let mut settings = MicrophoneSettings {
            speech_gate: false,
            voice_isolation: false,
            ..Default::default()
        };
        let cancel = AtomicBool::new(false);
        let preview = |settings| process(&raw, settings, Default::default(), &cancel);
        assert_eq!(&*preview(settings).unwrap(), raw.as_slice());
        settings.noise_gate = true;
        assert!(preview(settings).unwrap().iter().all(|&x| x == 0));
        assert!(raw.iter().all(|&x| x == 20));
        cancel.store(true, Ordering::Release);
        assert!(preview(settings).is_none());
    }
}
