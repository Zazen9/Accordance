//! Native screen playback for the experimental Blitz app.

use crate::{
    fullscreen,
    icons::{Icon, Svg},
    voice::ShareFullscreen,
};
use accordance_api::types::StreamKind;
use dioxus::prelude::*;
use std::{
    cell::RefCell,
    rc::Rc,
    sync::Arc,
    time::{Duration, Instant},
};
use voice_engine::{VideoFrame, Voice};

#[derive(Clone)]
struct ScreenSurface {
    source: u64,
    frame: Rc<RefCell<Option<Arc<VideoFrame>>>>,
    /// whose share is collapsed; kept while other channels are open
    collapsed: Signal<Option<i64>>,
}

/// Register one paint source per app window. Repeated joins and shares reuse its
/// texture instead of registering a new one each time a tile is mounted.
pub fn use_screen_surface() {
    let frame = use_hook(|| Rc::new(RefCell::new(None::<Arc<VideoFrame>>)));
    let latest = Rc::downgrade(&frame);
    let diagnostics = std::env::var_os("ACCORDANCE_BLITZ_VIDEO_STATS").is_some();
    let source = dioxus_native::use_wgpu(|| {
        blitz_screen::VideoSource::new(
            move || latest.upgrade().and_then(|slot| slot.borrow().clone()),
            diagnostics,
        )
    });
    let collapsed = use_signal(|| None);
    use_context_provider(|| ScreenSurface {
        source,
        frame,
        collapsed,
    });
}

#[component]
pub fn ScreenStage(voice: Signal<Option<Rc<Voice>>>, connection: crate::Connection) -> Element {
    let mut presenter = use_signal(|| None::<i64>);
    let mut collapsed = use_context::<ScreenSurface>().collapsed;
    use_future(move || async move {
        loop {
            let current = voice.peek().as_ref().and_then(|voice| {
                voice
                    .video()
                    .into_iter()
                    .filter(|video| video.kind == StreamKind::Screen)
                    .map(|video| video.user_id)
                    .min()
            });
            if *presenter.peek() != current {
                // a share that ends or changes hands starts out shown next time
                if presenter.peek().is_some() {
                    collapsed.set(None);
                }
                presenter.set(current);
            }
            crate::sleep(Duration::from_millis(100)).await;
        }
    });

    rsx! {
        if let Some(user_id) = presenter() {
            ScreenTile {
                user_id,
                voice,
                name: connection.server.user_name(user_id)
                    .map_or_else(|| format!("User {user_id}"), str::to_owned),
            }
        }
    }
}

/// the share's title bar and, unless collapsed, its picture
#[component]
fn ScreenTile(user_id: i64, voice: Signal<Option<Rc<Voice>>>, name: String) -> Element {
    let mut collapsed = use_context::<ScreenSurface>().collapsed;
    let mut full = use_context::<ShareFullscreen>().0;
    let hidden = collapsed() == Some(user_id);

    let toggle_full = use_callback(move |()| {
        if full() {
            full.set(false);
            fullscreen::leave();
        } else {
            full.set(true);
            fullscreen::enter();
        }
    });

    // Escape, and the desktop ending full screen by itself
    use_future(move || async move {
        let mut entered = false;
        loop {
            if *full.peek() {
                let active = fullscreen::active();
                if fullscreen::take_escape() || (entered && !active) {
                    full.set(false);
                    fullscreen::leave();
                }
                entered = active;
            } else {
                entered = false;
            }
            crate::sleep(Duration::from_millis(50)).await;
        }
    });

    // the share ended, or the call did
    use_drop(move || {
        if *full.peek() {
            full.set(false);
            fullscreen::leave();
        }
    });

    rsx! {
        figure { class: if hidden { "screen-share collapsed" } else { "screen-share" },
            figcaption {
                class: "share-bar",
                // the whole collapsed bar shows the share again
                onclick: move |_| {
                    if hidden {
                        collapsed.set(None);
                    }
                },
                span { class: "share-name", "{name}’s screen" }
                if !full() {
                    button {
                        class: "icon-button",
                        aria_label: if hidden { "Show screen share" } else { "Collapse screen share" },
                        title: if hidden { "Show" } else { "Collapse" },
                        aria_expanded: !hidden,
                        onclick: move |_| collapsed.set(if hidden { None } else { Some(user_id) }),
                        Svg { icon: if hidden { Icon::ChevronDown } else { Icon::ChevronUp }, size: 18 }
                    }
                }
                if !hidden {
                    button {
                        class: "icon-button",
                        aria_label: if full() { "Exit full screen" } else { "Full screen" },
                        title: if full() { "Exit full screen (Esc)" } else { "Full screen" },
                        onclick: move |_| toggle_full.call(()),
                        Svg { icon: if full() { Icon::Shrink } else { Icon::Expand }, size: 18 }
                    }
                }
            }
            if !hidden {
                ScreenPicture { user_id, voice, on_double_click: move |()| toggle_full.call(()) }
            }
        }
    }
}

#[component]
fn ScreenPicture(
    user_id: i64,
    voice: Signal<Option<Rc<Voice>>>,
    on_double_click: EventHandler<()>,
) -> Element {
    // Blitz sends no double-click events
    let mut last_click = use_signal(|| None::<Instant>);
    let surface = use_context::<ScreenSurface>();
    let mut redraw = use_signal(|| 0u64);
    let mut presenter = use_signal(|| user_id);
    use_effect(move || presenter.set(user_id));

    use_drop({
        let frame = surface.frame.clone();
        move || *frame.borrow_mut() = None
    });

    use_future({
        let frame = surface.frame.clone();
        move || {
            let frame = frame.clone();
            async move {
                let mut previous = None;
                loop {
                    let current = voice.peek().as_ref().and_then(|voice| {
                        voice.latest_frame(*presenter.peek(), StreamKind::Screen)
                    });
                    let identity = current.as_ref().map(Arc::downgrade);
                    let same = match (&previous, &identity) {
                        (Some(old), Some(new)) => std::sync::Weak::ptr_eq(old, new),
                        (None, None) => true,
                        _ => false,
                    };
                    if !same {
                        *frame.borrow_mut() = current;
                        previous = identity;
                        redraw += 1;
                    }
                    crate::sleep(Duration::from_millis(4)).await;
                }
            }
        }
    });

    rsx! {
        canvas {
            class: "blitz-screen",
            "src": "{surface.source}",
            "data-frame": "{redraw}",
            onclick: move |_| {
                let now = Instant::now();
                let double = last_click
                    .peek()
                    .is_some_and(|last| now.duration_since(last) < Duration::from_millis(400));
                last_click.set(if double { None } else { Some(now) });
                if double {
                    on_double_click.call(());
                }
            },
        }
    }
}
