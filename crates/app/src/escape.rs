//! Escape closes the most recently opened dialog or panel that asked for it.
//!
//! Key events reach Dioxus only through the focused element, and Blitz focuses only text
//! fields, so a panel's own `onkeydown` misses most presses. Escape is caught for the
//! whole window instead: by the window event hook in the Blitz build (`main.rs`) and by
//! a document listener on the web and in the WebView build. [`use_dispatch`] runs once at the app's root.

use dioxus::prelude::*;
use futures::task::AtomicWaker;
use std::{
    cell::{Cell, RefCell},
    future::poll_fn,
    sync::atomic::{AtomicU64, Ordering},
    task::Poll,
};

static PRESSES: AtomicU64 = AtomicU64::new(0);
static WAKER: AtomicWaker = AtomicWaker::new();

thread_local! {
    /// open dialogs and panels, oldest first
    static HANDLERS: RefCell<Vec<(u64, EventHandler<()>)>> = const { RefCell::new(Vec::new()) };
    static NEXT_ID: Cell<u64> = const { Cell::new(0) };
}

/// Escape was pressed somewhere in the window
pub fn pressed() {
    PRESSES.fetch_add(1, Ordering::Relaxed);
    WAKER.wake();
}

/// calls `on_escape` when Escape is pressed while this component is the newest one
/// mounted that uses this hook
pub fn use_escape(on_escape: EventHandler<()>) {
    let id = use_hook(|| {
        let id = NEXT_ID.with(|next| {
            let id = next.get();
            next.set(id + 1);
            id
        });
        HANDLERS.with(|handlers| handlers.borrow_mut().push((id, on_escape)));
        id
    });

    use_drop(move || {
        HANDLERS.with(|handlers| handlers.borrow_mut().retain(|(other, _)| *other != id));
    });
}

/// hands each Escape press to the newest handler; presses that arrive together count once
pub fn use_dispatch() {
    #[cfg(target_arch = "wasm32")]
    use_hook(listen_on_document);

    // the WebView build: the same listener, reporting through `eval`
    #[cfg(all(
        feature = "desktop",
        not(feature = "native"),
        not(target_arch = "wasm32")
    ))]
    use_future(|| async {
        let mut listener = document::eval(
            "document.addEventListener('keydown', (event) => {
                if (event.key === 'Escape' && !event.repeat) dioxus.send(true);
            });",
        );

        while listener.recv::<bool>().await.is_ok() {
            pressed();
        }
    });

    use_future(|| async {
        let mut seen = PRESSES.load(Ordering::Relaxed);

        loop {
            poll_fn(|cx| {
                WAKER.register(cx.waker());
                let now = PRESSES.load(Ordering::Relaxed);

                if now == seen {
                    Poll::Pending
                } else {
                    seen = now;
                    Poll::Ready(())
                }
            })
            .await;

            let newest =
                HANDLERS.with(|handlers| handlers.borrow().last().map(|(_, handler)| *handler));

            if let Some(handler) = newest {
                handler.call(());
            }
        }
    });
}

#[cfg(target_arch = "wasm32")]
fn listen_on_document() {
    use wasm_bindgen::{JsCast, closure::Closure};

    let Some(document) = web_sys::window().and_then(|window| window.document()) else {
        return;
    };
    let listener =
        Closure::<dyn Fn(web_sys::KeyboardEvent)>::new(|event: web_sys::KeyboardEvent| {
            if event.key() == "Escape" && !event.repeat() {
                pressed();
            }
        });

    if document
        .add_event_listener_with_callback("keydown", listener.as_ref().unchecked_ref())
        .is_ok()
    {
        // lives as long as the page
        listener.forget();
    }
}
