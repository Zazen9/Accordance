//! Memory across repeated screen-share starts and stops in the Blitz renderer, with no
//! WebRTC: the app's window-wide `blitz_screen::VideoSource` is fed synthetic 1920x1080
//! I420 frames at 60 fps (a new packed frame each time, as the native receiver makes
//! them), the canvas is unmounted between shares as the call stage does, and resident
//! memory is printed for each share (peak) and each gap (idle).
//!
//! `cargo run --release -p blitz-video --example cycle_memory -- [--cycles 5]
//!     [--share-seconds 10] [--gap-seconds 4]`
//!
//! Run with `WGPU_BACKEND=vulkan`, as the measured Blitz runs were. The window stays
//! 1280x800 so the canvas size does not change between cycles.

use blitz_screen::VideoSource;
use dioxus::prelude::*;
use std::{
    cell::RefCell,
    rc::Rc,
    sync::Arc,
    time::{Duration, Instant},
};
use voice_engine::VideoFrame;

const WIDTH: u32 = 1920;
const HEIGHT: u32 = 1080;
const FRAME_PERIOD: Duration = Duration::from_micros(16_667);

fn argument(name: &str, default: u64) -> u64 {
    let args: Vec<String> = std::env::args().collect();

    args.iter()
        .position(|arg| arg == name)
        .and_then(|index| args.get(index + 1))
        .and_then(|value| value.parse().ok())
        .unwrap_or(default)
}

/// this process's resident memory, in MiB
fn rss_mib() -> f64 {
    std::fs::read_to_string("/proc/self/status")
        .ok()
        .and_then(|status| {
            status
                .lines()
                .find(|line| line.starts_with("VmRSS:"))
                .and_then(|line| line.split_whitespace().nth(1))
                .and_then(|kib| kib.parse::<f64>().ok())
        })
        .map_or(0.0, |kib| kib / 1024.0)
}

/// a moving test frame: horizontal luma bands that shift every frame, neutral chroma
fn frame(sequence: u64) -> VideoFrame {
    let luma = (WIDTH * HEIGHT) as usize;
    let chroma = (WIDTH.div_ceil(2) * HEIGHT.div_ceil(2)) as usize;
    let mut data = vec![128u8; luma + chroma * 2];
    let shift = (sequence * 8) as usize;

    for (row, line) in data[..luma].chunks_mut(WIDTH as usize).enumerate() {
        line.fill(if ((row + shift) / 60).is_multiple_of(2) {
            40
        } else {
            200
        });
    }

    VideoFrame {
        width: WIDTH,
        height: HEIGHT,
        sequence,
        received_at: Instant::now(),
        data,
    }
}

fn main() {
    use dioxus_native::{Config, LogicalSize, WindowAttributes};

    let window = WindowAttributes::default()
        .with_title("Blitz screen cycle memory")
        .with_inner_size(LogicalSize::new(1280.0, 800.0))
        .with_resizable(false);

    dioxus_native::launch_cfg(
        App,
        Vec::new(),
        vec![Box::new(Config::new().with_window_attributes(window))],
    );
}

#[component]
fn App() -> Element {
    let slot = use_hook(|| Rc::new(RefCell::new(None::<Arc<VideoFrame>>)));
    let latest = Rc::downgrade(&slot);
    let source = dioxus_native::use_wgpu(|| {
        VideoSource::new(
            move || latest.upgrade().and_then(|slot| slot.borrow().clone()),
            Default::default(),
            false,
        )
    });
    let mut sharing = use_signal(|| false);
    let mut redraw = use_signal(|| 0u64);

    use_future(move || {
        let slot = slot.clone();

        async move {
            let cycles = argument("--cycles", 5);
            let share = Duration::from_secs(argument("--share-seconds", 10));
            let gap = Duration::from_secs(argument("--gap-seconds", 4));
            let mut sequence = 0u64;

            // let the window and renderer settle before the baseline
            tokio::time::sleep(Duration::from_secs(2)).await;
            println!("baseline: {:.1} MiB", rss_mib());

            for cycle in 1..=cycles {
                sharing.set(true);

                let until = Instant::now() + share;
                let mut peak = 0.0f64;
                let mut shown = 0u64;
                let mut next = Instant::now();

                while Instant::now() < until {
                    sequence += 1;
                    shown += 1;
                    *slot.borrow_mut() = Some(Arc::new(frame(sequence)));
                    redraw += 1;

                    if shown.is_multiple_of(30) {
                        peak = peak.max(rss_mib());
                    }

                    next += FRAME_PERIOD;
                    tokio::time::sleep(next.saturating_duration_since(Instant::now())).await;
                }

                sharing.set(false);
                *slot.borrow_mut() = None;
                tokio::time::sleep(gap).await;

                println!(
                    "cycle {cycle}: {shown} frames, peak {peak:.1} MiB while sharing, idle {:.1} MiB after",
                    rss_mib()
                );
            }

            std::process::exit(0);
        }
    });

    rsx! {
        div { style: "position: fixed; inset: 0; background: #000",
            if sharing() {
                canvas {
                    "src": "{source}",
                    "data-frame": "{redraw}",
                    style: "display: block; width: 100%; height: 100%",
                }
            }
        }
    }
}
