//! Native screen playback for the experimental Blitz app.

use crate::{
    fullscreen,
    icons::{Icon, Svg},
    voice::{ShareFullscreen, ShareMute, sharer_name},
};
use accordance_api::types::StreamKind;
use blitz_screen::Border;
use dioxus::prelude::*;
use std::{
    cell::{Cell, RefCell},
    rc::Rc,
    sync::Arc,
    time::{Duration, Instant},
};
use voice_engine::{VideoFrame, Voice};

#[derive(Clone)]
struct PictureSurface {
    source: u64,
    frame: Rc<RefCell<Option<Arc<VideoFrame>>>>,
    /// the theme's frame around the picture, read by the paint source
    border: Rc<Cell<Border>>,
}

#[derive(Clone)]
struct ScreenSurface {
    pictures: [PictureSurface; 2],
    /// whose share is collapsed; kept while other channels are open
    collapsed: Signal<Option<i64>>,
    /// whose share was chosen, kept the same way
    watching: Signal<Option<i64>>,
}

fn use_picture_surface() -> PictureSurface {
    let frame = use_hook(|| Rc::new(RefCell::new(None::<Arc<VideoFrame>>)));
    let latest = Rc::downgrade(&frame);
    let border = use_hook(|| Rc::new(Cell::new(Border::default())));
    let diagnostics = std::env::var_os("ACCORDANCE_BLITZ_VIDEO_STATS").is_some();
    let source = dioxus_native::use_wgpu({
        let border = border.clone();
        move || {
            blitz_screen::VideoSource::new(
                move || latest.upgrade().and_then(|slot| slot.borrow().clone()),
                border,
                diagnostics,
            )
        }
    });
    PictureSurface {
        source,
        frame,
        border,
    }
}

/// Register two reusable paint sources per window. A share uploads only
/// when its canvas is mounted and receives a new frame.
pub fn use_screen_surface() {
    let primary = use_picture_surface();
    let secondary = use_picture_surface();
    let collapsed = use_signal(|| None);
    let watching = use_signal(|| None);
    use_context_provider(|| ScreenSurface {
        pictures: [primary, secondary],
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
pub fn ScreenStage(
    voice: Signal<Option<Rc<Voice>>>,
    members: crate::settings::Members,
    stacked: bool,
) -> Element {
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

    let full = use_context::<ShareFullscreen>().0;
    let primary = watching().filter(|user_id| sharers.read().contains(user_id));
    let secondary = if stacked && !full() {
        primary.and_then(|primary| names.iter().find(|(id, _)| *id != primary).cloned())
    } else {
        None
    };
    let compact = secondary.is_some();

    rsx! {
        if let Some(user_id) = primary {
            ScreenTile { user_id, voice, names, slot: 0, compact }
        }
        if let Some((user_id, name)) = secondary {
            ScreenTile { user_id, voice, names: vec![(user_id, name)], slot: 1, compact }
        }
    }
}

/// the share's title bar and, unless collapsed, its picture
#[component]
fn ScreenTile(
    user_id: i64,
    voice: Signal<Option<Rc<Voice>>>,
    names: Vec<(i64, String)>,
    slot: usize,
    compact: bool,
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
            if slot == 1 {
                watching.set(Some(user_id));
            }
            full.set(true);
            fullscreen::enter();
        }
    });

    // Escape, and the desktop ending full screen by itself
    use_future(move || async move {
        if slot != 0 {
            return;
        }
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
        if slot == 0 && *full.peek() {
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
                ScreenPicture {
                    user_id,
                    voice,
                    full: full(),
                    slot,
                    compact,
                    on_double_click: move |()| toggle_full.call(()),
                }
            }
        }
    }
}

#[component]
fn ScreenPicture(
    user_id: i64,
    voice: Signal<Option<Rc<Voice>>>,
    full: bool,
    slot: usize,
    compact: bool,
    on_double_click: EventHandler<()>,
) -> Element {
    // Blitz sends no double-click events
    let mut last_click = use_signal(|| None::<Instant>);
    let surface = use_context::<ScreenSurface>().pictures[slot].clone();
    let mut redraw = use_signal(|| 0u64);
    // the received frame's width and height: the canvas takes its shape, so a share
    // is not drawn inside a wider box with black either side
    let mut shape = use_signal(|| None::<(u32, u32)>);
    let mut presenter = use_signal(|| user_id);
    use_effect(use_reactive!(|user_id| presenter.set(user_id)));

    // the theme's accent around the picture: rounded like the page's panels in the
    // call, square in full screen so the corners of the share stay visible
    let preferences = use_context::<Signal<crate::prefs::Preferences>>();
    let mut system_dark = use_signal(crate::fullscreen::system_dark);
    let accent = preferences.read().theme.accent(system_dark());
    let border = Border {
        color: accent,
        width: 2.0,
        radius: if full { 0.0 } else { 8.0 },
    };
    surface.border.set(border);
    let [r, g, b] = accent;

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
                let mut theme_checked = Instant::now();
                loop {
                    // the desktop's light or dark theme, for System; it rarely changes
                    if theme_checked.elapsed() >= Duration::from_secs(1) {
                        theme_checked = Instant::now();
                        let dark = crate::fullscreen::system_dark();
                        if *system_dark.peek() != dark {
                            system_dark.set(dark);
                        }
                    }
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
                        let size = current
                            .as_ref()
                            .filter(|frame| frame.width > 0 && frame.height > 0)
                            .map(|frame| (frame.width, frame.height));
                        if size.is_some() && *shape.peek() != size {
                            shape.set(size);
                        }
                        *frame.borrow_mut() = current;
                        previous = identity;
                        redraw += 1;
                    }
                    crate::sleep(Duration::from_millis(4)).await;
                }
            }
        }
    });

    // as tall as the layout allows, and as wide as the frame's shape makes that, up to
    // the pane's width (then narrower than tall, with bars above and below instead)
    let height = if full {
        "calc(100vh - 40px)"
    } else if compact {
        "min(44vw, 34vh)"
    } else {
        "min(56vw, 48vh)"
    };
    let width = match shape() {
        Some((width, height_px)) => {
            format!("min(100%, calc({height} * {width} / {height_px}))")
        }
        None => "100%".to_owned(),
    };
    let style = format!("width: {width}; height: {height};");

    rsx! {
        canvas {
            class: "blitz-screen",
            style,
            "src": "{surface.source}",
            "data-frame": "{redraw}",
            // a new frame colour or shape repaints the canvas
            "data-border": "{r:02x}{g:02x}{b:02x}-{full}",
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
