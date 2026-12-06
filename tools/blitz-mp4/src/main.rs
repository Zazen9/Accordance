//! Spike for the GIF picker (plan item 9): can the Blitz desktop app play GIPHY's MP4s?
//! Plays one MP4 several times at once, each decoded by FFmpeg on its own thread and
//! drawn through `blitz-screen`'s GPU I420 path, the one screen shares use. Prints
//! frames per second, decode time and the process's CPU use once a second.
//!
//! ```text
//! cargo run --release -p blitz-mp4 --features spike -- CLIP.mp4 [--count 4]
//! cargo run --release -p blitz-mp4 --features spike -- CLIP.mp4 --headless 10 [--unpaced]
//! ```
//!
//! `--headless SECONDS` decodes without a window (decoding cost alone); `--unpaced`
//! decodes as fast as possible (decoding capacity). Linux only, for now.

#[cfg(target_os = "linux")]
mod clip;

#[cfg(not(target_os = "linux"))]
fn main() {
    eprintln!("blitz-mp4 runs on Linux only");
}

#[cfg(target_os = "linux")]
fn main() {
    linux::main();
}

#[cfg(target_os = "linux")]
mod linux {
    use crate::clip::Clip;
    use blitz_screen::VideoSource;
    use dioxus::prelude::*;
    use dioxus_native::use_wgpu;
    use std::{
        path::PathBuf,
        sync::{OnceLock, atomic::Ordering},
        time::{Duration, Instant},
    };

    static CLIPS: OnceLock<Vec<Clip>> = OnceLock::new();

    fn argument(name: &str) -> Option<String> {
        let args: Vec<String> = std::env::args().collect();
        args.iter()
            .position(|arg| arg == name)
            .and_then(|index| args.get(index + 1).cloned())
    }

    /// user plus system CPU time of this process, from `/proc` (in USER_HZ, always 100)
    fn cpu_time() -> Duration {
        let stat = std::fs::read_to_string("/proc/self/stat").unwrap_or_default();
        // fields after the command name, which is in parentheses and may hold spaces
        let fields: Vec<&str> = stat
            .rsplit_once(')')
            .map(|(_, rest)| rest.split_whitespace().collect())
            .unwrap_or_default();
        let ticks = |index: usize| {
            fields
                .get(index)
                .and_then(|value| value.parse::<u64>().ok())
                .unwrap_or(0)
        };
        // utime and stime are fields 14 and 15; `fields` starts at field 3
        Duration::from_millis((ticks(11) + ticks(12)) * 10)
    }

    /// once a second: frames shown, decode cost and CPU use
    struct Meter {
        at: Instant,
        cpu: Duration,
        frames: Vec<u64>,
        busy: Vec<u64>,
    }

    impl Meter {
        fn new() -> Self {
            Self {
                at: Instant::now(),
                cpu: cpu_time(),
                frames: vec![0; clips().len()],
                busy: vec![0; clips().len()],
            }
        }

        fn report(&mut self) -> String {
            let (now, cpu) = (Instant::now(), cpu_time());
            let wall = now.duration_since(self.at).as_secs_f64();
            let used = cpu.saturating_sub(self.cpu).as_secs_f64();
            let mut parts = Vec::new();
            for (index, clip) in clips().iter().enumerate() {
                if let Some(error) = clip.stats.error.lock().unwrap().as_ref() {
                    parts.push(format!("#{index} failed: {error}"));
                    continue;
                }
                let frames = clip.stats.frames.load(Ordering::Relaxed);
                let busy = clip.stats.busy_ns.load(Ordering::Relaxed);
                let shown = frames - self.frames[index];
                let decode_ms = if shown == 0 {
                    0.0
                } else {
                    (busy - self.busy[index]) as f64 / shown as f64 / 1e6
                };
                parts.push(format!(
                    "#{index} {:.0} fps {decode_ms:.2} ms/frame",
                    shown as f64 / wall
                ));
                self.frames[index] = frames;
                self.busy[index] = busy;
            }
            self.at = now;
            self.cpu = cpu;
            format!(
                "CPU {:.0}% of one core | {}",
                used / wall * 100.0,
                parts.join(" | ")
            )
        }
    }

    fn clips() -> &'static [Clip] {
        CLIPS.get().map(Vec::as_slice).unwrap_or_default()
    }

    pub fn main() {
        let Some(path) = std::env::args().nth(1).filter(|arg| !arg.starts_with("--")) else {
            eprintln!("usage: blitz-mp4 CLIP.mp4 [--count N] [--headless SECONDS] [--unpaced]");
            std::process::exit(2);
        };
        let count: usize = argument("--count")
            .and_then(|value| value.parse().ok())
            .unwrap_or(4);
        let paced = !std::env::args().any(|arg| arg == "--unpaced");
        let _ = CLIPS.set(
            (0..count)
                .map(|_| Clip::play(PathBuf::from(&path), paced))
                .collect(),
        );

        if let Some(seconds) = argument("--headless").and_then(|value| value.parse::<u64>().ok())
        {
            let mut meter = Meter::new();
            for _ in 0..seconds {
                std::thread::sleep(Duration::from_secs(1));
                println!("{}", meter.report());
            }
            let loops: u64 = clips()
                .iter()
                .map(|clip| clip.stats.loops.load(Ordering::Relaxed))
                .sum();
            println!("loops completed: {loops}");
            return;
        }

        dioxus_native::launch(App);
    }

    /// one clip on a canvas, painted from its newest frame
    #[component]
    fn Tile(index: usize, sequence: ReadSignal<u64>) -> Element {
        let source = use_wgpu(move || {
            VideoSource::new(
                move || clips().get(index).and_then(Clip::latest),
                Default::default(),
                false,
            )
        });
        rsx! {
            canvas {
                "src": "{source}",
                "data-frame": "{sequence}",
                style: "width: 480px; height: 270px; display: block; margin: 4px;",
            }
        }
    }

    #[component]
    fn App() -> Element {
        let mut status = use_signal(|| "starting…".to_owned());
        // the sum of the clips' frame counters: changes when any clip has a new frame,
        // so Blitz paints again
        let mut sequence = use_signal(|| 0u64);

        use_future(move || async move {
            let mut meter = Meter::new();
            let mut last_report = Instant::now();
            loop {
                tokio::time::sleep(Duration::from_millis(4)).await;
                let total = clips()
                    .iter()
                    .filter_map(Clip::latest)
                    .map(|frame| frame.sequence)
                    .sum();
                if total != *sequence.peek() {
                    sequence.set(total);
                }
                if last_report.elapsed() >= Duration::from_secs(1) {
                    last_report = Instant::now();
                    let line = meter.report();
                    println!("{line}");
                    status.set(line);
                }
            }
        });

        rsx! {
            div { style: "background: #111; color: #ddd; font-family: sans-serif; padding: 8px;",
                p { "{status}" }
                div { style: "display: flex; flex-wrap: wrap;",
                    for index in 0..clips().len() {
                        Tile { key: "{index}", index, sequence }
                    }
                }
            }
        }
    }
}
