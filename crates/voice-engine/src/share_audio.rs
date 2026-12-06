//! The computer's sound for a screen share on Linux: every program's audio except this
//! app's own, so people in the call do not hear themselves come back.
//!
//! The sound server's own tools do the capturing (`pactl` lists what is playing, one
//! `parec` records each stream), through PulseAudio or PipeWire's stand-in for it. The
//! streams are mixed here and pushed to WebRTC in 10 ms stereo frames.

use libwebrtc::{audio_frame::AudioFrame, audio_source::native::NativeAudioSource};
use std::{
    collections::{HashMap, HashSet, VecDeque},
    io::Read,
    process::{Child, Command, Stdio},
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, Ordering},
    },
    time::{Duration, Instant},
};

pub(crate) const RATE: u32 = 48_000;
pub(crate) const CHANNELS: u32 = 2;
const FRAME: Duration = Duration::from_millis(10);
/// interleaved samples in one frame
const FRAME_SAMPLES: usize = (RATE / 100 * CHANNELS) as usize;
/// a stream starts playing once this much is waiting, and drops what is older than the
/// limit, so an uneven or slightly fast source neither crackles nor falls behind
const PREBUFFER: usize = FRAME_SAMPLES * 4;
const LIMIT: usize = FRAME_SAMPLES * 12;
const RESCAN: Duration = Duration::from_secs(1);

#[derive(Default)]
struct Queue {
    samples: VecDeque<i16>,
    playing: bool,
}

impl Queue {
    fn push(&mut self, samples: impl Iterator<Item = i16>) {
        self.samples.extend(samples);
        let excess = self.samples.len().saturating_sub(LIMIT);
        // whole left and right pairs
        self.samples.drain(..excess.next_multiple_of(2));
    }

    fn mix_into(&mut self, mix: &mut [i32]) {
        if !self.playing && self.samples.len() < PREBUFFER {
            return;
        }
        self.playing = true;
        for out in mix.iter_mut() {
            match self.samples.pop_front() {
                Some(sample) => *out += i32::from(sample),
                None => {
                    self.playing = false;
                    break;
                }
            }
        }
    }
}

/// one program's stream being recorded
struct Recording {
    child: Child,
    queue: Arc<Mutex<Queue>>,
}

impl Recording {
    fn start(index: u64) -> std::io::Result<Self> {
        let mut child = Command::new("parec")
            .arg(format!("--monitor-stream={index}"))
            .args(["--raw", "--format=s16le", "--latency-msec=20"])
            .arg(format!("--rate={RATE}"))
            .arg(format!("--channels={CHANNELS}"))
            .arg("--client-name=Accordance screen share")
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()?;
        let mut out = child.stdout.take().expect("piped above");
        let queue = Arc::new(Mutex::new(Queue::default()));
        let sink = Arc::clone(&queue);

        // ends when the recorder exits
        std::thread::spawn(move || {
            let mut buffer = [0u8; FRAME_SAMPLES * 2];
            while out.read_exact(&mut buffer).is_ok() {
                sink.lock().unwrap().push(
                    buffer
                        .as_chunks::<2>()
                        .0
                        .iter()
                        .map(|bytes| i16::from_le_bytes(*bytes)),
                );
            }
        });

        Ok(Self { child, queue })
    }
}

impl Drop for Recording {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

/// the streams in `pactl`'s list that are not process `own`'s
fn others(list: &serde_json::Value, own: u32) -> HashSet<u64> {
    list.as_array()
        .into_iter()
        .flatten()
        .filter(|stream| {
            let properties = &stream["properties"];
            let pid = &properties["application.process.id"];
            let pid = pid.as_u64().or_else(|| pid.as_str()?.parse().ok());
            pid.is_some_and(|pid| pid != 0 && pid != u64::from(own))
                && properties["application.id"].as_str() != Some(crate::LINUX_CALL_CUE_APP_ID)
                && properties["application.process.binary"].as_str() != Some("accordance")
                && properties["media.name"].as_str() != Some("Accordance call cue")
        })
        .filter_map(|stream| stream["index"].as_u64())
        .collect()
}

fn playing() -> Result<HashSet<u64>, String> {
    let output = Command::new("pactl")
        .env("LC_ALL", "C")
        .args(["--format=json", "list", "sink-inputs"])
        .stdin(Stdio::null())
        .output()
        .map_err(|error| format!("pactl (from PulseAudio's tools) is needed: {error}"))?;

    if !output.status.success() {
        return Err(String::from_utf8_lossy(&output.stderr).trim().to_owned());
    }
    let list = serde_json::from_slice(&output.stdout).map_err(|error| error.to_string())?;

    Ok(others(&list, std::process::id()))
}

/// whether sound can be captured here
pub(crate) fn check() -> Result<(), String> {
    Command::new("parec")
        .arg("--version")
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status()
        .map_err(|error| format!("parec (from PulseAudio's tools) is needed: {error}"))?;
    playing().map(|_| ())
}

/// captures until `stop`; only while `live`, so nothing is heard before a screen was
/// picked or after its share ended. Blocks, so it runs on its own thread
pub(crate) fn capture(
    source: NativeAudioSource,
    live: &AtomicBool,
    stop: &AtomicBool,
    runtime: &tokio::runtime::Handle,
) {
    let mut recordings: HashMap<u64, Recording> = HashMap::new();
    // listing takes a moment, so it must not hold up the frames
    let found = Arc::new(Mutex::new(None));
    let scanning = Arc::new(AtomicBool::new(false));
    let mut scanned: Option<Instant> = None;
    let mut next = Instant::now();

    while !stop.load(Ordering::Relaxed) {
        if live.load(Ordering::Relaxed) {
            if scanned.is_none_or(|at| at.elapsed() >= RESCAN)
                && !scanning.swap(true, Ordering::Relaxed)
            {
                scanned = Some(Instant::now());
                let (found, scanning) = (Arc::clone(&found), Arc::clone(&scanning));
                std::thread::spawn(move || {
                    match playing() {
                        Ok(streams) => *found.lock().unwrap() = Some(streams),
                        Err(error) => {
                            *found.lock().unwrap() = Some(HashSet::new());
                            tracing::warn!(%error, "could not list what is playing");
                        }
                    }
                    scanning.store(false, Ordering::Relaxed);
                });
            }

            let update = found.lock().unwrap().take();
            if let Some(streams) = update {
                recordings.retain(|index, recording| {
                    streams.contains(index) && matches!(recording.child.try_wait(), Ok(None))
                });
                for index in streams {
                    if let std::collections::hash_map::Entry::Vacant(slot) = recordings.entry(index)
                    {
                        match Recording::start(index) {
                            Ok(recording) => {
                                slot.insert(recording);
                            }
                            Err(error) => tracing::warn!(%error, "could not record a stream"),
                        }
                    }
                }
            }
        } else {
            recordings.clear();
            scanned = None;
        }

        let mut mix = [0i32; FRAME_SAMPLES];
        for recording in recordings.values() {
            recording.queue.lock().unwrap().mix_into(&mut mix);
        }
        let mut frame = AudioFrame::new(RATE, CHANNELS, RATE / 100);
        for (out, sample) in frame.data.to_mut().iter_mut().zip(mix) {
            *out = sample.clamp(i32::from(i16::MIN), i32::from(i16::MAX)) as i16;
        }
        if runtime.block_on(source.capture_frame(&frame)).is_err() {
            break;
        }

        next += FRAME;
        let now = Instant::now();
        if next + FRAME * 5 < now {
            next = now;
        }
        std::thread::sleep(next.saturating_duration_since(now));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn leaves_out_our_own_and_unknown_streams() {
        let list = serde_json::json!([
            {"index": 1, "properties": {"application.process.id": "100"}},
            {"index": 2, "properties": {"application.process.id": "200"}},
            {"index": 3, "properties": {}},
            {"index": 4, "properties": {"application.process.id": "201", "application.id": crate::LINUX_CALL_CUE_APP_ID}},
            {"index": 5, "properties": {"application.process.id": "202", "media.name": "Accordance call cue"}},
            {"index": 6, "properties": {"application.process.id": "203", "application.process.binary": "accordance"}},
            {"index": 7, "properties": {"application.process.id": "unknown"}},
        ]);
        assert_eq!(others(&list, 100), HashSet::from([2]));
    }

    #[test]
    fn a_queue_waits_then_plays_and_stays_short() {
        let mut queue = Queue::default();
        let mut mix = [0i32; FRAME_SAMPLES];
        queue.push(std::iter::repeat_n(5, PREBUFFER - 2));
        queue.mix_into(&mut mix);
        assert_eq!(mix[0], 0);
        queue.push(std::iter::repeat_n(5, LIMIT * 2));
        assert!(queue.samples.len() <= LIMIT);
        queue.mix_into(&mut mix);
        queue.mix_into(&mut mix);
        assert_eq!(mix[0], 10);
    }
}
