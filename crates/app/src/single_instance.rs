use std::{
    fs::{File, OpenOptions, TryLockError},
    io,
    time::{Duration, Instant},
};

/// Hold the lock for the lifetime of the desktop process, including in the tray.
pub fn acquire() -> io::Result<Option<File>> {
    let directory = dirs::config_dir()
        .ok_or_else(|| io::Error::other("could not find the Accordance configuration directory"))?
        .join("accordance-rs");
    std::fs::create_dir_all(&directory)?;
    let lock = OpenOptions::new()
        .read(true)
        .write(true)
        .create(true)
        .truncate(false)
        .open(directory.join("instance.lock"))?;

    // An AppImage starts its replacement before quitting so spawn errors can
    // still be shown in the old window. The Windows installer starts the new
    // version once the old one has exited, but its lock may linger a moment.
    let updating = std::env::args_os().any(|arg| arg == "--wait-for-previous-instance");
    let deadline = Instant::now() + Duration::from_secs(30);
    loop {
        match lock.try_lock() {
            Ok(()) => return Ok(Some(lock)),
            Err(TryLockError::WouldBlock) if updating && Instant::now() < deadline => {
                std::thread::sleep(Duration::from_millis(100));
            }
            Err(TryLockError::WouldBlock) => return Ok(None),
            Err(TryLockError::Error(error)) => return Err(error),
        }
    }
}
