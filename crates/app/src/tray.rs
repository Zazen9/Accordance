//! Linux StatusNotifierItem for the Blitz window, including when run from an AppImage.

use futures::StreamExt;
use zbus::{Connection, Proxy, fdo::DBusProxy, names::BusName};

const ITEM_PATH: &str = "/StatusNotifierItem";
const WATCHER: &str = "org.kde.StatusNotifierWatcher";
const WATCHER_PATH: &str = "/StatusNotifierWatcher";

struct TrayItem {
    pixmap: (i32, i32, Vec<u8>),
}

#[zbus::interface(name = "org.kde.StatusNotifierItem")]
impl TrayItem {
    #[zbus(property)]
    fn id(&self) -> &str {
        "accordance"
    }

    #[zbus(property)]
    fn title(&self) -> &str {
        "Accordance"
    }

    #[zbus(property)]
    fn category(&self) -> &str {
        "Communications"
    }

    #[zbus(property)]
    fn status(&self) -> &str {
        "Active"
    }

    #[zbus(property)]
    fn icon_pixmap(&self) -> Vec<(i32, i32, Vec<u8>)> {
        vec![self.pixmap.clone()]
    }

    fn activate(&self, _x: i32, _y: i32) {
        crate::fullscreen::activate_window();
    }
}

pub fn start() {
    if let Err(error) = std::thread::Builder::new()
        .name("accordance-tray".to_owned())
        .spawn(|| {
            if let Err(error) = futures::executor::block_on(run()) {
                eprintln!("System tray unavailable: {error}");
            }
        })
    {
        eprintln!("Could not start system tray: {error}");
    }
}

async fn run() -> Result<(), Box<dyn std::error::Error>> {
    let icon = image::load_from_memory_with_format(
        include_bytes!("../assets/icons/32x32.png"),
        image::ImageFormat::Png,
    )?
    .into_rgba8();
    let (width, height) = icon.dimensions();
    let mut pixels = icon.into_raw();
    // D-Bus status notifiers expect big-endian ARGB bytes.
    for pixel in pixels.as_chunks_mut::<4>().0 {
        pixel.rotate_right(1);
    }

    let connection = Connection::session().await?;
    connection
        .object_server()
        .at(
            ITEM_PATH,
            TrayItem {
                pixmap: (width as i32, height as i32, pixels),
            },
        )
        .await?;

    let watcher = Proxy::new(&connection, WATCHER, WATCHER_PATH, WATCHER).await?;
    // Subscribe first so a tray that starts or restarts during registration is seen.
    let mut owners = watcher.receive_owner_changed().await?;
    let bus = DBusProxy::new(&connection).await?;
    if bus.name_has_owner(BusName::try_from(WATCHER)?).await? {
        register(&watcher).await;
    }
    while let Some(owner) = owners.next().await {
        if owner.is_some() {
            register(&watcher).await;
        }
    }
    Ok(())
}

async fn register(watcher: &Proxy<'_>) {
    if let Err(error) = watcher
        .call::<_, _, ()>("RegisterStatusNotifierItem", &(ITEM_PATH,))
        .await
    {
        eprintln!("Could not register system tray icon: {error}");
    }
}
