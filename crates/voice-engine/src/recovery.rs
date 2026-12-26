//! A single owner negotiates receive SDP. Independent, cancellable server
//! requests and retry timers run alongside incoming producer events.
use crate::{Error, Result, Voice, VoiceOptions, server_reply, sleep, transient};
use accordance_api::{
    Session, Subscription,
    types::{Consumed, NewProducer, ProducerClosed, RemoteProducerIds, StreamKind, UserLeftVoice},
};
use futures::{FutureExt, StreamExt, channel::mpsc, future::poll_fn};
use std::{
    collections::HashMap,
    sync::{Arc, Mutex},
    task::{Context, Poll},
    time::Duration,
};

type Key = (i64, StreamKind);
// None requests the room snapshot (initial join or a possible rapid rejoin).
type Target = Option<Key>;
const RETRIES: [u64; 3] = [250, 1000, 3000];
const MAX_REQUESTS: usize = 4;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum RecoveryProblem {
    Unavailable,
    UnsupportedCodec,
    Negotiation,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct RecoveryNotice {
    pub stream: Option<(i64, StreamKind)>,
    pub problem: RecoveryProblem,
}

type Notices = Arc<Mutex<Vec<RecoveryNotice>>>;

pub(super) struct Recovery {
    notices: Notices,
    retry: Mutex<mpsc::Sender<RecoveryNotice>>,
}

impl Voice {
    /// Stop discovery, timers and subscriptions immediately on leave or takeover,
    /// even if another UI task still holds a reference to the old call.
    pub fn cancel_recovery(&self) {
        if let Some(task) = &self.recovery_task {
            task.abort();
        }
    }

    pub fn recovery_notice(&self) -> Option<RecoveryNotice> {
        self.recovery.notices.lock().unwrap().first().copied()
    }

    pub fn dismiss_recovery(&self, notice: RecoveryNotice) {
        self.recovery
            .notices
            .lock()
            .unwrap()
            .retain(|n| *n != notice);
    }

    pub fn retry_recovery(&self, notice: RecoveryNotice) {
        let _ = self.recovery.retry.lock().unwrap().try_send(notice);
    }
}

// Stage offer generation separately. A rejected offer leaves the previous
// handler usable. Once WebRTC accepts it, no further negotiation is safe until
// the matching local answer succeeds. Existing playback stays connected.
pub(super) struct ReceiveSdp(Option<mediasoup_signaling::RecvHandler>);

impl ReceiveSdp {
    pub(super) fn new(handler: mediasoup_signaling::RecvHandler) -> Self {
        Self(Some(handler))
    }

    pub(super) fn stage(&self) -> Result<mediasoup_signaling::RecvHandler> {
        self.0
            .clone()
            .ok_or_else(|| Error::WebRtc("unfinished receive negotiation".into()))
    }

    pub(super) fn accepted(&mut self) {
        self.0 = None;
    }

    pub(super) fn answered(&mut self, handler: mediasoup_signaling::RecvHandler) {
        self.0 = Some(handler);
    }
}

pub(super) trait Receiver {
    async fn attach(&mut self, key: Key, consumed: Consumed) -> Result<()>;
    async fn detach(&mut self, key: Key) -> Result<()>;
}

struct Events {
    new: Subscription,
    closed: Subscription,
    left: Subscription,
    manual: mpsc::Receiver<RecoveryNotice>,
}

pub(super) struct Worker {
    events: Events,
    state: State,
    session: Session,
    capabilities: serde_json::Value,
}

struct ActiveStream {
    producer_id: String,
    resume_consumer_id: Option<String>,
}

struct State {
    channel: i64,
    own: Option<i64>,
    cameras: bool,
    screens: bool,
    active: HashMap<Key, ActiveStream>,
    jobs: Vec<Job>,
    notices: Notices,
    // Dismissal hides a notice. It must not restart work on duplicate events.
    failed: std::collections::HashSet<Target>,
}

enum Reply {
    Snapshot(RemoteProducerIds),
    Stream(Consumed),
    Resumed,
    Gone,
}

#[cfg(not(target_arch = "wasm32"))]
type Work<T> = futures::future::BoxFuture<'static, T>;
#[cfg(target_arch = "wasm32")]
type Work<T> = futures::future::LocalBoxFuture<'static, T>;

// Only native screen video needs the sink installed before packets flow.
// Keep browser, webcam and audio subscriptions on their existing wire path.
fn start_paused(kind: StreamKind) -> bool {
    cfg!(not(target_arch = "wasm32")) && kind == StreamKind::Screen
}

#[derive(Clone, Debug, Eq, PartialEq)]
enum Action {
    Discover,
    Consume,
    Check,
    Resume(String),
}

struct Job {
    target: Target,
    attempt: usize,
    action: Action,
    closed: Option<String>,
    announced: bool,
    request: Option<Work<Result<Reply>>>,
    delay: Option<Work<()>>,
}

impl State {
    fn wants(&self, (id, kind): Key) -> bool {
        Some(id) != self.own
            && match kind {
                StreamKind::Audio => true,
                StreamKind::Video => self.cameras,
                StreamKind::Screen | StreamKind::ScreenAudio => self.screens,
                _ => false,
            }
    }

    fn clear(&mut self, target: Target) {
        self.failed.remove(&target);
        self.jobs.retain(|j| j.target != target);
        self.notices.lock().unwrap().retain(|n| n.stream != target);
    }

    fn schedule(&mut self, target: Target, action: Action) {
        if let Some(key) = target {
            // Only resume can operate on a track that is already attached.
            let eligible = match action {
                Action::Resume(_) => self.active.contains_key(&key),
                Action::Consume | Action::Check => !self.active.contains_key(&key),
                Action::Discover => false,
            };
            if !self.wants(key) || !eligible {
                return;
            }
        }
        if self.failed.contains(&target) || self.jobs.iter().any(|j| j.target == target) {
            return;
        }
        self.jobs.push(Job {
            target,
            attempt: 0,
            action,
            closed: None,
            announced: false,
            request: None,
            delay: None,
        });
    }

    fn schedule_resume(&mut self, key: Key) {
        if let Some(id) = self
            .active
            .get(&key)
            .and_then(|stream| stream.resume_consumer_id.clone())
        {
            self.schedule(Some(key), Action::Resume(id));
        }
    }

    fn announced(&mut self, key: Key) {
        // A snapshot already in flight can say "gone" even after the next
        // producer is announced. Remember one wakeup, never a queue of events.
        if let Some(job) = self.jobs.iter_mut().find(|j| j.target == Some(key)) {
            job.announced = job.request.is_some();
        } else {
            self.schedule(Some(key), Action::Consume);
        }
    }

    fn gone(&mut self, job: Job) {
        self.clear(job.target);
        if job.announced {
            self.schedule(job.target, Action::Consume);
        }
    }

    fn snapshot(&mut self, ids: RemoteProducerIds) {
        use StreamKind::*;
        for (kind, users) in [
            (Audio, ids.remote_audio_ids),
            (Screen, ids.remote_screen_ids),
            (ScreenAudio, ids.remote_screen_audio_ids),
            (Video, ids.remote_video_ids),
        ] {
            for id in users {
                self.schedule(Some((id, kind)), Action::Consume);
            }
        }
    }

    fn closed(&mut self, key: Key, producer: &str) -> bool {
        if let Some(stream) = self.active.get(&key) {
            if stream.producer_id != producer {
                return false;
            }
        } else if let Some(job) = self.jobs.iter_mut().find(|j| j.target == Some(key)) {
            // Several consumers can announce the same close. Don't reset a
            // retry budget or send another consume for the same replacement.
            if job.closed.as_deref() != Some(producer) {
                job.closed = Some(producer.to_owned());
                job.action = Action::Check;
                job.announced = false;
                job.request = None;
            }
            return false;
        } else if !self.failed.contains(&Some(key)) {
            return false;
        }
        let remove = self.active.remove(&key).is_some();
        self.clear(Some(key));
        self.schedule(Some(key), Action::Check);
        if let Some(job) = self.jobs.last_mut().filter(|j| j.target == Some(key)) {
            job.closed = Some(producer.to_owned());
        }
        remove
    }

    fn left(&mut self, id: i64) -> Vec<Key> {
        self.failed
            .retain(|stream| stream.is_some_and(|key| key.0 != id));
        self.jobs
            .retain(|j| j.target.is_some_and(|key| key.0 != id));
        self.notices
            .lock()
            .unwrap()
            .retain(|n| n.stream.is_some_and(|key| key.0 != id));
        let keys: Vec<_> = self
            .active
            .keys()
            .copied()
            .filter(|key| key.0 == id)
            .collect();
        for key in &keys {
            self.active.remove(key);
        }
        // A new announcement may already have been skipped as a duplicate.
        self.schedule(None, Action::Discover);
        keys
    }

    fn report(&mut self, stream: Target, problem: RecoveryProblem) {
        self.clear(stream);
        self.failed.insert(stream);
        self.notices
            .lock()
            .unwrap()
            .push(RecoveryNotice { stream, problem });
    }

    fn manual(&mut self, notice: RecoveryNotice) {
        if notice.problem == RecoveryProblem::Unavailable
            && self.notices.lock().unwrap().contains(&notice)
        {
            self.clear(notice.stream);
            match notice.stream {
                None => self.schedule(None, Action::Discover),
                Some(key) if self.active.contains_key(&key) => self.schedule_resume(key),
                Some(key) => self.schedule(Some(key), Action::Check),
            }
        }
    }
}

impl Recovery {
    pub(super) fn new() -> (Self, mpsc::Receiver<RecoveryNotice>) {
        let (retry, manual) = mpsc::channel(8);
        (
            Self {
                notices: Default::default(),
                retry: Mutex::new(retry),
            },
            manual,
        )
    }

    pub(super) async fn subscribe(
        &self,
        session: &Session,
        channel: i64,
        options: &VoiceOptions,
        capabilities: &serde_json::Value,
        manual: mpsc::Receiver<RecoveryNotice>,
    ) -> Result<Worker> {
        // Subscribe before the initial snapshot so no producer can slip through.
        let new = session.on_new_producer()?;
        let closed = session.on_producer_closed()?;
        let left = session.on_user_leave_voice()?;
        if futures::join!(
            new.wait_started(),
            closed.wait_started(),
            left.wait_started()
        ) != (true, true, true)
        {
            return Err(Error::WebRtc(
                "voice event subscription closed during setup".into(),
            ));
        }
        let mut state = State {
            channel,
            own: options.own_user_id,
            cameras: cfg!(not(target_arch = "wasm32")) && options.receive_video,
            screens: options.receive_screens || options.receive_video,
            active: HashMap::new(),
            jobs: vec![],
            failed: Default::default(),
            notices: self.notices.clone(),
        };
        state.schedule(None, Action::Discover);
        Ok(Worker {
            events: Events {
                new,
                closed,
                left,
                manual,
            },
            state,
            session: session.clone(),
            capabilities: capabilities.clone(),
        })
    }
}

async fn request(
    session: Session,
    caps: serde_json::Value,
    target: Target,
    action: Action,
) -> Result<Reply> {
    let Some((id, kind)) = target else {
        return Ok(Reply::Snapshot(session.get_producers().await?));
    };
    if let Action::Resume(consumer_id) = action {
        session.resume_screen(id, &consumer_id).await?;
        return Ok(Reply::Resumed);
    }
    if action == Action::Check
        && !crate::streams_for(&session.get_producers().await?, id).any(|k| k == kind)
    {
        return Ok(Reply::Gone);
    }
    let result = if start_paused(kind) {
        session.consume_paused_screen(id, caps).await
    } else {
        session.consume(kind, id, caps).await
    };
    match result {
        Ok(consumed) => Ok(Reply::Stream(consumed)),
        // NOT_FOUND can also mean the transport is missing. Check the actual
        // producer list before deciding that the member stopped sharing.
        Err(accordance_api::Error::Server(shape)) if shape.code_name() == Some("NOT_FOUND") => {
            if crate::streams_for(&session.get_producers().await?, id).any(|k| k == kind) {
                Err(accordance_api::Error::Server(shape).into())
            } else {
                Ok(Reply::Gone)
            }
        }
        Err(e) => Err(e.into()),
    }
}

impl State {
    fn failed(&mut self, mut job: Job, error: Error) {
        let code = match &error {
            Error::Server(accordance_api::Error::Server(shape)) => shape.code_name(),
            _ => None,
        };
        if code == Some("PRECONDITION_FAILED") {
            self.report(job.target, RecoveryProblem::UnsupportedCodec);
        } else if (transient(&error) || code == Some("NOT_FOUND"))
            && let Some(ms) = RETRIES.get(job.attempt)
        {
            job.delay = Some(Box::pin(sleep(Duration::from_millis(*ms))));
            job.attempt += 1;
            job.announced = false;
            if job.action == Action::Consume {
                job.action = Action::Check;
            }
            job.request = None;
            self.jobs.push(job);
        } else {
            self.report(job.target, RecoveryProblem::Unavailable);
        }
    }

    // One job per member/kind plus one discovery job. Sleeping retries occupy
    // no network slots. Dropping a job cancels its timer or outstanding RPC.
    fn poll(
        &mut self,
        cx: &mut Context<'_>,
        mut start: impl FnMut(Target, Action) -> Work<Result<Reply>>,
    ) -> Poll<(Job, Result<Reply>)> {
        let mut running = self.jobs.iter().filter(|j| j.request.is_some()).count();
        for priority in [true, false] {
            for (i, job) in self.jobs.iter_mut().enumerate() {
                if job.target.is_none_or(|key| key.1 == StreamKind::Audio) != priority {
                    continue;
                }
                if let Some(delay) = &mut job.delay {
                    if delay.as_mut().poll(cx).is_pending() {
                        continue;
                    }
                    job.delay = None;
                }
                if job.request.is_none() {
                    // Keep one slot available for a new voice even when every screen stalls.
                    if running >= MAX_REQUESTS - usize::from(!priority) {
                        continue;
                    }
                    running += 1;
                    job.request = Some(start(job.target, job.action.clone()));
                }
                if let Poll::Ready(result) = job.request.as_mut().unwrap().as_mut().poll(cx) {
                    return Poll::Ready((self.jobs.remove(i), result));
                }
            }
        }
        Poll::Pending
    }

    async fn finish(&mut self, receiver: &mut impl Receiver, job: Job, result: Result<Reply>) {
        match result {
            Ok(Reply::Snapshot(ids)) => self.snapshot(ids),
            Ok(Reply::Gone) => self.gone(job),
            Ok(Reply::Resumed) => {}
            Ok(Reply::Stream(consumed)) => {
                let key = job.target.expect("stream request");
                let stream = ActiveStream {
                    producer_id: consumed.producer_id.clone(),
                    resume_consumer_id: (start_paused(key.1) && consumed.resume_by_id)
                        .then(|| consumed.consumer_id.clone()),
                };
                match receiver.attach(key, consumed).await {
                    Ok(()) => {
                        self.active.insert(key, stream);
                        self.schedule_resume(key);
                    }
                    // Once WebRTC has accepted an offer, replaying consume may
                    // corrupt the shared receive transport. Never restart the call.
                    Err(Error::Signaling(mediasoup_signaling::Error::Unsupported(_))) => {
                        self.report(job.target, RecoveryProblem::UnsupportedCodec)
                    }
                    Err(_) => self.report(job.target, RecoveryProblem::Negotiation),
                }
            }
            Err(error) => self.failed(job, error),
        }
    }
}

impl Worker {
    pub(super) async fn run(self, mut receiver: impl Receiver) {
        let Self {
            mut state,
            mut events,
            session,
            capabilities,
        } = self;
        loop {
            futures::select! {
                event = events.new.next_as::<NewProducer>().fuse() => match event {
                    Some(Ok(e)) if e.channel_id == state.channel => state.announced((e.remote_id, e.kind)),
                    None => break,
                    _ => {}
                },
                event = events.closed.next_as::<ProducerClosed>().fuse() => match event {
                    Some(Ok(e)) if e.channel_id == state.channel => {
                        let key = (e.remote_id, e.kind);
                        if state.closed(key, &e.producer_id) && receiver.detach(key).await.is_err() {
                            state.report(Some(key), RecoveryProblem::Negotiation);
                        }
                    }
                    None => break,
                    _ => {}
                },
                event = events.left.next_as::<UserLeftVoice>().fuse() => match event {
                    Some(Ok(e)) if e.channel_id == state.channel && Some(e.user_id) != state.own => {
                        for key in state.left(e.user_id) {
                            if receiver.detach(key).await.is_err() {
                                tracing::warn!("could not detach a departed member's stream");
                            }
                        }
                    }
                    None => break,
                    _ => {}
                },
                cmd = events.manual.next().fuse() => match cmd {
                    Some(notice) => state.manual(notice),
                    None => break,
                },
                (job, result) = poll_fn(|cx| state.poll(cx, |target, action| {
                    Box::pin(server_reply(request(session.clone(), capabilities.clone(), target, action)))
                })).fuse() => {
                    state.finish(&mut receiver, job, result).await;
                }
            }
        }
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    use StreamKind::*;

    fn active(producer_id: &str) -> ActiveStream {
        ActiveStream {
            producer_id: producer_id.into(),
            resume_consumer_id: None,
        }
    }

    fn state() -> State {
        State {
            channel: 3,
            own: Some(1),
            cameras: false,
            screens: true,
            active: HashMap::new(),
            jobs: vec![],
            failed: Default::default(),
            notices: Default::default(),
        }
    }

    #[test]
    fn only_native_screen_video_starts_paused() {
        for kind in [Audio, ScreenAudio, Video] {
            assert!(!start_paused(kind));
        }
        assert_eq!(start_paused(Screen), cfg!(not(target_arch = "wasm32")));
    }

    #[cfg(not(target_arch = "wasm32"))]
    #[tokio::test]
    async fn resume_retries_in_place_and_cancels_on_close_or_leave() {
        for leave in [false, true] {
            let mut s = state();
            let key = (2, Screen);
            s.active.insert((2, Audio), active("voice"));
            s.active.insert(
                key,
                ActiveStream {
                    producer_id: "screen".into(),
                    resume_consumer_id: Some("consumer".into()),
                },
            );
            s.schedule_resume(key);
            let job = s.jobs.pop().unwrap();
            s.failed(job, Error::TimedOut);
            s.announced(key);
            assert!(!s.closed(key, "previous"));
            assert_eq!(s.jobs.len(), 1);
            assert_eq!(s.jobs[0].action, Action::Resume("consumer".into()));
            assert_eq!(s.jobs[0].attempt, 1);
            if leave {
                assert!(s.left(2).contains(&key));
                assert_eq!(s.jobs[0].action, Action::Discover);
            } else {
                assert!(s.closed(key, "screen"));
                assert_eq!(s.jobs[0].action, Action::Check);
                assert_eq!(s.active[&(2, Audio)].producer_id, "voice");
            }
            assert_eq!(s.jobs.len(), 1);
            assert!(!s.active.contains_key(&key));
        }
    }

    #[test]
    fn replacement_before_close_and_late_duplicate() {
        let mut s = state();
        let key = (2, Screen);
        s.active.insert(key, active("old"));
        s.announced(key);
        assert!(s.jobs.is_empty());
        assert!(s.closed(key, "old"));
        assert_eq!(s.jobs[0].action, Action::Check);
        s.jobs.clear();
        s.active.insert(key, active("new"));
        assert!(!s.closed(key, "old"));
        assert!(s.jobs.is_empty());
        assert_eq!(s.active[&key].producer_id, "new");
    }

    #[test]
    fn rapid_rejoin_preserves_other_members_and_prioritizes_voice() {
        let mut s = state();
        s.active.insert((2, Audio), active("old"));
        s.active.insert((3, Audio), active("other"));
        s.schedule(Some((2, Screen)), Action::Consume);
        s.report(Some((2, ScreenAudio)), RecoveryProblem::Unavailable);
        assert_eq!(s.left(2), [(2, Audio)]);
        assert!(s.notices.lock().unwrap().is_empty());
        assert_eq!(s.jobs.len(), 1);
        assert_eq!(s.jobs.pop().unwrap().target, None);
        s.snapshot(RemoteProducerIds {
            remote_audio_ids: vec![1, 2, 3],
            remote_screen_ids: vec![2, 2],
            remote_video_ids: vec![2],
            ..Default::default()
        });
        assert_eq!(
            s.jobs.iter().map(|j| j.target).collect::<Vec<_>>(),
            [Some((2, Audio)), Some((2, Screen))]
        );
    }

    #[tokio::test]
    async fn three_retries_then_manual_recovery_and_no_retry_after_leave() {
        let mut s = state();
        let key = (4, Screen);
        s.schedule(Some(key), Action::Consume);
        for attempt in 0..=3 {
            let job = s.jobs.pop().unwrap();
            assert_eq!(job.attempt, attempt);
            assert_eq!(job.delay.is_some(), attempt != 0);
            assert_eq!(job.action == Action::Check, attempt != 0);
            s.failed(job, Error::TimedOut);
        }
        assert!(s.jobs.is_empty());
        let notice = s.notices.lock().unwrap()[0];
        assert_eq!(notice.problem, RecoveryProblem::Unavailable);
        s.schedule(Some(key), Action::Consume);
        assert!(
            s.jobs.is_empty(),
            "duplicate announcement reset retry budget"
        );
        s.manual(notice);
        assert!(s.notices.lock().unwrap().is_empty());
        assert_eq!(s.jobs.len(), 1);
        assert_eq!(s.jobs[0].attempt, 0);
        assert_eq!(s.jobs[0].action, Action::Check);
        let job = s.jobs.pop().unwrap();
        s.failed(job, Error::TimedOut);
        s.left(key.0);
        s.manual(notice);
        assert_eq!(s.jobs.len(), 1);
        assert_eq!(s.jobs[0].target, None);
    }

    #[test]
    fn stalled_screens_leave_capacity_for_voice() {
        let mut s = state();
        let mut cx = Context::from_waker(futures::task::noop_waker_ref());
        for id in 2..12 {
            s.schedule(Some((id, Screen)), Action::Consume);
        }
        assert!(
            s.poll(&mut cx, |_, _| Box::pin(futures::future::pending()))
                .is_pending()
        );
        assert_eq!(
            s.jobs.iter().filter(|j| j.request.is_some()).count(),
            MAX_REQUESTS - 1
        );
        s.schedule(Some((2, Audio)), Action::Consume);
        let Poll::Ready((job, _)) = s.poll(&mut cx, |target, _| {
            assert_eq!(target, Some((2, Audio)));
            Box::pin(async { Ok(Reply::Gone) })
        }) else {
            panic!("a stalled screen blocked voice")
        };
        assert_eq!(job.target, Some((2, Audio)));
    }

    #[test]
    fn codec_failure_is_explained_once_and_clears_on_close() {
        let mut s = state();
        let key = (2, Screen);
        s.schedule(Some(key), Action::Consume);
        let job = s.jobs.pop().unwrap();
        let error = accordance_api::Error::Server(accordance_api::ErrorShape {
            message: String::new(),
            code: 0,
            data: serde_json::json!({"code":"PRECONDITION_FAILED"}),
        });
        s.failed(job, error.into());
        let notice = s.notices.lock().unwrap()[0];
        assert_eq!(notice.problem, RecoveryProblem::UnsupportedCodec);
        s.manual(notice);
        s.schedule(Some(key), Action::Consume);
        assert!(s.jobs.is_empty());
        assert!(!s.closed(key, "old"));
        assert!(s.notices.lock().unwrap().is_empty());
        assert_eq!(s.jobs[0].action, Action::Check);
    }

    #[test]
    fn duplicate_close_keeps_the_in_flight_replacement_lookup() {
        let mut s = state();
        let key = (2, Screen);
        s.active.insert(key, active("old"));
        assert!(s.closed(key, "old"));
        s.jobs[0].request = Some(Box::pin(futures::future::pending()));
        assert!(!s.closed(key, "old"));
        assert_eq!(s.jobs.len(), 1);
        assert!(s.jobs[0].request.is_some());
    }

    #[test]
    fn an_unanswered_offer_cannot_be_replayed() {
        let params = mediasoup_signaling::TransportParameters::from_json(&serde_json::json!({}));
        let mut sdp = ReceiveSdp::new(mediasoup_signaling::RecvHandler::new(params));
        let pending = sdp.stage().unwrap();
        sdp.accepted();
        assert!(sdp.stage().is_err());
        sdp.answered(pending);
        assert!(sdp.stage().is_ok());
    }

    #[test]
    fn restart_during_a_stale_lookup_gets_one_fresh_attempt() {
        let mut s = state();
        let key = (2, Screen);
        s.active.insert(key, active("previous"));
        assert!(s.closed(key, "previous"));
        s.jobs[0].request = Some(Box::pin(futures::future::pending()));
        s.announced(key);
        s.announced(key);
        let stale = s.jobs.pop().unwrap();
        s.gone(stale);
        assert_eq!(s.jobs.len(), 1);
        assert_eq!(s.jobs[0].target, Some(key));
        let fresh = s.jobs.pop().unwrap();
        s.gone(fresh);
        assert!(s.jobs.is_empty());
    }
}
