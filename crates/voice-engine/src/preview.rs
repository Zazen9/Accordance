//! The test owns a capture or a player, never a call track. Only an in-memory
//! clip crosses between the two. No signaling or file I/O belongs here.
use crate::{MicrophoneDynamics, MicrophoneSettings};
use std::sync::atomic::{AtomicBool, Ordering};

#[cfg(not(target_arch = "wasm32"))]
#[path = "preview_native.rs"]
mod platform;
#[cfg(target_arch = "wasm32")]
#[path = "preview_web.rs"]
mod platform;

static ACTIVE: AtomicBool = AtomicBool::new(false);

/// Remains true through device shutdown, even if the UI task has been dropped.
pub fn active() -> bool {
    ACTIVE.load(Ordering::Acquire)
}

struct Lease;
impl Drop for Lease {
    fn drop(&mut self) {
        ACTIVE.store(false, Ordering::Release);
    }
}

struct CancelOnDrop(platform::Stop);

impl Drop for CancelOnDrop {
    fn drop(&mut self) {
        platform::stop(&self.0);
    }
}

pub struct Clip(platform::Samples);

#[derive(Clone, Copy)]
pub struct Processing {
    pub microphone: MicrophoneSettings,
    pub dynamics: MicrophoneDynamics,
}

/// Reserve before spawning. Dropping the operation stops the device even on
/// navigation. The native worker retains the lease until its callbacks end.
pub struct Operation {
    stop: platform::Stop,
    _lease: Lease,
}

impl Operation {
    pub fn begin(call: Option<&crate::Voice>) -> Option<Self> {
        if call.is_some_and(|voice| !voice.microphone_muted()) {
            return None;
        }
        ACTIVE
            .compare_exchange(false, true, Ordering::AcqRel, Ordering::Acquire)
            .ok()?;
        Some(Self {
            stop: platform::Stop::default(),
            _lease: Lease,
        })
    }

    pub fn stopper(&self) -> impl Fn() + 'static {
        let stop = self.stop.clone();
        move || platform::stop(&stop)
    }

    pub async fn record(self, input: Option<String>) -> Result<Clip, &'static str> {
        let _cancel = CancelOnDrop(self.stop.clone());
        platform::record(self, input).await.map(Clip)
    }

    pub async fn play(
        self,
        output: Option<String>,
        clip: &Clip,
        processing: Option<Processing>,
    ) -> Result<(), &'static str> {
        let _cancel = CancelOnDrop(self.stop.clone());
        platform::play(self, output, &clip.0, processing).await
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cannot_overlap_capture_and_playback() {
        let job = Operation::begin(None).unwrap();
        assert!(active());
        assert!(Operation::begin(None).is_none());
        drop(job);
        assert!(!active());
    }
}
