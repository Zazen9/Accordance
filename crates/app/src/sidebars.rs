//! One saved width for the docked sidebars. An overlay never takes space
//! away from the current chat or call.
use crate::{
    icons::{Icon, Svg},
    prefs::Preferences,
};
use dioxus::{html::input_data::MouseButton, prelude::*};

#[derive(Clone, Copy)]
struct WindowWidth(Signal<u32>);

#[cfg(all(feature = "native", not(target_arch = "wasm32")))]
mod native {
    use futures::task::AtomicWaker;
    use std::{
        sync::atomic::{AtomicU32, Ordering},
        task::Poll,
    };
    static WIDTH: AtomicU32 = AtomicU32::new(1280);
    static WAKE: AtomicWaker = AtomicWaker::new();

    pub fn resized(width: f64) {
        if WIDTH.swap(width.round() as u32, Ordering::Relaxed) != width.round() as u32 {
            WAKE.wake();
        }
    }

    pub async fn changed(previous: u32) -> u32 {
        std::future::poll_fn(|cx| {
            WAKE.register(cx.waker());
            let width = WIDTH.load(Ordering::Relaxed);
            if width == previous {
                Poll::Pending
            } else {
                Poll::Ready(width)
            }
        })
        .await
    }
}
#[cfg(all(feature = "native", not(target_arch = "wasm32")))]
pub use native::resized;

/// The app root owns a single window listener for the lifetime of the client.
/// Blitz does not re-evaluate CSS media queries on every window resize.
pub fn use_window_width() {
    let mut width = use_context_provider(|| WindowWidth(Signal::new(1280))).0;
    use_future(move || async move {
        #[cfg(all(feature = "native", not(target_arch = "wasm32")))]
        loop {
            let previous = *width.peek();
            let next = native::changed(previous).await;
            width.set(next);
        }
        #[cfg(any(not(feature = "native"), target_arch = "wasm32"))]
        {
            let mut events = document::eval(
                r#"
                let frame;
                function report() { frame = null; dioxus.send(window.innerWidth); }
                window.addEventListener("resize", () => { frame ??= requestAnimationFrame(report); });
                report();
            "#,
            );
            while let Ok(next) = events.recv::<u32>().await {
                if next != *width.peek() {
                    width.set(next);
                }
            }
        }
    });
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Side {
    Channels,
    Members,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Layout {
    Phone,
    Narrow,
    Medium,
    Wide,
}
impl Layout {
    fn for_width(width: u32) -> Self {
        match width {
            0..720 => Self::Phone,
            720..960 => Self::Narrow,
            960..1200 => Self::Medium,
            _ => Self::Wide,
        }
    }
    fn docked(self, side: Side, collapsed: bool) -> bool {
        match side {
            Side::Channels => self != Self::Phone,
            Side::Members => self == Self::Wide || (self == Self::Medium && !collapsed),
        }
    }
}

const MIN: u32 = 200;
fn limit(width: u32) -> u32 {
    let count = if width >= 960 { 2 } else { 1 };
    (width.saturating_sub(480) / count).clamp(MIN, 340)
}
fn fitted(width: u32, requested: Option<u32>) -> u32 {
    requested
        .unwrap_or_else(|| (width * 22 / 100).min(250))
        .clamp(MIN, limit(width))
}

#[derive(Clone, Copy)]
pub struct Sidebars {
    width: Signal<u32>,
    prefs: Signal<Preferences>,
    collapsed: Signal<bool>,
    drawer: Signal<Option<Side>>,
    drag: Signal<Option<(Side, f64, u32)>>,
    preview: Signal<Option<u32>>,
}

pub fn use_sidebars() -> Sidebars {
    let width = use_context::<WindowWidth>().0;
    let prefs = use_context::<Signal<Preferences>>();
    let mut bars = use_context_provider(|| Sidebars {
        width,
        prefs,
        collapsed: Signal::new(false),
        drawer: Signal::new(None),
        drag: Signal::new(None),
        preview: Signal::new(None),
    });
    let layout = use_memo(move || Layout::for_width(width()));
    use_effect(move || {
        layout();
        bars.close();
        bars.cancel();
    });
    bars
}

impl Sidebars {
    fn layout(self) -> Layout {
        Layout::for_width((self.width)())
    }
    pub(crate) fn docked(self, side: Side) -> bool {
        self.layout().docked(side, (self.collapsed)())
    }
    fn size(self) -> u32 {
        fitted(
            (self.width)(),
            (self.preview)().or(self.prefs.read().sidebar_width),
        )
    }
    pub fn class(self, settings: bool) -> &'static str {
        if settings {
            "workspace settings-open"
        } else if !self.docked(Side::Channels) {
            "workspace drawers"
        } else if !self.docked(Side::Members) {
            "workspace channels-only"
        } else {
            "workspace"
        }
    }
    pub fn style(self) -> String {
        format!("--sidebar-width: {}px;", self.size())
    }
    pub fn open(self, side: Side) -> bool {
        (self.drawer)() == Some(side)
    }
    pub fn close(&mut self) {
        self.drawer.set(None);
    }
    fn cancel(&mut self) {
        self.drag.set(None);
        self.preview.set(None);
    }
    fn save(&mut self, value: Option<u32>) {
        if self.prefs.peek().sidebar_width != value {
            self.prefs.write().sidebar_width = value;
            let saved = self.prefs.peek().clone();
            saved.save();
        }
    }
    fn begin(&mut self, side: Side, x: f64) {
        self.drag.set(Some((side, x, self.size())));
    }
    fn update(&mut self, x: f64) {
        if let Some((side, origin, start)) = *self.drag.peek() {
            let delta = if side == Side::Channels {
                x - origin
            } else {
                origin - x
            };
            let next = fitted(
                *self.width.peek(),
                Some((start as f64 + delta).round() as u32),
            );
            if *self.preview.peek() != Some(next) {
                self.preview.set(Some(next));
            }
        }
    }
    pub fn mouse_move(&mut self, event: &MouseEvent) {
        if self.drag.peek().is_none() {
            return;
        }
        if event.held_buttons().contains(MouseButton::Primary) {
            self.update(event.client_coordinates().x);
        } else {
            self.finish();
        }
    }
    pub fn finish(&mut self) {
        if self.drag.peek().is_none() {
            return;
        }
        let value = self.preview.take();
        self.drag.set(None);
        if value.is_some() {
            self.save(value);
        }
    }
}

#[component]
pub fn Toggle(side: Side) -> Element {
    let mut bars = use_context::<Sidebars>();
    let channels = side == Side::Channels;
    let layout = bars.layout();
    if (channels && layout != Layout::Phone) || (!channels && layout == Layout::Wide) {
        return rsx! {};
    }
    let expanded = bars.open(side) || bars.docked(side);
    let label = if channels {
        "Channels"
    } else {
        "Server members"
    };
    rsx! {
        button {
            class: "icon-button sidebar-toggle",
            aria_label: label,
            title: label,
            aria_controls: if channels { "server-channels" } else { "server-members" },
            aria_expanded: expanded,
            onclick: move |_| {
                if layout == Layout::Medium {
                    bars.collapsed.toggle();
                } else {
                    bars.drawer.set((!expanded).then_some(side));
                }
            },
            Svg { icon: if channels { Icon::Menu } else { Icon::Users } }
        }
    }
}

#[component]
pub fn Backdrop() -> Element {
    let mut bars = use_context::<Sidebars>();
    crate::escape::use_escape(EventHandler::new(move |_| bars.close()));
    rsx! {
        div { class: "drawer-backdrop", onclick: move |_| bars.close() }
    }
}

#[component]
pub fn Divider(side: Side) -> Element {
    let mut bars = use_context::<Sidebars>();
    if !bars.docked(side) {
        return rsx! {};
    }
    let left = side == Side::Channels;
    let max = limit((bars.width)());
    let size = bars.size();
    rsx! {
        div {
            class: if left { "sidebar-divider left" } else { "sidebar-divider right" },
            role: "separator",
            tabindex: "0",
            aria_orientation: "vertical",
            aria_label: if left { "Resize channel sidebar" } else { "Resize member sidebar" },
            aria_valuemin: "{MIN}",
            aria_valuemax: "{max}",
            aria_valuenow: "{size}",
            title: "Drag or use arrow keys to resize both sidebars. Double-click to reset.",
            onmousedown: move |e| {
                if e.trigger_button() == Some(MouseButton::Primary) {
                    e.prevent_default();
                    bars.begin(side, e.client_coordinates().x);
                }
            },
            ondoubleclick: move |_| bars.save(None),
            ontouchstart: move |e| {
                if let Some(point) = e.target_touches().first() {
                    bars.begin(side, point.client_coordinates().x);
                }
            },
            ontouchmove: move |e| {
                if let Some(point) = e.target_touches().first() {
                    bars.update(point.client_coordinates().x);
                }
            },
            ontouchend: move |_| bars.finish(),
            ontouchcancel: move |_| bars.cancel(),
            onkeydown: move |e| {
                let next = match e.key() {
                    Key::ArrowLeft | Key::ArrowRight => {
                        if (e.key() == Key::ArrowRight) == left {
                            (size + 10).min(max)
                        } else {
                            (size - 10).max(MIN)
                        }
                    }
                    Key::Home => MIN,
                    Key::End => max,
                    Key::Enter => {
                        bars.save(None);
                        return;
                    }
                    _ => return,
                };
                e.prevent_default();
                bars.save(Some(next));
            },
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn layouts_keep_chat_visible() {
        for width in 320..=2000 {
            let layout = Layout::for_width(width);
            assert_eq!(layout.docked(Side::Channels, false), width >= 720);
            assert_eq!(layout.docked(Side::Members, false), width >= 960);
            assert_eq!(layout.docked(Side::Members, true), width >= 1200);
            let count = u32::from(width >= 720) + u32::from(width >= 960);
            assert!(width - count * fitted(width, Some(u32::MAX)) >= width.min(480));
        }
    }
    #[test]
    fn a_small_window_does_not_replace_the_preferred_width() {
        assert_eq!(fitted(960, Some(310)), 240);
        assert_eq!(fitted(1440, Some(310)), 310);
        assert_eq!(fitted(1440, None), 250);
        assert_eq!(fitted(720, Some(10)), MIN);
    }
}
