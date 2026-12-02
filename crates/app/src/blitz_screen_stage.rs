//! Native screen playback for the experimental Blitz app.

use crate::{
    fullscreen,
    icons::{Icon, Svg},
    voice::{ShareFullscreen, ShareMute, sharer_name},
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
    /// whose share was chosen, kept the same way
    watching: Signal<Option<i64>>,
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
    let watching = use_signal(|| None);
    use_context_provider(|| ScreenSurface {
        source,
        frame,
        collapsed,
        watching,
    });
}

/// whose share to show: the one being watched while it lasts, else the first
fn pick(watching: Option<i64>, sharers: &[i64]) -> Option<i64> {
    watching
        .filter(|user_id| sharers.contains(user_id))
        .or_else(|| sharers.first().copied())
}

#[component]
pub fn ScreenStage(voice: Signal<Option<Rc<Voice>>>, members: crate::settings::Members) -> Element {
    let mut sharers = use_signal(Vec::<i64>::new);
    let surface = use_context::<ScreenSurface>();
    let (mut collapsed, mut watching) = (surface.collapsed, surface.watching);
    use_future(move || async move {
        loop {
            // sorted by user
            let current = voice.peek().as_ref().map_or_else(Vec::new, |voice| {
                voice
                    .video()
                    .into_iter()
                    .filter(|video| video.kind == StreamKind::Screen)
                    .map(|video| video.user_id)
                    .collect()
            });
            let next = pick(*watching.peek(), &current);
            if *watching.peek() != next {
                // a share that ends or changes hands starts out shown next time
                if watching.peek().is_some() {
                    collapsed.set(None);
                }
                watching.set(next);
            }
            let joined = voice.peek().clone();
            if let Some(joined) = joined {
                joined.watch_share(next).await;
            }
            if *sharers.peek() != current {
                sharers.set(current);
            }
            crate::sleep(Duration::from_millis(100)).await;
        }
    });

    let names = sharers()
        .into_iter()
        .map(|user_id| (user_id, sharer_name(members, user_id)))
        .collect::<Vec<_>>();

    rsx! {
        if let Some(user_id) = watching().filter(|user_id| sharers.read().contains(user_id)) {
            ScreenTile { user_id, voice, names }
        }
    }
}

/// the share's title bar and, unless collapsed, its picture
#[component]
fn ScreenTile(
    user_id: i64,
    voice: Signal<Option<Rc<Voice>>>,
    names: Vec<(i64, String)>,
) -> Element {
    let surface = use_context::<ScreenSurface>();
    let (mut collapsed, mut watching) = (surface.collapsed, surface.watching);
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
                if names.len() > 1 {
                    div { class: "share-tabs", role: "group", aria_label: "Screen shares",
                        for (id, name) in names {
                            button {
                                key: "{id}",
                                class: if id == user_id { "share-tab selected" } else { "share-tab" },
                                aria_pressed: id == user_id,
                                title: "Watch {name}’s screen",
                                onclick: move |_| {
                                    collapsed.set(None);
                                    watching.set(Some(id));
                                },
                                Svg { icon: Icon::Monitor, size: 16 }
                                "{name}"
                            }
                        }
                    }
                } else if let Some((_, name)) = names.first() {
                    span { class: "share-name", "{name}’s screen" }
                }
                ShareMute { user_id, voice }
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
    use_effect(use_reactive!(|user_id| presenter.set(user_id)));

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

#[cfg(test)]
mod tests {
    use super::pick;

    #[test]
    fn keeps_the_watched_share_while_it_lasts() {
        assert_eq!(pick(Some(5), &[2, 5]), Some(5));
        assert_eq!(pick(Some(5), &[2, 7]), Some(2));
        assert_eq!(pick(None, &[2]), Some(2));
        assert_eq!(pick(Some(5), &[]), None);
    }
}
