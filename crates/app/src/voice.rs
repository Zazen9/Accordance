//! The joined voice channel's stage, after the React client's `VoiceGrid` and
//! `VoiceUserCard` and laid out as `docs/design/archsage-sapphire-voice-settings.png`: a
//! wide tile per screen share, then a tile per participant with their initials, a
//! "Speaking" line and state badges.

use crate::icons::{Icon, Svg};
use accordance_api::types::VoiceUserState;
use dioxus::prelude::*;
use std::collections::{BTreeMap, HashSet};

pub const IN_APP_SCREEN_PLAYBACK: bool = cfg!(any(
    target_arch = "wasm32",
    all(feature = "native", not(feature = "desktop"))
));

/// hues for initials backgrounds, picked by user id so a person keeps their colour
const HUES: [u16; 8] = [210, 260, 330, 20, 45, 150, 185, 290];

/// the hue of a user's initials, kept per user id
pub fn hue(user_id: i64) -> u16 {
    HUES[user_id.rem_euclid(HUES.len() as i64) as usize]
}

/// up to two initials from a display name
pub fn initials(name: &str) -> String {
    let mut words = name.split_whitespace();
    let first = words.next().and_then(|word| word.chars().next());
    let second = words.next_back().and_then(|word| word.chars().next());

    match (first, second) {
        (Some(a), Some(b)) => format!("{a}{b}").to_uppercase(),
        // one word: its first two letters, so "AccordanceUser1" is not just "A"
        (Some(_), None) => name
            .trim()
            .chars()
            .take(2)
            .collect::<String>()
            .to_uppercase(),
        _ => "?".into(),
    }
}

#[derive(Clone, PartialEq)]
pub struct Participant {
    pub user_id: i64,
    pub name: String,
    pub state: VoiceUserState,
    pub speaking: bool,
    pub own: bool,
    /// the channel's Commander: the others duck under their voice
    pub commander: bool,
    /// the member's profile photo and background, as links
    pub avatar_url: Option<String>,
    pub banner_url: Option<String>,
}

/// a member's display name and profile image links, for tiles and avatars
pub struct Profile {
    pub name: String,
    pub avatar_url: Option<String>,
    pub banner_url: Option<String>,
}

/// the participants of `users` in a stable order: you first, then by name
pub fn participants(
    users: &BTreeMap<i64, VoiceUserState>,
    speaking: &HashSet<i64>,
    own_id: i64,
    commander: Option<i64>,
    profile_of: impl Fn(i64) -> Profile,
) -> Vec<Participant> {
    let mut list: Vec<Participant> = users
        .iter()
        .map(|(&user_id, &state)| {
            let profile = profile_of(user_id);
            Participant {
                user_id,
                name: profile.name,
                state,
                speaking: speaking.contains(&user_id) && !state.mic_muted,
                own: user_id == own_id,
                commander: commander == Some(user_id),
                avatar_url: profile.avatar_url,
                banner_url: profile.banner_url,
            }
        })
        .collect();

    list.sort_by(|a, b| {
        b.own
            .cmp(&a.own)
            .then_with(|| a.name.to_lowercase().cmp(&b.name.to_lowercase()))
    });
    list
}

/// the most tile columns on the stage
const MAX_STAGE_COLUMNS: usize = 4;

/// how many columns the stage needs, so its tiles sit centred: one per participant,
/// or two per share tile with the participants stacked two high beside them, as in
/// `docs/design/archsage-sapphire-voice-settings.png`. Counted here rather than with
/// `repeat(auto-fit, ...)`, which Blitz (taffy 0.9) centres off by the width of the
/// empty columns it collapses
fn stage_columns(participants: usize, shares: usize) -> usize {
    let wanted = if shares == 0 {
        participants
    } else {
        shares * 2 + participants.div_ceil(2)
    };

    wanted.clamp(1, MAX_STAGE_COLUMNS)
}

/// whose voice this client ducks the others under now: the channel's Commander while
/// they speak, unmuted, and are not this client's own user (their own voice is not
/// played back to them, so ducking would only quiet the replies)
pub fn ducked_for(
    commander: Option<i64>,
    own_id: i64,
    speaking: &HashSet<i64>,
    users: &BTreeMap<i64, VoiceUserState>,
) -> Option<i64> {
    let commander = commander.filter(|&id| id != own_id)?;
    let unmuted = users.get(&commander).is_some_and(|state| !state.mic_muted);

    (unmuted && speaking.contains(&commander)).then_some(commander)
}

#[component]
pub fn VoiceGrid(
    participants: Vec<Participant>,
    volume_scope: String,
    voice: Signal<Option<std::rc::Rc<voice_engine::Voice>>>,
    /// this client may pick the Commander (`SET_COMMANDER`): every tile gets a crown
    can_command: bool,
    /// the wanted Commander after a crown click; `None` clears the role
    on_commander: EventHandler<Option<i64>>,
) -> Element {
    if participants.is_empty() {
        return rsx! {
            p { class: "secondary", "Waiting for the server to list participants…" }
        };
    }

    let sharing: Vec<Participant> = participants
        .iter()
        .filter(|participant| !IN_APP_SCREEN_PLAYBACK && participant.state.sharing_screen)
        .cloned()
        .collect();

    let columns = stage_columns(participants.len(), sharing.len());
    let class = if sharing.is_empty() {
        "stage participant-stage"
    } else {
        "stage"
    };

    rsx! {
        ul {
            class,
            aria_label: "Participants",
            style: "grid-template-columns: repeat({columns}, minmax(0, 250px))",
            for participant in sharing {
                ScreenShareTile { key: "share-{participant.user_id}", participant }
            }
            for participant in participants {
                VoiceUserCard { key: "{participant.user_id}", participant, can_command, on_commander, volume_scope: volume_scope.clone(), voice }
            }
        }
    }
}

#[component]
fn ScreenShareTile(participant: Participant) -> Element {
    let text = if participant.own {
        "You are sharing your screen. Others in the channel can see it.".to_owned()
    } else {
        format!(
            "{} is sharing their screen. Open it in the desktop video viewer for now.",
            participant.name
        )
    };

    rsx! {
        li { class: "tile share-tile",
            span { class: "tile-chip",
                Svg { icon: Icon::Monitor, size: 16 }
                "Screen sharing"
            }
            p { class: "secondary", "{text}" }
        }
    }
}

/// a member's profile photo, or their initials on a colour of their own; `size` is
/// "", "large" or "tiny"
#[component]
pub fn Avatar(user_id: i64, name: String, url: Option<String>, size: &'static str) -> Element {
    let class = if size.is_empty() {
        "avatar".to_string()
    } else {
        format!("avatar {size}")
    };
    match url {
        Some(url) => rsx! {
            img { class: "{class} photo", src: "{url}", alt: "", aria_hidden: "true" }
        },
        None => rsx! {
            span { class: "{class}", style: "--hue: {hue(user_id)}", aria_hidden: "true", "{initials(&name)}" }
        },
    }
}

/// the crown in a tile's top left corner. Everyone sees the Commander's in gold; only a
/// member who may pick the Commander sees the outlined crowns of the others, as buttons:
/// the Commander's clears the role, another's moves it there
#[component]
fn CommanderCrown(
    user_id: i64,
    name: String,
    commander: bool,
    can_command: bool,
    on_commander: EventHandler<Option<i64>>,
) -> Element {
    let class = if commander {
        "crown commander"
    } else {
        "crown"
    };

    if !can_command {
        return rsx! {
            if commander {
                span { class, title: "Commander", Svg { icon: Icon::Crown, size: 18 } }
            }
        };
    }

    let label = if commander {
        format!("Stop {name} being Commander")
    } else {
        format!("Make {name} Commander")
    };

    rsx! {
        button {
            class,
            title: "{label}",
            aria_label: "{label}",
            aria_pressed: commander,
            onclick: move |event: MouseEvent| {
                event.stop_propagation();
                on_commander.call(if commander { None } else { Some(user_id) });
            },
            Svg { icon: Icon::Crown, size: 18 }
        }
    }
}

#[component]
fn VoiceUserCard(
    participant: Participant,
    can_command: bool,
    on_commander: EventHandler<Option<i64>>,
    volume_scope: String,
    voice: Signal<Option<std::rc::Rc<voice_engine::Voice>>>,
) -> Element {
    let Participant {
        user_id,
        name,
        state,
        speaking,
        own,
        commander,
        avatar_url,
        banner_url,
    } = participant;
    // the member's profile background fills their tile, with their photo in the middle
    let class = match (speaking, banner_url.is_some()) {
        (true, true) => "tile speaking with-banner",
        (true, false) => "tile speaking",
        (false, true) => "tile with-banner",
        (false, false) => "tile",
    };
    let style = banner_url
        .map(|url| format!("--banner: url(\"{}\")", url.replace('"', "%22")))
        .unwrap_or_default();
    let mic_label = if state.server_muted {
        "Muted by a moderator"
    } else {
        "Muted"
    };

    rsx! {
        li {
            class: if own { class.to_owned() } else { format!("{class} with-member-volume") },
            style,
            aria_label: if speaking { "{name}, speaking" } else { "{name}" },
            onmousedown: {
                let name = name.clone();
                move |event: MouseEvent| {
                    if !own {
                        open_volume_menu(&event, user_id, &name);
                    }
                }
            },
            oncontextmenu: move |event| {
                if !own {
                    event.prevent_default();
                }
            },
            CommanderCrown { user_id, name: name.clone(), commander, can_command, on_commander }
            Avatar { user_id, name: name.clone(), url: avatar_url, size: "large" }
            span { class: "tile-name",
                span { class: "tile-name-text", title: "{name}", "{name}" }
                if own {
                    span { class: "secondary", "(you)" }
                }
            }
            span { class: "presence speaking-line", aria_hidden: "true",
                Svg { icon: Icon::Voice, size: 16 }
                "Speaking"
            }
            span { class: "tile-badges",
                if state.mic_muted && !state.sound_muted {
                    span {
                        class: if state.server_muted { "badge danger" } else { "badge" },
                        title: mic_label,
                        Svg { icon: Icon::MicOff, size: 14 }
                        "{mic_label}"
                    }
                }
                if state.sound_muted {
                    span { class: "badge",
                        Svg { icon: Icon::HeadphonesOff, size: 14 }
                        "Deafened"
                    }
                }
                if state.webcam_enabled {
                    span { class: "badge",
                        Svg { icon: Icon::Camera, size: 14 }
                        "Camera"
                    }
                }
            }
            if !own {
                CardVolume { user_id, name: name.clone(), scope: volume_scope, voice }
            }
        }
    }
}

/// whose volume menu is open, and where the right click was
#[derive(Clone, Debug, PartialEq)]
pub struct VolumeTarget {
    pub user_id: i64,
    pub name: String,
    pub x: f64,
    pub y: f64,
}

/// the open member volume menu, provided by the server view
#[derive(Clone, Copy)]
pub struct VolumeMenu(pub Signal<Option<VolumeTarget>>);

/// opens `user_id`'s volume menu on a right click (`onmousedown`). Blitz sends no
/// `contextmenu` event, so the secondary button is read from the press itself
pub fn open_volume_menu(event: &MouseEvent, user_id: i64, name: &str) {
    use dioxus::html::input_data::MouseButton;

    if event.trigger_button() != Some(MouseButton::Secondary) {
        return;
    }
    let Some(VolumeMenu(mut menu)) = try_consume_context::<VolumeMenu>() else {
        return;
    };
    let point = event.client_coordinates();

    menu.set(Some(VolumeTarget {
        user_id,
        name: name.to_owned(),
        x: point.x,
        y: point.y,
    }));
}

/// The right-click menu controls the same local 0–150% gain as the slider on the card.
#[component]
pub fn MemberVolumeMenu(
    target: VolumeTarget,
    scope: String,
    voice: Signal<Option<std::rc::Rc<voice_engine::Voice>>>,
    on_close: EventHandler<()>,
) -> Element {
    crate::escape::use_escape(on_close);
    let (percent, set_volume) = use_member_volume(scope, target.user_id, voice);
    let max = crate::prefs::max_member_volume();

    let name = target.name.clone();
    // the menu opens at the click, nudged left and up near the window's far edges
    let style = format!(
        "left: max(8px, min({}px, calc(100vw - 268px))); top: max(8px, min({}px, calc(100vh - 150px)));",
        target.x, target.y
    );

    rsx! {
        div {
            class: "menu-backdrop",
            onmousedown: move |_| on_close.call(()),
            oncontextmenu: move |event| event.prevent_default(),
        }
        div {
            class: "context-menu",
            role: "dialog",
            aria_label: "Volume for {name}",
            style,
            oncontextmenu: move |event| event.prevent_default(),
            div { class: "gate-labels",
                strong { class: "context-menu-title", title: "{name}", "{name}" }
                span { "{percent}%" }
            }
            MemberVolumeSlider { name: name.clone(), percent, on_change: set_volume }
            div { class: "gate-labels secondary",
                span { "0%" }
                span { "{max}%" }
            }
            div { class: "settings-actions",
                button {
                    class: "quiet",
                    disabled: percent == 100,
                    onclick: move |_| set_volume.call(100),
                    "Reset to 100%"
                }
            }
        }
    }
}

fn use_member_volume(
    scope: String,
    user_id: i64,
    voice: Signal<Option<std::rc::Rc<voice_engine::Voice>>>,
) -> (u16, EventHandler<u16>) {
    let mut preferences = use_context::<Signal<crate::prefs::Preferences>>();
    let max = crate::prefs::max_member_volume();
    let percent = preferences.read().member_volume(&scope, user_id);

    let set_volume = use_callback(move |percent: u16| {
        let percent = percent.min(max);
        if preferences.peek().member_volume(&scope, user_id) == percent {
            return;
        }
        let mut current = preferences.write();
        current.set_member_volume(&scope, user_id, percent);
        current.save();
        drop(current);

        if let Some(joined) = voice.peek().clone() {
            spawn(async move {
                joined
                    .set_member_volume(user_id, f32::from(percent) / 100.0)
                    .await;
            });
        }
    });

    (percent, set_volume)
}

#[component]
fn CardVolume(
    user_id: i64,
    name: String,
    scope: String,
    voice: Signal<Option<std::rc::Rc<voice_engine::Voice>>>,
) -> Element {
    let (percent, set_volume) = use_member_volume(scope, user_id, voice);
    let mut resume_volume = use_signal(|| 100);
    rsx! {
        div { class: "card-volume",
            button {
                class: "icon-button card-volume-mute",
                r#type: "button",
                aria_label: "Mute {name} for me",
                aria_pressed: percent == 0,
                title: if percent == 0 { "Restore listening volume" } else { "Mute for me" },
                onclick: move |_| {
                    if percent == 0 {
                        set_volume.call(resume_volume());
                    } else {
                        resume_volume.set(percent);
                        set_volume.call(0);
                    }
                },
                Svg { icon: if percent == 0 { Icon::SpeakerOff } else { Icon::Speaker }, size: 16 }
            }
            MemberVolumeSlider { name: name.clone(), percent, on_change: set_volume }
            span { class: "card-volume-percent", "{percent}%" }
        }
    }
}

#[component]
fn MemberVolumeSlider(name: String, percent: u16, on_change: EventHandler<u16>) -> Element {
    use dioxus::html::input_data::MouseButton;

    const STEP: u16 = 10;
    let max = crate::prefs::max_member_volume();
    let selected = (percent + STEP / 2) / STEP * STEP;

    rsx! {
        div {
            class: "gate-slider",
            role: "slider",
            tabindex: "0",
            aria_label: "Volume for {name}",
            aria_valuemin: "0",
            aria_valuemax: "{max}",
            aria_valuenow: "{percent}",
            aria_valuetext: "{percent} percent",
            onkeydown: move |event| {
                let value = match event.key() {
                    Key::ArrowLeft | Key::ArrowDown => percent.saturating_sub(STEP),
                    Key::ArrowRight | Key::ArrowUp => percent + STEP,
                    Key::Home => 0,
                    Key::End => max,
                    _ => return,
                };
                event.prevent_default();
                on_change.call(value);
            },
            for step in (0..=max).step_by(usize::from(STEP)) {
                span {
                    key: "{step}",
                    class: if step == selected { "gate-step selected" } else { "gate-step" },
                    "data-level": step > 0 && step <= percent,
                    onclick: move |_| on_change.call(step),
                    onmousemove: move |event| {
                        if event.held_buttons().contains(MouseButton::Primary) {
                            on_change.call(step);
                        }
                    },
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn others_duck_only_while_the_commander_speaks() {
        let muted = VoiceUserState {
            mic_muted: true,
            ..VoiceUserState::default()
        };
        let users = BTreeMap::from([
            (1, VoiceUserState::default()),
            (2, VoiceUserState::default()),
        ]);
        let talking = HashSet::from([2]);

        assert_eq!(ducked_for(Some(2), 1, &talking, &users), Some(2));
        // quiet, no Commander, or the Commander is this client
        assert_eq!(ducked_for(Some(2), 1, &HashSet::new(), &users), None);
        assert_eq!(ducked_for(None, 1, &talking, &users), None);
        assert_eq!(ducked_for(Some(2), 2, &talking, &users), None);
        // a muted Commander's level is not their voice
        let users = BTreeMap::from([(1, VoiceUserState::default()), (2, muted)]);
        assert_eq!(ducked_for(Some(2), 1, &talking, &users), None);
    }

    #[test]
    fn stage_columns_fit_the_tiles() {
        assert_eq!(stage_columns(1, 0), 1);
        assert_eq!(stage_columns(3, 0), 3);
        assert_eq!(stage_columns(9, 0), 4);
        // a share beside two participants stacked in one column, as in the design
        assert_eq!(stage_columns(2, 1), 3);
        assert_eq!(stage_columns(5, 1), 4);
        assert_eq!(stage_columns(0, 0), 1);
    }

    #[test]
    fn initials_from_one_or_more_words() {
        assert_eq!(initials("Ada Lovelace"), "AL");
        assert_eq!(initials("Grace Brewster Hopper"), "GH");
        assert_eq!(initials("accordanceUser1"), "AC");
        assert_eq!(initials("  "), "?");
    }

    #[test]
    fn you_first_then_by_name_and_muted_never_speaking() {
        let mut users = BTreeMap::new();
        let muted = VoiceUserState {
            mic_muted: true,
            ..VoiceUserState::default()
        };

        users.insert(1, VoiceUserState::default());
        users.insert(2, muted);
        users.insert(3, VoiceUserState::default());

        let speaking = HashSet::from([1, 2]);
        let names = |id| Profile {
            name: ["", "zed", "amy", "Bob"][id as usize].to_string(),
            avatar_url: None,
            banner_url: None,
        };
        let list = participants(&users, &speaking, 3, Some(1), names);
        let order: Vec<i64> = list.iter().map(|p| p.user_id).collect();

        assert_eq!(order, [3, 2, 1]);
        assert!(!list[1].speaking, "a muted user's dot stays out");
        assert!(list[2].speaking);
        assert!(list[2].commander && !list[0].commander && !list[1].commander);
    }
}

/// a watched screen share fills the window (Blitz; set by its stage, read by the layout)
#[derive(Clone, Copy)]
pub struct ShareFullscreen(pub Signal<bool>);

/// Keep video elements independent of the participant and speaking updates.
#[component]
pub fn ScreenShareStage(
    voice: Signal<Option<std::rc::Rc<voice_engine::Voice>>>,
    members: crate::settings::Members,
    stacked: bool,
) -> Element {
    #[cfg(target_arch = "wasm32")]
    {
        let mut screens = use_signal(Vec::<(i64, web_sys::MediaStream)>::new);
        use_future(move || async move {
            loop {
                let current = voice
                    .peek()
                    .as_ref()
                    .map_or_else(Vec::new, |voice| voice.screen_streams());
                if *screens.peek() != current {
                    screens.set(current);
                }
                crate::sleep(std::time::Duration::from_millis(100)).await;
            }
        });

        rsx! {
            for (user_id, stream) in screens().into_iter().take(if stacked { 2 } else { usize::MAX }) {
                ScreenShare {
                    key: "{stream.id()}",
                    stream,
                    user_id,
                    voice,
                    name: sharer_name(members, user_id),
                }
            }
        }
    }

    #[cfg(all(
        feature = "native",
        not(feature = "desktop"),
        not(target_arch = "wasm32")
    ))]
    rsx! {
        crate::blitz_screen_stage::ScreenStage { voice, members, stacked }
    }

    #[cfg(not(any(
        target_arch = "wasm32",
        all(
            feature = "native",
            not(feature = "desktop"),
            not(target_arch = "wasm32")
        )
    )))]
    {
        let _ = (voice, members, stacked);
        rsx! {}
    }
}

/// Display a decoded WebRTC track directly in the browser.
#[cfg(target_arch = "wasm32")]
#[component]
pub fn ScreenShare(
    stream: web_sys::MediaStream,
    user_id: i64,
    voice: Signal<Option<std::rc::Rc<voice_engine::Voice>>>,
    name: String,
) -> Element {
    use std::{cell::RefCell, rc::Rc};
    use wasm_bindgen::JsCast;
    use web_sys::{Element as DomElement, HtmlVideoElement};

    let player = use_hook(|| Rc::new(RefCell::new(None::<HtmlVideoElement>)));
    use_drop({
        let player = player.clone();
        move || {
            if let Some(player) = player.borrow_mut().take() {
                let _ = player.pause();
                player.set_src_object(None);
            }
        }
    });

    rsx! {
        figure { class: "screen-share",
            figcaption { class: "share-bar",
                span { class: "share-name", "{name}’s screen" }
                ShareMute { user_id, voice }
            }
            video {
                autoplay: true,
                muted: true,
                playsinline: true,
                controls: true,
                onmounted: move |event| {
                    if let Some(element) = event.downcast::<DomElement>()
                        && let Some(video) = element.dyn_ref::<HtmlVideoElement>()
                    {
                        if video.src_object().as_ref() != Some(&stream) {
                            video.set_src_object(Some(&stream));
                        }
                        *player.borrow_mut() = Some(video.clone());
                    }
                },
            }
        }
    }
}

#[cfg_attr(not(any(target_arch = "wasm32", feature = "native")), allow(dead_code))]
pub fn sharer_name(members: crate::settings::Members, user_id: i64) -> String {
    members
        .read()
        .get(&user_id)
        .map_or_else(|| format!("User {user_id}"), |member| member.name.clone())
}

/// mutes a share's sound for this client; shown only for a share that has some
#[component]
pub fn ShareMute(user_id: i64, voice: Signal<Option<std::rc::Rc<voice_engine::Voice>>>) -> Element {
    let mut watched = use_signal(|| user_id);
    // (whether the share has sound, whether it is muted)
    let mut sound = use_signal(|| (false, false));

    use_effect(use_reactive!(|user_id| watched.set(user_id)));
    use_future(move || async move {
        loop {
            let joined = voice.peek().clone();
            let id = *watched.peek();
            let current = match joined {
                Some(voice) => (
                    voice.shares_with_audio().await.contains(&id),
                    voice.share_muted(id),
                ),
                None => (false, false),
            };
            if *sound.peek() != current {
                sound.set(current);
            }
            crate::sleep(std::time::Duration::from_millis(250)).await;
        }
    });

    let (has_sound, muted) = sound();
    if !has_sound {
        return rsx! {};
    }
    rsx! {
        button {
            class: "icon-button",
            aria_label: if muted { "Unmute stream" } else { "Mute stream" },
            aria_pressed: muted,
            title: if muted { "Unmute stream" } else { "Mute stream" },
            onclick: move |event| {
                event.stop_propagation();
                sound.set((true, !muted));
                if let Some(joined) = voice() {
                    spawn(async move { joined.set_share_muted(user_id, !muted).await });
                }
            },
            Svg { icon: if muted { Icon::SpeakerOff } else { Icon::Speaker }, size: 18 }
        }
    }
}
