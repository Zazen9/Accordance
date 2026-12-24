//! Window-wide hold-to-talk. Only the selected key reaches the call. Keep
//! local track changes independent of outstanding signaling requests.
use accordance_api::{Session, types::VoiceStateUpdate};
use dioxus::prelude::*;
use futures::task::AtomicWaker;
use serde::{Deserialize, Serialize};
use std::{
    future::poll_fn,
    rc::{Rc, Weak},
    sync::atomic::{AtomicU8, Ordering::SeqCst},
    task::Poll,
};
use voice_engine::Voice;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[repr(u8)]
pub enum Binding {
    #[default]
    Off = 0,
    F8 = 8,
    F9 = 9,
}

impl Binding {
    pub fn hint(self) -> &'static str {
        match self {
            Self::Off => "Off",
            Self::F8 => "Hold F8 to talk",
            Self::F9 => "Hold F9 to talk",
        }
    }
}

const DOWN: u8 = 128;
static KEY: AtomicU8 = AtomicU8::new(0);
static WAKE: AtomicWaker = AtomicWaker::new();

fn transition(state: u8, key: Binding, pressed: bool, repeat: bool, preview: bool) -> u8 {
    if key == Binding::Off || state & !DOWN != key as u8 {
        return state;
    }
    if !pressed {
        return state & !DOWN;
    }
    if repeat || preview {
        return state;
    }
    state | DOWN
}

pub fn input(key: Binding, pressed: bool, repeat: bool) {
    if KEY
        .try_update(SeqCst, SeqCst, |state| {
            let next = transition(state, key, pressed, repeat, voice_engine::preview::active());
            (next != state).then_some(next)
        })
        .is_ok()
    {
        WAKE.wake();
    }
}

pub fn release() {
    if KEY.fetch_and(!DOWN, SeqCst) & DOWN != 0 {
        WAKE.wake();
    }
}

fn arm(binding: Binding) {
    KEY.store(binding as u8, SeqCst);
    WAKE.wake();
}

pub fn leave(call: &Voice) {
    arm(Binding::Off);
    let _ = call.set_local_mic_muted(true);
}

pub fn use_talk(
    session: Session,
    voice: Signal<Option<Rc<Voice>>>,
    binding: Binding,
    allowed: bool,
    mut error: Signal<Option<String>>,
) -> bool {
    let mut talking = use_signal(|| false);
    let mut pending = use_signal(|| None::<(Weak<Voice>, bool)>);
    let mut sending = use_signal(|| false);
    use_effect(use_reactive(
        (&binding, &allowed),
        move |(binding, allowed)| {
            arm(if allowed { binding } else { Binding::Off });
        },
    ));
    use_drop(move || {
        arm(Binding::Off);
        let call = voice.peek().clone();
        if let Some(call) = call {
            let _ = call.set_local_mic_muted(true);
        }
    });
    use_future(move || {
        let session = session.clone();
        async move {
            loop {
                let open = poll_fn(|cx| {
                    WAKE.register(cx.waker());
                    let open = KEY.load(SeqCst) & DOWN != 0;
                    if open == *talking.peek() {
                        Poll::Pending
                    } else {
                        Poll::Ready(open)
                    }
                })
                .await;
                let call = voice.peek().clone();
                let Some(call) = call else {
                    talking.set(false);
                    arm(Binding::Off);
                    continue;
                };
                if call.set_local_mic_muted(!open).is_err() {
                    release();
                    continue;
                }
                talking.set(open);
                // One request at a time. If more changes arrive, only send
                // the latest state after the current request completes.
                pending.set(Some((Rc::downgrade(&call), open)));
                if *sending.peek() {
                    continue;
                }
                sending.set(true);
                let session = session.clone();
                spawn(async move {
                    loop {
                        let Some((owner, current)) = pending.take() else {
                            break;
                        };
                        let is_current = || {
                            voice
                                .peek()
                                .as_ref()
                                .is_some_and(|v| owner.ptr_eq(&Rc::downgrade(v)))
                        };
                        if !is_current() {
                            continue;
                        }
                        let result = session
                            .update_voice_state(VoiceStateUpdate {
                                mic_muted: Some(!current),
                                ..Default::default()
                            })
                            .await;
                        if let Err(reason) = result
                            && is_current()
                        {
                            release();
                            error.set(Some(reason.to_string()));
                        }
                    }
                    sending.set(false);
                });
            }
        }
    });
    talking()
}

pub fn use_listeners() {
    #[cfg(target_arch = "wasm32")]
    use_hook(listen);
    #[cfg(all(
        feature = "desktop",
        not(feature = "native"),
        not(target_arch = "wasm32")
    ))]
    use_future(|| async {
        let mut listener = document::eval(
            r#"
            for (const type of ['keydown', 'keyup']) {
                window.addEventListener(type, e => {
                    if (e.isTrusted && !e.repeat && ['F8', 'F9'].includes(e.key))
                        dioxus.send((type === 'keydown' ? 1 : -1) * Number(e.key.slice(1)));
                }, true);
            }
            for (const type of ['blur', 'pagehide', 'visibilitychange'])
                window.addEventListener(type, () => dioxus.send(0));
        "#,
        );
        while let Ok(code) = listener.recv::<i32>().await {
            match code.unsigned_abs() {
                8 => input(Binding::F8, code > 0, false),
                9 => input(Binding::F9, code > 0, false),
                _ => release(),
            }
        }
        release();
    });
}

#[cfg(target_arch = "wasm32")]
fn listen() {
    use wasm_bindgen::{JsCast, closure::Closure};
    let Some(window) = web_sys::window() else {
        return;
    };
    // Install every release path before accepting the first keydown.
    for name in ["blur", "pagehide", "visibilitychange", "keyup", "keydown"] {
        let callback = Closure::<dyn Fn(web_sys::Event)>::new(move |event: web_sys::Event| {
            let Some(key) = event.dyn_ref::<web_sys::KeyboardEvent>() else {
                release();
                return;
            };
            if !key.is_trusted() {
                return;
            }
            let binding = match key.key().as_str() {
                "F8" => Binding::F8,
                "F9" => Binding::F9,
                _ => return,
            };
            if KEY.load(SeqCst) & !DOWN == binding as u8 {
                key.prevent_default();
            }
            input(binding, name == "keydown", key.repeat());
        });
        if window
            .add_event_listener_with_callback_and_bool(
                name,
                callback.as_ref().unchecked_ref(),
                name.starts_with("key"),
            )
            .is_err()
        {
            return;
        }
        callback.forget();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn only_bound_fresh_presses_can_open() {
        let key = Binding::F8;
        for (state, pressed, repeat, preview, expected) in [
            (0, true, false, false, 0),
            (9, true, false, false, 9),
            (8, true, true, false, 8),
            (8, true, false, true, 8),
            (8, true, false, false, 8 | DOWN),
            (8 | DOWN, true, true, false, 8 | DOWN),
            (8 | DOWN, false, false, true, 8),
            (9 | DOWN, false, false, false, 9 | DOWN),
        ] {
            assert_eq!(transition(state, key, pressed, repeat, preview), expected);
        }
    }
}

#[cfg(all(test, not(target_arch = "wasm32")))]
mod live;
