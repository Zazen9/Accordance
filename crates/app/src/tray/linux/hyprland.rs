//! Hyprland has no native minimize operation. Park only our own Wayland
//! window on a private special workspace while a tray host is available.
use std::{
    io::{self, Read, Write},
    os::unix::net::UnixStream,
    path::{Path, PathBuf},
    sync::{
        OnceLock,
        atomic::{AtomicBool, Ordering},
        mpsc,
    },
    time::Duration,
};

static WAKE: OnceLock<Option<mpsc::SyncSender<()>>> = OnceLock::new();
static HIDDEN: AtomicBool = AtomicBool::new(false);

pub(super) fn hide() -> bool {
    let Some(wake) = WAKE.get_or_init(start) else {
        return false;
    };
    HIDDEN.store(true, Ordering::Release);
    // Don't strand a window if the panel disappeared during initialization.
    if !super::is_registered() {
        HIDDEN.store(false, Ordering::Release);
        return false;
    }
    wake_worker(wake)
}

pub(super) fn restore() {
    if let Some(Some(wake)) = WAKE.get() {
        HIDDEN.store(false, Ordering::Release);
        wake_worker(wake);
    }
}

// One pending wake suffices. The worker always reads the latest intent.
fn wake_worker(wake: &mpsc::SyncSender<()>) -> bool {
    !matches!(wake.try_send(()), Err(mpsc::TrySendError::Disconnected(_)))
}

fn start() -> Option<mpsc::SyncSender<()>> {
    let socket = PathBuf::from(std::env::var_os("XDG_RUNTIME_DIR")?)
        .join("hypr")
        .join(std::env::var_os("HYPRLAND_INSTANCE_SIGNATURE")?)
        .join(".socket.sock");
    let (wake, events) = mpsc::sync_channel(1);
    std::thread::Builder::new()
        .name("accordance-window".into())
        .spawn(move || {
            let mut parked = false;
            while events.recv().is_ok() {
                let hide = HIDDEN.load(Ordering::Acquire);
                if !hide && !parked {
                    continue;
                }
                // A lost acknowledgement can still mean the move happened.
                // Allow another Show to retry until restore is confirmed.
                parked = true;
                match move_window(&socket, hide) {
                    Ok(()) => parked = hide,
                    Err(error) => eprintln!("Could not move Accordance window: {error}"),
                }
            }
        })
        .ok()?;
    Some(wake)
}

fn move_window(socket: &Path, hidden: bool) -> io::Result<()> {
    // Only a numeric PID enters the compositor expression.
    let pid = std::process::id();
    let workspace = if hidden {
        format!("'special:accordance-{pid}'")
    } else {
        "tostring(hl.get_active_workspace().id)".to_owned()
    };
    let command = format!(
        "/dispatch hl.dsp.window.move({{workspace={workspace},follow={},window='pid:{pid}'}})",
        !hidden
    );
    let mut stream = UnixStream::connect(socket)?;
    let timeout = Some(Duration::from_secs(1));
    stream.set_write_timeout(timeout)?;
    stream.set_read_timeout(timeout)?;
    stream.write_all(command.as_bytes())?;
    let mut reply = [0; 2];
    stream.read_exact(&mut reply)?;
    if &reply != b"ok" {
        return Err(io::Error::other("compositor rejected window move"));
    }
    Ok(())
}
