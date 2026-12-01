//! Native screen playback for the experimental Blitz app.

use accordance_api::types::StreamKind;
use dioxus::prelude::*;
use std::{cell::RefCell, rc::Rc, sync::Arc, time::Duration};
use voice_engine::{VideoFrame, Voice};

#[derive(Clone)]
struct ScreenSurface {
    source: u64,
    frame: Rc<RefCell<Option<Arc<VideoFrame>>>>,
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
    use_context_provider(|| ScreenSurface { source, frame });
}

#[component]
pub fn ScreenStage(voice: Signal<Option<Rc<Voice>>>, connection: crate::Connection) -> Element {
    let mut presenter = use_signal(|| None::<i64>);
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

#[component]
fn ScreenTile(user_id: i64, voice: Signal<Option<Rc<Voice>>>, name: String) -> Element {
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
        figure { class: "screen-share",
            figcaption { "{name}’s screen" }
            canvas {
                class: "blitz-screen",
                "src": "{surface.source}",
                "data-frame": "{redraw}",
            }
        }
    }
}
