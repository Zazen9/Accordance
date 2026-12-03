//! Linux StatusNotifierItem for the Blitz window, including when run from an AppImage.

use blitz_shell::{TrayCommand, Window, send_tray_command};
use futures::{StreamExt, channel::mpsc};
use std::{
    collections::HashMap,
    sync::{
        Mutex, OnceLock,
        atomic::{AtomicBool, Ordering},
    },
};
use zbus::zvariant::{OwnedObjectPath, Value};
use zbus::{Connection, Proxy, fdo::DBusProxy, names::BusName};

const ITEM_PATH: &str = "/StatusNotifierItem";
const MENU_PATH: &str = "/TrayMenu";
const WATCHER: &str = "org.kde.StatusNotifierWatcher";
const WATCHER_PATH: &str = "/StatusNotifierWatcher";

static REGISTERED: AtomicBool = AtomicBool::new(false);
static FOCUSED: AtomicBool = AtomicBool::new(true);
static NOTIFICATIONS: OnceLock<Mutex<mpsc::Sender<()>>> = OnceLock::new();

pub fn set_focused(focused: bool) {
    FOCUSED.store(focused, Ordering::Relaxed);
}

pub fn notify_direct_message() {
    if !FOCUSED.load(Ordering::Relaxed)
        && let Some(sender) = NOTIFICATIONS.get()
        && let Ok(mut sender) = sender.lock()
    {
        let _ = sender.try_send(());
    }
}

pub fn minimize_on_close(window: &Window) -> bool {
    if !REGISTERED.load(Ordering::Acquire) {
        return false;
    }
    set_focused(false);
    // Wayland does not let clients hide a window. Keep its taskbar entry so
    // users can restore it even if the compositor declines activation.
    if window.is_visible().is_some() {
        window.set_visible(false);
    } else {
        window.set_minimized(true);
    }
    true
}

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

    #[zbus(property)]
    fn menu(&self) -> OwnedObjectPath {
        OwnedObjectPath::try_from(MENU_PATH).expect("valid tray menu path")
    }

    #[zbus(property)]
    fn item_is_menu(&self) -> bool {
        false
    }

    fn activate(&self, _x: i32, _y: i32) {
        send_tray_command(TrayCommand::Show);
    }
}

const SHOW: i32 = 1;
const QUIT: i32 = 2;

type MenuProperties = HashMap<&'static str, Value<'static>>;
type MenuLayout = (i32, MenuProperties, Vec<Value<'static>>);

fn menu_properties(id: i32, properties: &[String]) -> MenuProperties {
    let mut values: MenuProperties = match id {
        0 => [("children-display", Value::from("submenu"))].into(),
        SHOW => [("label", Value::from("Show Accordance"))].into(),
        QUIT => [("label", Value::from("Quit Accordance"))].into(),
        _ => HashMap::new(),
    };
    if !properties.is_empty() {
        values.retain(|key, _| properties.iter().any(|name| name == key));
    }
    values
}

struct TrayMenu;

#[zbus::interface(name = "com.canonical.dbusmenu")]
impl TrayMenu {
    #[zbus(property)]
    fn version(&self) -> u32 {
        3
    }

    #[zbus(property)]
    fn status(&self) -> &str {
        "normal"
    }

    #[zbus(property)]
    fn text_direction(&self) -> &str {
        "ltr"
    }

    #[zbus(property)]
    fn icon_theme_path(&self) -> Vec<String> {
        Vec::new()
    }

    #[zbus(out_args("revision", "layout"))]
    fn get_layout(&self, parent_id: i32, depth: i32, properties: Vec<String>) -> (u32, MenuLayout) {
        let mut children = Vec::new();
        if parent_id == 0 && depth != 0 {
            for id in [SHOW, QUIT] {
                let leaf: MenuLayout = (id, menu_properties(id, &properties), Vec::new());
                children.push(Value::from(leaf));
            }
        }
        (
            1,
            (parent_id, menu_properties(parent_id, &properties), children),
        )
    }

    fn get_group_properties(
        &self,
        ids: Vec<i32>,
        properties: Vec<String>,
    ) -> Vec<(i32, MenuProperties)> {
        let ids = if ids.is_empty() {
            vec![0, SHOW, QUIT]
        } else {
            ids
        };
        ids.into_iter()
            .map(|id| (id, menu_properties(id, &properties)))
            .collect()
    }

    fn about_to_show(&self, _id: i32) -> bool {
        false
    }

    fn event(&self, id: i32, event_id: &str, _data: Value<'_>, _timestamp: u32) {
        match (id, event_id) {
            (SHOW, "clicked") => send_tray_command(TrayCommand::Show),
            (QUIT, "clicked") => send_tray_command(TrayCommand::Quit),
            _ => {}
        }
    }
}

pub fn start() {
    if let Err(error) = std::thread::Builder::new()
        .name("accordance-tray".to_owned())
        .spawn(|| {
            if let Err(error) = futures::executor::block_on(run()) {
                set_registered(false);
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

    connection.object_server().at(MENU_PATH, TrayMenu).await?;
    let (sender, receiver) = mpsc::channel(1);
    let _ = NOTIFICATIONS.set(Mutex::new(sender));
    let watch = watch_tray(&connection);
    let notify = notifications(&connection, receiver);
    futures::pin_mut!(watch, notify);
    match futures::future::select(watch, notify).await {
        futures::future::Either::Left((result, _)) => Ok(result?),
        futures::future::Either::Right(((), watch)) => Ok(watch.await?),
    }
}

async fn watch_tray(connection: &Connection) -> Result<(), zbus::Error> {
    let watcher = zbus::proxy::Builder::<Proxy<'_>>::new(connection)
        .destination(WATCHER)?
        .path(WATCHER_PATH)?
        .interface(WATCHER)?
        .cache_properties(zbus::proxy::CacheProperties::No)
        .build()
        .await?;
    // Subscribe first so a tray that starts or restarts during registration is seen.
    let owners = watcher
        .receive_owner_changed()
        .await?
        .map(|owner| Some(owner.is_some()));
    let hosts = watcher
        .receive_signal("StatusNotifierHostRegistered")
        .await?
        .map(|_| None);
    let gone = watcher
        .receive_signal("StatusNotifierHostUnregistered")
        .await?
        .map(|_| None);
    let mut events = futures::stream::select(owners, futures::stream::select(hosts, gone));
    let bus = DBusProxy::new(connection).await?;
    let mut present = bus.name_has_owner(BusName::try_from(WATCHER)?).await?;
    if present {
        register(&watcher).await;
    }
    while let Some(event) = events.next().await {
        if let Some(owner_exists) = event {
            present = owner_exists;
        }
        if present {
            register(&watcher).await;
        } else {
            set_registered(false);
        }
    }
    set_registered(false);
    Ok(())
}

fn set_registered(registered: bool) {
    if REGISTERED.swap(registered, Ordering::AcqRel) && !registered {
        // Restore a hidden X11 window if the tray disappears.
        send_tray_command(TrayCommand::ShowIfHidden);
    }
}

async fn register(watcher: &Proxy<'_>) {
    let registered = match watcher
        .call::<_, _, ()>("RegisterStatusNotifierItem", &(ITEM_PATH,))
        .await
    {
        Ok(()) => watcher
            .get_property("IsStatusNotifierHostRegistered")
            .await
            .unwrap_or(false),
        Err(error) => {
            eprintln!("Could not register system tray icon: {error}");
            false
        }
    };
    set_registered(registered);
}

async fn notifications(connection: &Connection, mut messages: mpsc::Receiver<()>) {
    let Ok(service) = Proxy::new(
        connection,
        "org.freedesktop.Notifications",
        "/org/freedesktop/Notifications",
        "org.freedesktop.Notifications",
    )
    .await
    else {
        return;
    };
    let mut id = 0u32;
    while messages.next().await.is_some() {
        if FOCUSED.load(Ordering::Relaxed) {
            continue;
        }
        let hints: HashMap<&str, Value<'_>> = [("desktop-entry", Value::from("accordance"))].into();
        let result = service
            .call(
                "Notify",
                &(
                    "Accordance",
                    id,
                    "accordance",
                    "New direct message",
                    "Open Accordance to read it.",
                    Vec::<&str>::new(),
                    hints,
                    -1i32,
                ),
            )
            .await;
        id = result.unwrap_or(0);
    }
}
