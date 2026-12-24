//! Mounted only while the Audio page can safely test the selected input.
use dioxus::prelude::*;
use std::rc::Rc;
use voice_engine::preview::{Clip, Operation, Processing};

#[derive(Clone, Copy, PartialEq)]
enum Action {
    Record,
    Raw,
    Processed,
}

#[component]
pub fn MicTest(voice: Signal<Option<Rc<voice_engine::Voice>>>) -> Element {
    let preferences = use_context::<Signal<crate::prefs::Preferences>>();
    let mut clip = use_signal(|| None::<Rc<Clip>>);
    let mut running = use_signal(|| None::<Action>);
    let mut stop = use_signal(|| None::<Rc<dyn Fn()>>);
    let mut message = use_signal(|| None::<&'static str>);

    use_drop(move || {
        let cancel = stop.peek().clone();
        if let Some(cancel) = cancel {
            cancel();
        }
    });

    let mut start = move |action| {
        if running.peek().is_some() {
            return;
        }
        let call = voice.peek().clone();
        if call.as_ref().is_some_and(|call| !call.microphone_muted()) {
            message.set(Some("Mute your microphone before testing."));
            return;
        }
        let Some(job) = Operation::begin(call.as_deref()) else {
            message.set(Some("The previous test is closing. Try again in a moment."));
            return;
        };
        let (input, output, settings) = {
            let current = preferences.peek();
            (
                current.input_device.clone(),
                current.output_device.clone(),
                Processing {
                    microphone: current.microphone,
                    dynamics: current.microphone_dynamics,
                },
            )
        };
        message.set(None);
        if action == Action::Record {
            clip.set(None);
        }
        let original = clip.peek().clone();
        stop.set(Some(Rc::new(job.stopper())));
        running.set(Some(action));
        spawn(async move {
            let result = match (action, original) {
                (Action::Record, _) => job
                    .record(input)
                    .await
                    .map(|data| clip.set(Some(Rc::new(data)))),
                (_, None) => Err("Record a clip first."),
                (_, Some(original)) => {
                    let processing = (action == Action::Processed).then_some(settings);
                    job.play(output, &original, processing).await
                }
            };
            message.set(result.err());
            stop.set(None);
            running.set(None);
        });
    };

    let status = match running() {
        Some(Action::Record) => "Recording up to five seconds…",
        Some(Action::Raw) => "Playing original…",
        Some(Action::Processed) => "Playing with current settings…",
        None if clip.read().is_some() => {
            "Change settings and replay the same recording. Closing Audio deletes it."
        }
        None => "Record up to five seconds locally. Nothing is uploaded or saved to disk.",
    };
    rsx! {
        p { class: "secondary card-body", role: "status", "{status}" }
        if let Some(error) = message() {
            p { class: "card-body", role: "alert", "{error}" }
        }
        div { class: "card-body settings-actions",
            if running().is_some() {
                button { class: "quiet", onclick: move |_| {
                    let cancel = stop.peek().clone();
                    if let Some(cancel) = cancel { cancel(); }
                }, "Stop" }
            } else {
                button { class: "quiet", onclick: move |_| start(Action::Record),
                    if clip.read().is_some() { "Record again" } else { "Record" }
                }
                if clip.read().is_some() {
                    button { class: "quiet", onclick: move |_| start(Action::Raw), "Play original" }
                    button { class: "quiet", onclick: move |_| start(Action::Processed), "Play processed" }
                    button { class: "quiet", onclick: move |_| { clip.set(None); message.set(None); }, "Delete recording" }
                }
            }
        }
        p { class: "secondary card-body",
            "Preview noise cancellation, both gates and dynamics. Echo cancellation and automatic gain depend on live capture and aren’t simulated."
        }
    }
}
