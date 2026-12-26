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
use tokio::io::AsyncReadExt;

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
const PROBE_TIMEOUT: Duration = Duration::from_secs(2);
const MAX_LIST_BYTES: u64 = 4 * 1024 * 1024;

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

// Drain while the child runs. A full pipe must not block the child before
// wait(), and an inherited pipe must not keep the probe alive after exit.
async fn probe(command: Command, name: &str) -> Result<Vec<u8>, String> {
    let mut child = tokio::process::Command::from(command)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .kill_on_drop(true)
        .spawn()
        .map_err(|error| format!("{name} (from PulseAudio's tools) is needed: {error}"))?;
    read_probe(&mut child, PROBE_TIMEOUT)
        .await
        .map_err(|error| format!("{name} {error}. Check your PulseAudio tools."))
}

async fn read_probe(child: &mut tokio::process::Child, limit: Duration) -> Result<Vec<u8>, String> {
    let mut stdout = child.stdout.take().unwrap().take(MAX_LIST_BYTES + 1);
    let mut bytes = Vec::new();
    let result = tokio::time::timeout(limit, async {
        stdout.read_to_end(&mut bytes).await?;
        if bytes.len() as u64 > MAX_LIST_BYTES {
            return Err(std::io::Error::other("too much output"));
        }
        child.wait().await
    })
    .await;
    let error = match result {
        Ok(Ok(status)) if status.success() => return Ok(bytes),
        Ok(Ok(status)) => return Err(format!("failed ({status})")),
        Ok(Err(error)) => format!("failed: {error}"),
        Err(_) => "timed out".into(),
    };
    // Reap even if the child exited between the deadline and the kill.
    // kill_on_drop also covers cancellation of an in-progress scan.
    let _ = child.start_kill();
    let _ = child.wait().await;
    Err(error)
}

async fn playing() -> Result<HashSet<u64>, String> {
    let mut command = Command::new("pactl");
    command
        .env("LC_ALL", "C")
        .args(["--format=json", "list", "sink-inputs"]);
    let output = probe(command, "pactl").await?;
    let list = serde_json::from_slice(&output).map_err(|error| error.to_string())?;

    Ok(others(&list, std::process::id()))
}

async fn check_recorder(mut recorder: Command) -> Result<(), String> {
    recorder.arg("--version");
    probe(recorder, "parec --version").await.map(drop)
}

/// whether sound can be captured here
pub(crate) async fn check() -> Result<(), String> {
    check_recorder(Command::new("parec")).await?;
    playing().await.map(drop)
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
    // Dropping the set on exit also cancels the one outstanding scan.
    let mut scans = tokio::task::JoinSet::new();
    let mut scanned: Option<Instant> = None;
    let mut next = Instant::now();

    while !stop.load(Ordering::Relaxed) {
        if live.load(Ordering::Relaxed) {
            if scanned.is_none_or(|at| at.elapsed() >= RESCAN) && scans.is_empty() {
                scanned = Some(Instant::now());
                scans.spawn_on(playing(), runtime);
            }

            if let Some(result) = scans.try_join_next() {
                let streams = result
                    .unwrap_or_else(|error| Err(error.to_string()))
                    .unwrap_or_else(|error| {
                        tracing::warn!(%error, "could not list what is playing");
                        HashSet::new()
                    });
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
            scans.abort_all();
            while scans.try_join_next().is_some() {}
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

    #[tokio::test]
    async fn stalled_recorder_probe_times_out() {
        let mut recorder = Command::new("/bin/sh");
        recorder.args(["-c", "exec sleep 3", "parec"]);
        let error = check_recorder(recorder).await.unwrap_err();
        assert!(error.contains("timed out"), "{error}");
    }

    #[tokio::test]
    async fn list_probe_drains_the_pipe_and_reaps_stalled_or_oversized_helpers() {
        let child = |script: &str| {
            tokio::process::Command::new("/bin/sh")
                .args(["-c", script])
                .stdout(Stdio::piped())
                .kill_on_drop(true)
                .spawn()
                .unwrap()
        };
        let mut large = child("exec head -c 262144 /dev/zero");
        assert_eq!(
            read_probe(&mut large, PROBE_TIMEOUT).await.unwrap().len(),
            262144
        );
        for (script, limit, message) in [
            ("exec sleep 30", Duration::from_millis(100), "timed out"),
            (
                "exec head -c 4194305 /dev/zero",
                PROBE_TIMEOUT,
                "too much output",
            ),
        ] {
            let mut process = child(script);
            let pid = process.id().unwrap();
            let error = read_probe(&mut process, limit).await.unwrap_err();
            assert!(error.contains(message), "{error}");
            assert!(process.id().is_none());
            assert!(!std::path::Path::new(&format!("/proc/{pid}")).exists());
        }
    }

    #[tokio::test]
    async fn recorder_probe_requires_a_successful_exit() {
        let probe = |script: &str| {
            let mut cmd = Command::new("/bin/sh");
            cmd.args(["-c", script, "parec"]);
            check_recorder(cmd)
        };
        probe(r#"test "$1" = "--version""#).await.unwrap();
        assert!(
            probe("exit 1")
                .await
                .unwrap_err()
                .contains("parec --version failed")
        );
        assert!(
            check_recorder(Command::new("/dev/null/parec"))
                .await
                .is_err()
        );
    }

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
