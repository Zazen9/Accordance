//! One shutdown per voice session. Stop capture before signaling and keep only the
//! unfinished work. A close is keyed by kind, so a new share must wait for it.
use crate::{Error, Result, Voice};
use accordance_api::types::{StreamKind, VoiceStateUpdate};
use std::{
    sync::{
        Mutex,
        atomic::{AtomicBool, Ordering},
    },
    time::Duration,
};

#[cfg(target_arch = "wasm32")]
use gloo_timers::future::sleep;
#[cfg(not(target_arch = "wasm32"))]
use tokio::time::sleep;

#[derive(Default)]
pub(super) struct Shutdown {
    busy: AtomicBool,
    pending: Mutex<Option<Pending>>,
}

#[derive(Clone, Copy)]
struct Pending {
    next_track: Option<StreamKind>,
    presence: bool,
}

// Reject concurrent changes instead of queuing a late stop behind a new start.
// No mutex guard crosses a media operation or retry delay.
pub(super) struct Operation<'a>(&'a AtomicBool);

impl Drop for Operation<'_> {
    fn drop(&mut self) {
        self.0.store(false, Ordering::Release);
    }
}

pub(super) trait Share {
    async fn stop_capture(&self) -> bool;
    async fn close(&self, kind: StreamKind) -> Result<()>;
    async fn clear_presence(&self) -> Result<()>;
}

impl Share for Voice {
    async fn stop_capture(&self) -> bool {
        self.stop_share_capture().await
    }

    async fn close(&self, kind: StreamKind) -> Result<()> {
        self.close_track(kind).await
    }

    async fn clear_presence(&self) -> Result<()> {
        server_reply(self.set_state(VoiceStateUpdate {
            sharing_screen: Some(false),
            ..Default::default()
        }))
        .await
    }
}

// A lost reply must not hold the control forever. Only time out signaling,
// never abandon a pending WebRTC offer to start a second negotiation.
pub(super) async fn server_reply(f: impl Future<Output = Result<()>>) -> Result<()> {
    let request = std::pin::pin!(f);
    let wait = std::pin::pin!(sleep(Duration::from_secs(5)));
    match futures::future::select(request, wait).await {
        futures::future::Either::Left((reply, _)) => reply,
        futures::future::Either::Right(_) => Err(Error::TimedOut),
    }
}

fn transient(error: &Error) -> bool {
    match error {
        Error::TimedOut => true,
        Error::Server(accordance_api::Error::Server(shape)) => matches!(
            shape.code_name(),
            Some("TIMEOUT" | "TOO_MANY_REQUESTS" | "INTERNAL_SERVER_ERROR")
        ),
        _ => error.is_transient(),
    }
}

impl Shutdown {
    fn enter(&self) -> Result<Operation<'_>> {
        if self.busy.swap(true, Ordering::Acquire) {
            return Err(Error::WebRtc("a video change is in progress".into()));
        }
        Ok(Operation(&self.busy))
    }

    pub(super) fn start(&self) -> Result<Operation<'_>> {
        let operation = self.enter()?;
        if self.pending.lock().unwrap().is_some() {
            return Err(Error::WebRtc(
                "finish stopping the previous screen share first".into(),
            ));
        }
        Ok(operation)
    }

    pub(super) async fn stop(&self, share: &impl Share) -> Result<()> {
        let _operation = self.enter()?;
        let saved = *self.pending.lock().unwrap();
        let mut pending = match saved {
            Some(progress) => progress,
            None => {
                if !share.stop_capture().await {
                    return Ok(());
                }
                let progress = Pending {
                    next_track: Some(StreamKind::ScreenAudio),
                    presence: true,
                };
                *self.pending.lock().unwrap() = Some(progress);
                progress
            }
        };
        let mut delays = [200, 600].into_iter();
        loop {
            // Serialize SDP changes. Presence can clear even if a producer close failed.
            let mut result = Ok(());
            while let Some(kind) = pending.next_track {
                if let Err(error) = share.close(kind).await {
                    result = Err(error);
                    break;
                }
                pending.next_track =
                    (kind == StreamKind::ScreenAudio).then_some(StreamKind::Screen);
                *self.pending.lock().unwrap() = Some(pending);
            }
            if pending.presence {
                match share.clear_presence().await {
                    Ok(()) => pending.presence = false,
                    Err(error) if result.is_ok() || !transient(&error) => result = Err(error),
                    Err(_) => {}
                }
            }
            *self.pending.lock().unwrap() = result.is_err().then_some(pending);
            match result {
                Err(error) if transient(&error) => {
                    let Some(ms) = delays.next() else {
                        return Err(error);
                    };
                    sleep(Duration::from_millis(ms)).await;
                }
                other => return other,
            }
        }
    }
}

pub(super) enum Removal {
    Sending,
    AnswerPending(String),
    Detached,
}

pub(super) struct Negotiation {
    pub answer: String,
    /// Only a new removal detaches the sender. The handler decides whether
    /// to stop the transceiver or leave its media section disabled.
    pub detach: Option<bool>,
}

impl Removal {
    // Only the first attempt changes the handler and detaches the sender.
    pub(super) fn prepare(
        &mut self,
        handler: &mut mediasoup_signaling::SendHandler,
        mid: &str,
    ) -> Result<Option<Negotiation>> {
        match self {
            Self::Sending => {
                let (closed, answer) = handler.stop_send(mid)?;
                *self = Self::AnswerPending(answer.clone());
                Ok(Some(Negotiation {
                    answer,
                    detach: Some(closed),
                }))
            }
            Self::AnswerPending(answer) => Ok(Some(Negotiation {
                answer: answer.clone(),
                detach: None,
            })),
            Self::Detached => Ok(None),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::RefCell;

    #[derive(Debug, PartialEq, Eq, Clone, Copy)]
    enum Step {
        Capture,
        Audio,
        Video,
        Presence,
    }
    use Step::*;

    #[derive(Default)]
    struct Fake {
        attempts: RefCell<Vec<Step>>,
        failures: RefCell<Vec<(Step, Error)>>,
    }

    impl Fake {
        fn attempt(&self, step: Step) -> Result<()> {
            self.attempts.borrow_mut().push(step);
            let mut failures = self.failures.borrow_mut();
            if failures.first().is_some_and(|(failed, _)| *failed == step) {
                return Err(failures.remove(0).1);
            }
            Ok(())
        }
    }

    impl Share for Fake {
        async fn stop_capture(&self) -> bool {
            self.attempt(Capture).unwrap();
            true
        }
        async fn close(&self, kind: StreamKind) -> Result<()> {
            self.attempt(match kind {
                StreamKind::ScreenAudio => Audio,
                StreamKind::Screen => Video,
                other => panic!("unexpected close of {other:?}"),
            })
        }
        async fn clear_presence(&self) -> Result<()> {
            self.attempt(Presence)
        }
    }

    #[tokio::test]
    async fn retries_only_unfinished_work() {
        for (step, expected) in [
            (Audio, vec![Capture, Audio, Presence, Audio, Video]),
            (Video, vec![Capture, Audio, Video, Presence, Video]),
            (Presence, vec![Capture, Audio, Video, Presence, Presence]),
        ] {
            let shutdown = Shutdown::default();
            let share = Fake::default();
            share.failures.borrow_mut().push((step, Error::TimedOut));
            shutdown.stop(&share).await.unwrap();
            assert_eq!(*share.attempts.borrow(), expected);
            assert!(shutdown.start().is_ok());
        }
    }

    #[tokio::test]
    async fn manual_retry_after_two_retries_then_restart() {
        let shutdown = Shutdown::default();
        let share = Fake::default();
        for _ in 0..3 {
            share.failures.borrow_mut().push((Video, Error::TimedOut));
        }
        assert!(shutdown.stop(&share).await.is_err());
        assert_eq!(
            *share.attempts.borrow(),
            [Capture, Audio, Video, Presence, Video, Video]
        );
        assert!(shutdown.start().is_err());
        shutdown.stop(&share).await.unwrap();
        assert_eq!(&share.attempts.borrow()[6..], &[Video]);
        assert!(shutdown.start().is_ok());
        shutdown.stop(&share).await.unwrap();
        assert_eq!(
            &share.attempts.borrow()[7..],
            &[Capture, Audio, Video, Presence]
        );
    }

    #[tokio::test]
    async fn permanent_failure_does_not_retry_automatically() {
        let shutdown = Shutdown::default();
        let share = Fake::default();
        share
            .failures
            .borrow_mut()
            .push((Presence, Error::WebRtc("Permission denied".into())));
        assert!(shutdown.stop(&share).await.is_err());
        assert!(shutdown.start().is_err());
        shutdown.stop(&share).await.unwrap();
        assert_eq!(
            *share.attempts.borrow(),
            [Capture, Audio, Video, Presence, Presence]
        );
    }

    #[tokio::test]
    async fn cancelling_backoff_prevents_late_closes() {
        let shutdown = Shutdown::default();
        let share = Fake::default();
        share.failures.borrow_mut().push((Audio, Error::TimedOut));
        {
            let mut stop = std::pin::pin!(shutdown.stop(&share));
            assert!(futures::poll!(&mut stop).is_pending());
            assert!(shutdown.start().is_err());
            assert!(shutdown.stop(&share).await.is_err());
        }
        assert!(shutdown.start().is_err());
        shutdown.stop(&share).await.unwrap();
        assert_eq!(
            *share.attempts.borrow(),
            [Capture, Audio, Presence, Audio, Video]
        );
    }
}
