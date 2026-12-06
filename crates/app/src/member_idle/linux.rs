use std::{io, time::Duration};
use tokio::{task::JoinHandle, time::timeout};
use wayland_client::{
    Connection, Dispatch, EventQueue, Proxy, QueueHandle, delegate_noop,
    globals::{GlobalListContents, registry_queue_init},
    protocol::{wl_registry, wl_seat},
};
use wayland_protocols::ext::idle_notify::v1::client::{
    ext_idle_notification_v1 as notification, ext_idle_notifier_v1 as notifier,
};

const PROBE_TIMEOUT: Duration = Duration::from_secs(1);

pub(super) enum Monitor {
    Wayland(Wayland),
    Mutter(zbus::Connection),
    X11(Option<JoinHandle<Option<Duration>>>),
    Unavailable,
}

impl Monitor {
    pub(super) async fn new() -> Self {
        if std::env::var_os("WAYLAND_DISPLAY").is_some()
            || std::env::var_os("WAYLAND_SOCKET").is_some()
        {
            if let Ok(Ok(Some(monitor))) =
                timeout(PROBE_TIMEOUT, tokio::task::spawn_blocking(Wayland::new)).await
            {
                return Self::Wayland(monitor);
            }
            // GNOME exposes its idle counter through the session bus.
            if let Ok(Ok(bus)) = timeout(PROBE_TIMEOUT, zbus::Connection::session()).await {
                return Self::Mutter(bus);
            }
        } else if std::env::var_os("DISPLAY").is_some() {
            return Self::X11(None);
        }
        Self::Unavailable
    }

    pub(super) async fn recent_input(&mut self, window: Duration) -> Option<bool> {
        match self {
            Self::Wayland(monitor) => monitor.recent_input(),
            Self::Mutter(bus) => {
                let reply = timeout(
                    PROBE_TIMEOUT,
                    bus.call_method(
                        Some("org.gnome.Mutter.IdleMonitor"),
                        "/org/gnome/Mutter/IdleMonitor/Core",
                        Some("org.gnome.Mutter.IdleMonitor"),
                        "GetIdletime",
                        &(),
                    ),
                )
                .await
                .ok()?
                .ok()?;
                let millis = reply.body().deserialize::<u64>().ok()?;
                Some(Duration::from_millis(millis) <= window)
            }
            Self::X11(pending) => {
                // Hold on to a timed-out probe so a stalled X server can't
                // cause another blocking job to be spawned every refresh.
                let task = pending.get_or_insert_with(|| tokio::task::spawn_blocking(x11_idle));
                let result = timeout(PROBE_TIMEOUT, task).await.ok()?;
                *pending = None;
                result.ok()?.map(|idle| idle <= window)
            }
            Self::Unavailable => None,
        }
    }
}

fn x11_idle() -> Option<Duration> {
    let (connection, screen) = x11rb::connect(None).ok()?;
    let root = x11rb::connection::Connection::setup(&connection)
        .roots
        .get(screen)?
        .root;
    let info = x11rb::protocol::screensaver::query_info(&connection, root)
        .ok()?
        .reply()
        .ok()?;
    Some(Duration::from_millis(u64::from(info.ms_since_user_input)))
}

pub(super) struct Wayland {
    queue: EventQueue<IdleState>,
    state: IdleState,
}

#[derive(Default)]
struct IdleState {
    idle: bool,
    resumed: bool,
}

impl Wayland {
    fn new() -> Option<Self> {
        let conn = Connection::connect_to_env().ok()?;
        let (globals, queue) = registry_queue_init::<IdleState>(&conn).ok()?;
        let handle = queue.handle();
        let seat: wl_seat::WlSeat = globals.bind(&handle, 1..=1, ()).ok()?;
        let notifier: notifier::ExtIdleNotifierV1 = globals.bind(&handle, 1..=2, ()).ok()?;
        let millis = super::POLL_INTERVAL.as_millis() as u32;
        if notifier.version() >= 2 {
            notifier.get_input_idle_notification(millis, &seat, &handle, ());
        } else {
            notifier.get_idle_notification(millis, &seat, &handle, ());
        }
        queue.flush().ok()?;
        Some(Self {
            queue,
            state: IdleState::default(),
        })
    }

    fn recent_input(&mut self) -> Option<bool> {
        if let Some(read) = self.queue.prepare_read()
            && let Err(err) = read.read()
            && !matches!(err, wayland_client::backend::WaylandError::Io(ref io) if io.kind() == io::ErrorKind::WouldBlock)
        {
            return None;
        }
        self.queue.dispatch_pending(&mut self.state).ok()?;
        // A resume followed by another idle can arrive in the same batch.
        let resumed = std::mem::take(&mut self.state.resumed);
        Some(resumed || !self.state.idle)
    }
}

impl Dispatch<wl_registry::WlRegistry, GlobalListContents> for IdleState {
    fn event(
        _: &mut Self,
        _: &wl_registry::WlRegistry,
        _: wl_registry::Event,
        _: &GlobalListContents,
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
    }
}

delegate_noop!(IdleState: ignore wl_seat::WlSeat);
delegate_noop!(IdleState: ignore notifier::ExtIdleNotifierV1);

impl Dispatch<notification::ExtIdleNotificationV1, ()> for IdleState {
    fn event(
        state: &mut Self,
        _: &notification::ExtIdleNotificationV1,
        event: notification::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        match event {
            notification::Event::Idled => state.idle = true,
            notification::Event::Resumed => {
                state.idle = false;
                state.resumed = true;
            }
            _ => {}
        }
    }
}
