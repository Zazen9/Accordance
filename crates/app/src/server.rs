//! A signed-in server as the Archsage Sapphire workspace (`docs/design`): a sidebar with
//! text and voice channels and a voice dock, a main pane for chat and calls, and
//! a right sidebar for server members.

use crate::{
    Connection,
    call_cues::{Cue, Player as CallCuePlayer},
    icons::{Icon, Svg},
    notifications::{self, AlertKind, ChatIndicator, Conversation, MuteChat},
    prefs::ScreenShareSettings,
    push_to_talk::{self, Binding},
    sleep,
};
use accordance_api::{
    CloseInfo,
    types::{
        Category, Channel, ChannelType, DELETED_USER_NAME, DirectMessage, MemberActivity,
        MemberStatus, Message, OWNER_ROLE_ID, PresenceMode, PublicUser, StreamKind, UserDeleted,
        UserLeftVoice, UserVoiceState, VoiceRing, VoiceStateUpdate, VoiceUserState,
    },
};
use dioxus::prelude::*;
use futures::{StreamExt, future::ready};
use std::{
    cell::Cell,
    collections::{BTreeMap, HashMap, HashSet, VecDeque},
    rc::Rc,
    sync::Arc,
    time::Duration,
};
use voice_engine::{
    AudioDevice, AudioInput, AudioOutput, RecoveryNotice, RecoveryProblem, SCREEN_SHARE_CODEC,
    SCREEN_SHARE_SUPPORTED, VideoEncoder, VideoInput, VideoSendOptions, Voice, VoiceOptions,
    audio_devices,
};

/// level above which a user shows as speaking: -50 dBFS. 0.02 (-34 dBFS) missed normal
/// speech from a laptop microphone at a low input volume; the React client is more
/// sensitive still. WebRTC's noise suppression keeps the floor of a quiet room below this
const SPEAKING_LEVEL: f32 = 0.003;
/// readings a user stays lit after dropping below the level, so the dot does not flicker
/// between syllables
const SPEAKING_HOLD: u8 = 8;
/// level readings between diagnostics lines on the console (5 s)
const DIAGNOSTICS_EVERY: u32 = 167;
const LEVEL_POLL: Duration = Duration::from_millis(30);
/// level readings between checks that a screen share's capture still runs (500 ms)
const SHARE_CHECK_EVERY: u32 = 17;

#[derive(Clone, Copy, PartialEq, Eq)]
enum ShareControl {
    Idle,
    Starting,
    Sharing,
    Stopping,
    Retry,
}

impl ShareControl {
    fn busy(self) -> bool {
        matches!(self, Self::Starting | Self::Stopping)
    }

    fn label(self) -> &'static str {
        match self {
            Self::Idle => "Share screen",
            Self::Starting => "Starting screen share",
            Self::Sharing => "Stop sharing",
            Self::Stopping => "Stopping screen share",
            Self::Retry => "Retry stopping share",
        }
    }
}

/// what the main pane shows
#[derive(Clone, Copy, PartialEq, Debug)]
enum View {
    Text(i64),
    DirectMessage(i64, i64),
    Voice,
    Settings(crate::settings::SettingsPage),
}

impl View {
    fn chat_id(self) -> Option<i64> {
        match self {
            Self::Text(id) | Self::DirectMessage(id, _) => Some(id),
            Self::Voice | Self::Settings(_) => None,
        }
    }
}

/// an open dialog
#[derive(Clone, Copy, PartialEq, Debug)]
enum Dialog {
    Share,
    Devices,
    ShareDiagnostics,
    Soundboard,
    RingMember,
    Profile,
}

/// who is in each voice channel, keyed by channel id then user id
type Presence = BTreeMap<i64, BTreeMap<i64, VoiceUserState>>;

fn initial_presence(connection: &Connection) -> Presence {
    connection
        .server
        .voice_map
        .iter()
        .filter_map(|(channel, state)| {
            let users = state
                .users
                .iter()
                .filter_map(|(user, state)| Some((user.parse().ok()?, *state)))
                .collect();

            Some((channel.parse().ok()?, users))
        })
        .collect()
}

/// each voice channel's Commander, keyed by channel id
fn initial_commanders(connection: &Connection) -> BTreeMap<i64, i64> {
    connection
        .server
        .voice_map
        .iter()
        .filter_map(|(channel, state)| Some((channel.parse().ok()?, state.commander_id?)))
        .collect()
}

/// tries a voice join gets in all when it fails for a transient reason
const JOIN_ATTEMPTS: u32 = 3;

/// the voice session to put back after a reconnect: the channel, and the mute, deafen
/// and test tone choices as they were when the connection dropped
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct VoiceResume {
    pub channel_id: i64,
    pub mic_muted: bool,
    pub sound_muted: bool,
    pub restore_mic: Option<bool>,
    pub test_tone: bool,
}

/// what a join starts with
#[derive(Clone, Copy, Default)]
struct JoinState {
    mic_muted: bool,
    sound_muted: bool,
}

#[derive(Default)]
struct SoundboardCache {
    clips: VecDeque<(String, Arc<[i16]>)>,
}

impl SoundboardCache {
    async fn get_or_fetch<E>(
        &mut self,
        id: String,
        fetch: impl Future<Output = Result<Vec<i16>, E>>,
    ) -> Result<Arc<[i16]>, E> {
        if let Some(index) = self.clips.iter().position(|(key, _)| key == &id) {
            let entry = self
                .clips
                .remove(index)
                .expect("clip index came from the cache");
            let samples = Arc::clone(&entry.1);
            self.clips.push_front(entry);
            return Ok(samples);
        }
        let samples = Arc::from(fetch.await?);
        self.clips.push_front((id, Arc::clone(&samples)));
        self.clips.truncate(4);
        Ok(samples)
    }
}

#[cfg(test)]
#[tokio::test]
async fn soundboard_cache_reuses_clips_and_evicts_old_revisions() {
    let mut cache = SoundboardCache::default();
    let requests = Cell::new(0);
    let requests = &requests;
    let fetch = |sample| async move {
        requests.set(requests.get() + 1);
        Ok::<_, ()>(vec![sample])
    };
    assert_eq!(
        &*cache.get_or_fetch("first".into(), fetch(1)).await.unwrap(),
        &[1]
    );
    assert_eq!(
        &*cache.get_or_fetch("first".into(), fetch(2)).await.unwrap(),
        &[1]
    );
    assert_eq!(requests.get(), 1);
    for index in 0..4 {
        cache
            .get_or_fetch(index.to_string(), fetch(index))
            .await
            .unwrap();
    }
    assert_eq!(
        &*cache.get_or_fetch("first".into(), fetch(3)).await.unwrap(),
        &[3]
    );
    assert_eq!(requests.get(), 6);
}

enum PresenceEvent {
    State {
        event: UserVoiceState,
        joining: bool,
    },
    Left(UserLeftVoice),
}

fn apply_presence_event(
    presence: &mut Presence,
    event: PresenceEvent,
    local_channel: Option<i64>,
    own_id: i64,
) -> Option<Cue> {
    match event {
        PresenceEvent::State { event, joining } => {
            let mut cue = None;
            // A state in a different channel also covers moves between rooms.
            for (channel, users) in presence.iter_mut() {
                if *channel != event.channel_id
                    && users.remove(&event.user_id).is_some()
                    && Some(*channel) == local_channel
                {
                    cue = Some(Cue::MemberLeave);
                }
            }
            let previous = presence
                .entry(event.channel_id)
                .or_default()
                .insert(event.user_id, event.state);
            if joining && previous.is_none() && Some(event.channel_id) == local_channel {
                cue = Some(Cue::MemberJoin);
            }
            if event.user_id == own_id { None } else { cue }
        }
        PresenceEvent::Left(event) => {
            let removed = presence
                .get_mut(&event.channel_id)
                .and_then(|users| users.remove(&event.user_id))
                .is_some();
            (removed && Some(event.channel_id) == local_channel && event.user_id != own_id)
                .then_some(Cue::MemberLeave)
        }
    }
}

#[cfg(test)]
#[test]
fn presence_cues_only_for_other_members_entering_or_leaving_the_current_call() {
    let state = |user_id, channel_id, joining| PresenceEvent::State {
        event: UserVoiceState {
            channel_id,
            user_id,
            state: VoiceUserState::default(),
        },
        joining,
    };
    let left = |user_id, channel_id| {
        PresenceEvent::Left(UserLeftVoice {
            channel_id,
            user_id,
        })
    };
    let mut presence = Presence::new();
    let channel = Some(10);

    assert!(apply_presence_event(&mut presence, state(1, 10, true), channel, 1).is_none());
    assert!(apply_presence_event(&mut presence, state(2, 11, true), channel, 1).is_none());
    assert!(matches!(
        apply_presence_event(&mut presence, state(2, 10, true), channel, 1),
        Some(Cue::MemberJoin)
    ));
    assert!(apply_presence_event(&mut presence, state(2, 10, true), channel, 1).is_none());
    assert!(apply_presence_event(&mut presence, state(2, 10, false), channel, 1).is_none());
    assert!(matches!(
        apply_presence_event(&mut presence, state(2, 11, true), channel, 1),
        Some(Cue::MemberLeave)
    ));
    assert!(apply_presence_event(&mut presence, left(2, 10), channel, 1).is_none());
    assert!(apply_presence_event(&mut presence, left(2, 11), channel, 1).is_none());
    assert!(apply_presence_event(&mut presence, left(1, 10), channel, 1).is_none());
    assert!(matches!(
        apply_presence_event(&mut presence, state(3, 10, true), channel, 1),
        Some(Cue::MemberJoin)
    ));
    assert!(matches!(
        apply_presence_event(&mut presence, left(3, 10), channel, 1),
        Some(Cue::MemberLeave)
    ));
    assert!(apply_presence_event(&mut presence, left(3, 10), channel, 1).is_none());
}

fn recovery_message(notice: RecoveryNotice, name: impl Fn(i64) -> String) -> String {
    let Some((user, kind)) = notice.stream else {
        return "Couldn’t check which streams are available in this call.".into();
    };
    let member = name(user);
    let stream = match kind {
        StreamKind::Audio => "voice",
        StreamKind::Video => "camera",
        StreamKind::Screen => "screen share",
        StreamKind::ScreenAudio => "share audio",
        _ => "stream",
    };
    match notice.problem {
        RecoveryProblem::Unavailable => format!("Couldn’t restore {member}’s {stream}."),
        RecoveryProblem::UnsupportedCodec => {
            format!("This device doesn’t support the codec for {member}’s {stream}.")
        }
        RecoveryProblem::Negotiation => {
            format!("Couldn’t connect to {member}’s {stream}. Rejoining the call may help.")
        }
    }
}

#[component]
pub fn ServerView(
    connection: Connection,
    /// rejoin this voice channel on mount (after a reconnect)
    resume: Option<VoiceResume>,
    on_disconnected: EventHandler<(CloseInfo, Option<VoiceResume>)>,
    /// forget the saved sign-in and return to the sign-in card
    on_sign_out: EventHandler<()>,
    /// open, add or remove a saved server
    on_server: EventHandler<crate::server_picker::ServerAction>,
    /// the server's name, as learned from it
    on_name: EventHandler<String>,
) -> Element {
    let mut server_menu = use_signal(|| false);
    let mut claimed = use_signal(|| None::<(Connection, Connection)>);
    let claim_pending = use_signal(|| false);
    let connection = claimed()
        .filter(|(original, _)| *original == connection)
        .map_or(connection, |(_, updated)| updated);
    let mut presence = use_signal(|| initial_presence(&connection));
    let mut commanders = use_signal(|| initial_commanders(&connection));
    let call_cues = use_hook(Rc::<CallCuePlayer>::default);
    let mut voice = use_signal(|| None::<Rc<Voice>>);
    let mut binding = use_signal(|| Binding::Off);
    let mut recovery = use_signal(|| None::<RecoveryNotice>);
    let mut current_channel = use_signal(|| None::<i64>);
    let mut incoming_ring = use_signal(|| None::<VoiceRing>);
    let mut voice_attempt = use_signal(|| 0_u64);
    let mut speaking = use_signal(HashSet::<i64>::new);
    let mut mic_clipping = use_signal(|| false);
    let mut busy = use_signal(|| false);
    let mut error = use_signal(|| None::<String>);
    let mut test_tone = use_signal(|| false);
    // the mic state to put back on undeafen when deafening muted it, as the React client does
    let mut restore_mic = use_signal(|| None::<bool>);
    // `None` is the system default; used from the next join and kept between runs
    use_future({
        let session = connection.session.clone();
        let call_cues = call_cues.clone();
        move || {
            let session = session.clone();
            let call_cues = call_cues.clone();
            async move {
                let Ok(mut events) = session.on_voice_ring() else {
                    return;
                };
                while let Some(event) = events.next_as::<VoiceRing>().await {
                    let Ok(ring) = event else {
                        continue;
                    };
                    if *current_channel.peek() == Some(ring.channel_id)
                        || voice.peek().as_ref().is_some_and(|call| call.is_deafened())
                    {
                        continue;
                    }
                    incoming_ring.set(Some(ring));
                    for pulse in 0..6 {
                        if incoming_ring.peek().is_none() {
                            break;
                        }
                        if *current_channel.peek() == Some(ring.channel_id)
                            || voice.peek().as_ref().is_some_and(|call| call.is_deafened())
                        {
                            break;
                        }
                        if pulse < 4 {
                            call_cues.play(Cue::Ring);
                        }
                        sleep(Duration::from_secs(4)).await;
                    }
                    if incoming_ring.peek().is_some() {
                        incoming_ring.set(None);
                    }
                }
            }
        }
    });
    let mut preferences = use_context::<Signal<crate::prefs::Preferences>>();
    let mut devices = use_resource(audio_devices);
    let first_text = {
        let mut text: Vec<_> = connection.server.text_channels().collect();

        text.sort_by_key(|channel| channel.position);
        text.first().map(|channel| channel.id)
    };
    let mut view = use_signal(move || first_text.map_or(View::Voice, View::Text));
    let active_chat = use_memo(move || view().chat_id());
    let (mut unread, window_focused) = notifications::use_unread_counts(
        connection.session.clone(),
        &connection.server.read_states,
        active_chat,
    );
    let notification_scope = notifications::scope(&connection);
    let mut show_members = use_signal(|| false);
    let member_activity = use_hook(|| Rc::new(Cell::new(false)));
    let mut members = use_signal(|| {
        connection
            .server
            .users
            .iter()
            .cloned()
            .map(|member| (member.id, member))
            .collect::<BTreeMap<_, _>>()
    });
    // channels and categories, kept live from the server's events so the sidebar follows
    // what admins change (the Channels settings page, or another member's client)
    let mut channels = use_signal(|| {
        connection
            .server
            .channels
            .iter()
            .cloned()
            .map(|channel| (channel.id, channel))
            .collect::<BTreeMap<_, _>>()
    });
    let mut categories = use_signal(|| {
        connection
            .server
            .categories
            .iter()
            .cloned()
            .map(|category| (category.id, category))
            .collect::<BTreeMap<_, _>>()
    });
    let mut conversations = use_signal(|| {
        connection
            .server
            .direct_messages
            .iter()
            .cloned()
            .map(|conversation| (conversation.channel_id, conversation))
            .collect::<BTreeMap<_, _>>()
    });
    let dms_enabled = connection.server.public_settings.direct_messages_enabled == Some(true);
    let mut dialog = use_signal(|| None::<Dialog>);
    let mut share = use_signal(|| ShareControl::Idle);
    let mut share_task = use_signal(|| None::<dioxus::core::Task>);
    let mut voice_chat_open = use_signal(|| false);
    let mut branding_open = use_signal(|| false);
    let mut volume_menu = use_context_provider(|| crate::voice::VolumeMenu(Signal::new(None))).0;
    let branding = crate::brand::use_branding(
        connection.session.clone(),
        connection.server.server_name.clone(),
        connection
            .server
            .public_settings
            .storage_upload_max_file_size,
    );
    use_effect(move || on_name.call(branding.read().name.clone()));

    let attachment_limit = branding.read().attachment_limit;
    let own_id = connection.server.own_user_id;
    let can_claim = connection.server.can_claim_ownership
        && !members
            .read()
            .values()
            .any(|member| member.id != 1 && member.role_ids.contains(&OWNER_ROLE_ID));
    let session = connection.session.clone();

    use_future({
        let session = session.clone();
        move || {
            let session = session.clone();
            async move {
                let (Ok(created), Ok(updated)) =
                    (session.on_member_created(), session.on_member_updated())
                else {
                    return;
                };
                let mut changes = futures::stream::select(created, updated)
                    .map(|value| (false, value))
                    .boxed_local();
                if let Ok(deleted) = session.on_member_deleted() {
                    changes = futures::stream::select(changes, deleted.map(|value| (true, value)))
                        .boxed_local();
                }
                let mut removed_members = HashSet::new();
                while let Some((deleted, result)) = changes.next().await {
                    let Ok(value) = result else { continue };
                    if deleted {
                        let Ok(event) = serde_json::from_value::<UserDeleted>(value) else {
                            continue;
                        };
                        let id = event.user_id;
                        removed_members.insert(id);
                        if event.is_wipe {
                            members.write().remove(&id);
                            conversations.write().retain(|_, dm| dm.user_id != id);
                            if matches!(view(), View::DirectMessage(_, peer) if peer == id) {
                                view.set(first_text.map_or(View::Voice, View::Text));
                            }
                        } else if let Some(member) = members.write().get_mut(&id) {
                            // Older servers can still keep the deleted account's messages.
                            member.name = DELETED_USER_NAME.into();
                            member.avatar = None;
                            member.role_ids.clear();
                        }
                    } else if let Ok(member) = serde_json::from_value::<PublicUser>(value)
                        && !removed_members.contains(&member.id)
                    {
                        members.write().insert(member.id, member);
                    }
                }
            }
        }
    });
    use_future({
        let session = session.clone();
        move || {
            let session = session.clone();
            async move {
                let streams = ["Create", "Update", "Delete"].map(|what| {
                    session
                        .on_channel_change(what)
                        .map(|stream| stream.map(move |value| (what, value)))
                });
                let [Ok(created), Ok(updated), Ok(deleted)] = streams else {
                    return;
                };
                let mut events = futures::stream::select_all([
                    created.boxed_local(),
                    updated.boxed_local(),
                    deleted.boxed_local(),
                ]);
                while let Some((what, result)) = events.next().await {
                    let Ok(value) = result else { continue };
                    if what == "Delete" {
                        if let Some(id) = value.as_i64() {
                            channels.write().remove(&id);
                            unread.write().remove(&id);
                        }
                    } else if let Ok(channel) = serde_json::from_value::<Channel>(value) {
                        channels.write().insert(channel.id, channel);
                    }
                }
            }
        }
    });
    use_future({
        let session = session.clone();
        move || {
            let session = session.clone();
            async move {
                let streams = ["Create", "Update", "Delete"].map(|what| {
                    session
                        .on_category_change(what)
                        .map(|stream| stream.map(move |value| (what, value)))
                });
                let [Ok(created), Ok(updated), Ok(deleted)] = streams else {
                    return;
                };
                let mut events = futures::stream::select_all([
                    created.boxed_local(),
                    updated.boxed_local(),
                    deleted.boxed_local(),
                ]);
                while let Some((what, result)) = events.next().await {
                    let Ok(value) = result else { continue };
                    if what == "Delete" {
                        if let Some(id) = value.as_i64() {
                            categories.write().remove(&id);
                        }
                    } else if let Ok(category) = serde_json::from_value::<Category>(value) {
                        categories.write().insert(category.id, category);
                    }
                }
            }
        }
    });
    use_future({
        let session = session.clone();
        let notification_scope = notification_scope.clone();
        move || {
            let session = session.clone();
            let notification_scope = notification_scope.clone();
            async move {
                let Ok(messages) = session.on_new_message() else {
                    return;
                };
                let mut events = messages.map(|value| (false, value)).boxed_local();
                if dms_enabled && let Ok(updates) = session.on_direct_message() {
                    events = futures::stream::select(events, updates.map(|value| (true, value)))
                        .boxed_local();
                }
                let mut alerts = notifications::ChatAlerts::default();
                // Separate subscriptions can deliver the first DM before its conversation.
                let mut pending = BTreeMap::<i64, i64>::new();
                while let Some((is_update, result)) = events.next().await {
                    let Ok(value) = result else { continue };
                    if is_update {
                        let Ok(mut dm) = serde_json::from_value::<DirectMessage>(value) else {
                            continue;
                        };
                        if let Some(received_at) = pending.remove(&dm.channel_id) {
                            dm.last_message_at = dm.last_message_at.max(received_at);
                            alerts.show(
                                preferences,
                                &notification_scope,
                                Conversation::DirectMessage(dm.user_id),
                                AlertKind::DirectMessage,
                            );
                        }
                        if let Some(previous) = conversations.peek().get(&dm.channel_id) {
                            dm.last_message_at = dm.last_message_at.max(previous.last_message_at);
                        }
                        conversations.write().insert(dm.channel_id, dm);
                        continue;
                    }

                    let Ok(message) = serde_json::from_value::<Message>(value) else {
                        continue;
                    };
                    if message.parent_message_id.is_some() {
                        continue;
                    }
                    let id = message.channel_id;
                    let incoming = message.user_id != own_id;
                    let dm_user = conversations.peek().get(&id).map(|dm| dm.user_id);
                    let channel_is_dm = channels.peek().get(&id).map(|channel| channel.is_dm);
                    if incoming && (dms_enabled || channel_is_dm != Some(true)) {
                        let mut counts = unread.write();
                        let count = counts.entry(id).or_default();
                        *count = count.saturating_add(1);
                    }
                    if incoming
                        && dm_user.is_none()
                        && channel_is_dm == Some(false)
                        && crate::mentions::mentions_user(&message.content, own_id)
                    {
                        alerts.show(
                            preferences,
                            &notification_scope,
                            Conversation::Channel(id),
                            AlertKind::Mention,
                        );
                    }
                    if !dms_enabled {
                        continue;
                    }
                    if let Some(user_id) = dm_user {
                        if let Some(dm) = conversations.write().get_mut(&id) {
                            dm.last_message_at = dm.last_message_at.max(message.created_at);
                        }
                        if incoming {
                            alerts.show(
                                preferences,
                                &notification_scope,
                                Conversation::DirectMessage(user_id),
                                AlertKind::DirectMessage,
                            );
                        }
                    } else if incoming && channel_is_dm != Some(false) {
                        if pending.len() >= 32 && !pending.contains_key(&id) {
                            pending.pop_first();
                        }
                        let latest = pending.entry(id).or_default();
                        *latest = (*latest).max(message.created_at);
                    }
                }
            }
        }
    });
    let mut opening_dm = use_signal(|| false);
    let mut open_dm = {
        let session = session.clone();
        move |user_id: i64| {
            if opening_dm() {
                return;
            }
            opening_dm.set(true);
            let session = session.clone();
            spawn(async move {
                match session.open_direct_message(user_id).await {
                    Ok(channel_id) => {
                        conversations
                            .write()
                            .entry(channel_id)
                            .or_insert(DirectMessage {
                                channel_id,
                                user_id,
                                last_message_at: 0,
                                closed_at: None,
                            })
                            .closed_at = None;
                        view.set(View::DirectMessage(channel_id, user_id));
                    }
                    Err(failure) => {
                        error.set(Some(format!("Could not open direct message: {failure}")))
                    }
                }
                opening_dm.set(false);
            });
        }
    };

    use_future({
        let session = connection.session.clone();
        let call_cues = call_cues.clone();
        move || {
            let session = session.clone();
            let call_cues = call_cues.clone();
            async move {
                let Ok(mut events) = session.on_voice_soundboard() else {
                    return;
                };
                let mut audio = SoundboardCache::default();
                while let Some(item) = events.next().await {
                    let Ok(value) = item else { continue };
                    let Ok(event) =
                        serde_json::from_value::<accordance_api::types::VoiceSoundboard>(value)
                    else {
                        continue;
                    };
                    if *current_channel.peek() != Some(event.channel_id) {
                        continue;
                    }
                    let own = event.user_id == Some(own_id);
                    if let Some(audio_id) = event.audio_id {
                        if !own
                            && !voice
                                .peek()
                                .as_ref()
                                .is_some_and(|call| !call.is_deafened())
                        {
                            continue;
                        }
                        match audio
                            .get_or_fetch(audio_id.clone(), session.soundboard_audio(&audio_id))
                            .await
                        {
                            Ok(samples)
                                if *current_channel.peek() == Some(event.channel_id)
                                    && (own
                                        || voice
                                            .peek()
                                            .as_ref()
                                            .is_some_and(|call| !call.is_deafened())) =>
                            {
                                if own {
                                    call_cues.play(Cue::Recording(samples));
                                } else if let Some(call) = voice.peek().as_ref()
                                    && let Err(error) = call.play_recorded_soundboard(samples)
                                {
                                    eprintln!("soundboard playback failed: {error}");
                                }
                            }
                            Ok(_) => {}
                            Err(error) => eprintln!("soundboard audio unavailable: {error}"),
                        }
                    } else if let Some(clip) = event.clip {
                        if own {
                            call_cues.play(Cue::Soundboard(clip));
                        } else if let Some(voice) = voice.peek().as_ref()
                            && let Err(error) = voice.play_soundboard(clip)
                        {
                            eprintln!("soundboard playback failed: {error}");
                        }
                    }
                }
            }
        }
    });

    // Presence for every voice channel, from the server-wide voice events.
    use_future({
        let call_cues = call_cues.clone();
        move || {
            let session = session.clone();
            let call_cues = call_cues.clone();

            async move {
                let (Ok(joins), Ok(updates), Ok(leaves)) = (
                    session.on_user_join_voice(),
                    session.on_user_voice_state(),
                    session.on_user_leave_voice(),
                ) else {
                    error.set(Some("could not subscribe to voice events".into()));
                    return;
                };

                let state = |reply: Result<serde_json::Value, accordance_api::Error>, joining| {
                    ready(
                        reply
                            .ok()
                            .and_then(|value| serde_json::from_value(value).ok())
                            .map(|event| PresenceEvent::State { event, joining }),
                    )
                };
                let left = leaves.filter_map(|reply| {
                    ready(
                        reply
                            .ok()
                            .and_then(|value| serde_json::from_value(value).ok())
                            .map(PresenceEvent::Left),
                    )
                });
                let mut events = futures::stream::select(
                    futures::stream::select(
                        joins.filter_map(|reply| state(reply, true)),
                        updates.filter_map(|reply| state(reply, false)),
                    ),
                    left,
                );

                while let Some(event) = events.next().await {
                    let channel = *current_channel.peek();
                    let cue = apply_presence_event(&mut presence.write(), event, channel, own_id);
                    if let Some(cue) = cue
                        && voice
                            .peek()
                            .as_ref()
                            .is_some_and(|call| !call.is_deafened())
                    {
                        call_cues.play(cue);
                    }
                }
            }
        }
    });

    let session = connection.session.clone();

    // each voice channel's Commander, as moderators pick them
    use_future(move || {
        let session = session.clone();

        async move {
            let Ok(mut updates) = session.on_voice_commander() else {
                error.set(Some("could not subscribe to Commander changes".into()));
                return;
            };

            while let Some(update) = updates.next().await {
                let Some(update) = update.ok().and_then(|value| {
                    serde_json::from_value::<accordance_api::types::VoiceCommander>(value).ok()
                }) else {
                    continue;
                };
                let mut commanders = commanders.write();

                match update.commander_id {
                    Some(commander) => commanders.insert(update.channel_id, commander),
                    None => commanders.remove(&update.channel_id),
                };
            }
        }
    });

    let session = connection.session.clone();

    // the app reconnects or returns to sign in when the server drops the connection
    use_future(move || {
        let session = session.clone();

        async move {
            let info = session.closed().await;
            let channel = *current_channel.peek();
            let resume = channel.map(|channel_id| {
                let state = presence
                    .peek()
                    .get(&channel_id)
                    .and_then(|users| users.get(&own_id))
                    .copied()
                    .unwrap_or_default();

                VoiceResume {
                    channel_id,
                    mic_muted: state.mic_muted,
                    sound_muted: state.sound_muted,
                    restore_mic: *restore_mic.peek(),
                    test_tone: *test_tone.peek(),
                }
            });

            on_disconnected.call((info, resume));
        }
    });

    // Manual stop and capture ending share one task. Keep level polling running
    // during signaling and cancel retries before the call can be replaced.
    let mut stop_share = move |ended: bool| {
        let Some(joined) = voice.peek().clone() else {
            return;
        };
        let reason = ended.then(|| {
            joined
                .video_errors()
                .pop()
                .unwrap_or_else(|| "Screen sharing ended.".into())
        });
        share.set(ShareControl::Stopping);
        share_task.set(Some(spawn(async move {
            let result = joined.stop_video(StreamKind::Screen).await;
            if voice
                .peek()
                .as_ref()
                .is_some_and(|active| Rc::ptr_eq(active, &joined))
            {
                share_task.set(None);
                share.set(if result.is_err() {
                    ShareControl::Retry
                } else {
                    ShareControl::Idle
                });
                error.set(match result {
                    Ok(()) => reason,
                    Err(failure) => Some(format!(
                        "Screen capture ended. Retry stopping the share: {failure}"
                    )),
                });
            }
        })));
    };

    let mut reset_media_controls = move || {
        recovery.set(None);
        let task = share_task.take();
        if let Some(task) = task {
            task.cancel();
        }
        share.set(ShareControl::Idle);
    };

    // the speaking indicator: who is above the threshold, yourself included. only a change
    // in that set re-renders, not every level reading
    use_future(move || async move {
        // readings left before each user's dot goes out
        let mut hold: HashMap<i64, u8> = HashMap::new();
        let mut ticks: u32 = 0;
        // Clip peaks are latched by capture and read about every 90 ms.
        let mut clip_hold = 0_u8;
        #[cfg(all(feature = "native", not(target_arch = "wasm32")))]
        let timing = std::env::var_os("ACCORDANCE_DEBUG_LIGHT").is_some();
        #[cfg(all(feature = "native", not(target_arch = "wasm32")))]
        let mut last = std::time::Instant::now();

        loop {
            sleep(LEVEL_POLL).await;

            #[cfg(all(feature = "native", not(target_arch = "wasm32")))]
            if timing {
                let gap = std::mem::replace(&mut last, std::time::Instant::now()).elapsed();
                if gap > LEVEL_POLL * 2 {
                    eprintln!(
                        "light: the check ran {} ms after the last one",
                        gap.as_millis()
                    );
                }
            }

            ticks = ticks.wrapping_add(1);

            if ticks.is_multiple_of(3) {
                clip_hold = match voice.peek().as_ref() {
                    Some(joined) if joined.take_microphone_clip() => 17, // about 1.5 seconds
                    Some(_) => clip_hold.saturating_sub(1),
                    None => 0,
                };
                let clipping = clip_hold > 0;
                if clipping != *mic_clipping.peek() {
                    mic_clipping.set(clipping);
                }
            }

            // the engine's state on the console every 5 s while in voice, for debugging
            // devices and connections
            if ticks.is_multiple_of(DIAGNOSTICS_EVERY) {
                let joined = voice.peek().clone();

                if let Some(joined) = joined {
                    eprintln!(
                        "voice: own level {:.4}; {}",
                        joined.mic_level(),
                        joined.diagnostics().await
                    );
                }
            }

            // Read local status on the existing half-second tick. No network request.
            if ticks.is_multiple_of(SHARE_CHECK_EVERY) {
                let joined = voice.peek().clone();
                let notice = joined.and_then(|call| call.recovery_notice());
                if *recovery.peek() != notice {
                    recovery.set(notice);
                }
            }

            // a share the user ended outside the app (the portal, the browser's own stop
            // button) or whose capture failed: clean up and tell the server
            if *share.peek() == ShareControl::Sharing && ticks.is_multiple_of(SHARE_CHECK_EVERY) {
                let joined = voice.peek().clone();

                if let Some(joined) = joined
                    && !joined.video_sending().await.contains(&StreamKind::Screen)
                    && *share.peek() == ShareControl::Sharing
                    && voice
                        .peek()
                        .as_ref()
                        .is_some_and(|active| Rc::ptr_eq(active, &joined))
                {
                    stop_share(true);
                }
            }

            let heard = match voice.peek().as_ref() {
                Some(voice) => {
                    let mut heard = voice.levels();

                    heard.insert(own_id, voice.mic_level());
                    heard
                }
                None => HashMap::new(),
            };

            for (user_id, level) in heard {
                if level > SPEAKING_LEVEL {
                    hold.insert(user_id, SPEAKING_HOLD);
                }
            }

            hold.retain(|_, left| {
                *left = left.saturating_sub(1);
                *left > 0
            });

            let current: HashSet<i64> = hold.keys().copied().collect();

            // the others quiet while the channel's Commander speaks, and come back up once
            // they have been quiet for the speaking hold. Only a change reaches the media
            let joined = voice.peek().clone();
            if let Some(joined) = joined {
                let channel = *current_channel.peek();
                let commander = channel.and_then(|id| commanders.peek().get(&id).copied());
                let users = channel
                    .and_then(|id| presence.peek().get(&id).cloned())
                    .unwrap_or_default();

                joined
                    .set_ducked_for(crate::voice::ducked_for(
                        commander, own_id, &current, &users,
                    ))
                    .await;
            }

            if *speaking.peek() != current {
                #[cfg(all(feature = "native", not(target_arch = "wasm32")))]
                if timing {
                    blitz_shell::mark_change();
                }
                speaking.set(current);
            }
        }
    });

    let session = connection.session.clone();

    use_future({
        let call_cues = call_cues.clone();
        let session = session.clone();
        move || {
            let call_cues = call_cues.clone();
            let session = session.clone();
            async move {
                let Ok(mut events) = session.on_voice_taken_over() else {
                    return;
                };
                #[derive(serde::Deserialize)]
                struct Takeover {
                    attempt: Option<u64>,
                }
                while let Some(event) = events.next_as::<Takeover>().await {
                    let Ok(event) = event else {
                        continue;
                    };
                    let attempt = *voice_attempt.peek();
                    if event.attempt != Some(attempt) {
                        continue;
                    }

                    // Invalidate any setup already in flight for this call.
                    voice_attempt.set(attempt.wrapping_add(1));
                    let left = voice.write().take();
                    current_channel.set(None);
                    restore_mic.set(None);
                    reset_media_controls();
                    if let Some(left) = left {
                        push_to_talk::leave(&left);
                        left.cancel_recovery();
                        call_cues.play(Cue::Leave);
                    }
                    error.set(Some("Voice moved to another device.".into()));
                }
            }
        }
    });

    let leave_cues = call_cues.clone();
    let leave = move || {
        let session = session.clone();
        let call_cues = leave_cues.clone();

        async move {
            let Some(left) = voice.write().take() else {
                return;
            };

            push_to_talk::leave(&left);
            left.cancel_recovery();
            current_channel.set(None);
            call_cues.play(Cue::Leave);
            restore_mic.set(None);
            // the engine stops the capture with the session, and the server closes the
            // leaver's producers
            reset_media_controls();

            if let Err(message) = session.leave_voice().await {
                error.set(Some(message.to_string()));
            }

            // dropping the engine stops its media
            drop(left);
        }
    };

    let session = connection.session.clone();
    let leave_for_join = leave.clone();
    let scope_for_join = notification_scope.clone();

    #[cfg(target_arch = "wasm32")]
    let ring_cues = call_cues.clone();
    #[cfg(target_arch = "wasm32")]
    let keyboard_ring_cues = call_cues.clone();

    let join = move |channel_id: i64, state: JoinState, resume_only: bool| {
        let session = session.clone();
        let leave = leave_for_join.clone();
        let scope = scope_for_join.clone();
        let call_cues = call_cues.clone();

        async move {
            if voice_engine::preview::active() {
                error.set(Some("Stop the microphone test before joining.".into()));
                return;
            }
            if *busy.peek() || *current_channel.peek() == Some(channel_id) {
                return;
            }

            call_cues.prepare();
            busy.set(true);
            error.set(None);
            // show the join at once, not only once it worked
            view.set(View::Voice);
            leave().await;

            let input = if test_tone() {
                AudioInput::Tone {
                    frequency_hz: 440.0,
                }
            } else {
                AudioInput::Microphone
            };
            let call_attempt = voice_attempt.peek().wrapping_add(1);
            voice_attempt.set(call_attempt);
            let key = preferences.peek().push_to_talk;
            let mut options = VoiceOptions {
                join_attempt: Some(call_attempt),
                resume_only,
                input,
                microphone: preferences.peek().microphone,
                microphone_dynamics: preferences.peek().microphone_dynamics,
                output: AudioOutput::Speakers,
                mic_muted: key != Binding::Off || state.mic_muted,
                sound_muted: state.sound_muted,
                receive_video: false,
                receive_screens: crate::voice::IN_APP_SCREEN_PLAYBACK,
                own_user_id: Some(own_id),
                input_device: preferences.peek().input_device.clone(),
                output_device: preferences.peek().output_device.clone(),
                member_volumes: preferences.peek().member_gains(&scope),
            };

            // a dropped connection or transport can recover on its own; a refusal or a
            // denied microphone will not, so those fail at once
            let mut attempt = 1;
            let joined = loop {
                let result = Voice::join(&session, channel_id, options.clone()).await;
                if *voice_attempt.peek() != call_attempt {
                    busy.set(false);
                    return;
                }
                match result {
                    Err(failure) if failure.is_transient() && attempt < JOIN_ATTEMPTS => {
                        error.set(Some(format!("Joining voice failed, retrying: {failure}")));
                        sleep(Duration::from_secs(1 << (attempt - 1))).await;
                        if *voice_attempt.peek() != call_attempt {
                            busy.set(false);
                            return;
                        }
                        attempt += 1;
                        options.resume_only = true;
                    }
                    result => break result,
                }
            };

            match joined {
                Ok(joined) => {
                    let live = preferences.peek().microphone.live();
                    joined.apply_live_microphone(live);
                    error.set(None);
                    binding.set(key);
                    voice.set(Some(Rc::new(joined)));
                    current_channel.set(Some(channel_id));
                    call_cues.play(Cue::Join);
                }
                // the browser (or its embedding) refused the microphone
                Err(failure) if failure.to_string().contains("Permission denied") => {
                    error.set(Some(
                        "Microphone access was blocked. Allow it for this site, or turn on \
                         the test tone in Voice devices."
                            .into(),
                    ))
                }
                Err(message) => error.set(Some(format!("Could not join: {message}"))),
            }

            busy.set(false);
        }
    };

    // after a reconnect, back into the same channel as before, if it still exists
    let rejoin = join.clone();
    let channel_ids: HashSet<i64> = connection.server.voice_channels().map(|c| c.id).collect();
    use_hook(move || {
        let Some(resume) = resume else {
            return;
        };

        if !channel_ids.contains(&resume.channel_id) {
            error.set(Some("The voice channel you were in is gone.".into()));
            return;
        }

        test_tone.set(resume.test_tone);
        restore_mic.set(resume.restore_mic);
        spawn(rejoin(
            resume.channel_id,
            JoinState {
                mic_muted: resume.mic_muted,
                sound_muted: resume.sound_muted,
            },
            true,
        ));
    });

    let own_state = current_channel().and_then(|channel| {
        presence
            .read()
            .get(&channel)
            .and_then(|users| users.get(&own_id))
            .copied()
    });

    let sound_muted = own_state.is_some_and(|state| state.sound_muted);
    let server_muted = own_state.is_some_and(|state| state.server_muted);

    let ptt = binding() != Binding::Off;
    let talking = push_to_talk::use_talk(
        connection.session.clone(),
        voice,
        binding(),
        own_state.is_some() && !busy() && !server_muted && !sound_muted,
        error,
    );
    let mic_muted = if ptt {
        !talking
    } else {
        own_state.is_some_and(|state| state.mic_muted)
    };

    let toggle_mute = move |_| {
        if voice_engine::preview::active() {
            error.set(Some("Stop the private microphone test first.".into()));
            return;
        }
        if ptt || sound_muted || (server_muted && mic_muted) {
            return;
        }

        let Some(joined) = voice() else {
            return;
        };

        // unmuting by hand while deafened is not allowed, and drops the pending restore
        restore_mic.set(None);

        spawn(async move {
            if let Err(message) = joined.set_mic_muted(!mic_muted).await {
                error.set(Some(message.to_string()));
            }
        });
    };

    let toggle_deafen = move |_| {
        if voice_engine::preview::active() {
            error.set(Some("Stop the private microphone test first.".into()));
            return;
        }
        let Some(joined) = voice() else {
            return;
        };

        let deafen = !sound_muted;
        let mut update = VoiceStateUpdate {
            mic_muted: None,
            sound_muted: Some(deafen),
            ..VoiceStateUpdate::default()
        };

        if ptt {
            push_to_talk::release();
            restore_mic.set(None);
        } else if deafen {
            if !mic_muted {
                update.mic_muted = Some(true);
                restore_mic.set(Some(false));
            }
        } else if let Some(previous) = restore_mic.take()
            && !server_muted
        {
            update.mic_muted = Some(previous);
        }

        spawn(async move {
            if let Err(message) = joined.set_state(update).await {
                error.set(Some(message.to_string()));
            }
        });
    };

    // a share's own sound: `None` without any, else whether it is muted
    let mut share_audio_muted = use_signal(|| None::<bool>);
    let toggle_share_audio = move |_| {
        let (Some(joined), Some(muted)) = (voice(), share_audio_muted()) else {
            return;
        };
        share_audio_muted.set(Some(!muted));
        spawn(async move { joined.set_screen_audio_muted(!muted).await });
    };

    let mut start_share = move |settings: ScreenShareSettings, source: Option<String>| {
        if voice_engine::preview::active() {
            error.set(Some("Stop the private microphone test first.".into()));
            return;
        }
        let Some(joined) = voice() else {
            return;
        };

        dialog.set(None);
        share.set(ShareControl::Starting);
        share_audio_muted.set(None);
        error.set(None);

        share_task.set(Some(spawn(async move {
            let options = VideoSendOptions {
                audio: settings.audio,
                kind: StreamKind::Screen,
                input: VideoInput::Screen,
                width: settings.width(),
                height: settings.height,
                fps: settings.fps,
                codec: Some(SCREEN_SHARE_CODEC.into()),
                max_bitrate_bps: Some(u64::from(settings.effective_bitrate_kbps()) * 1000),
                encoder: VideoEncoder::Auto,
                device: source,
            };

            let started = joined.send_video(options).await;
            let active = started.is_ok();
            match started {
                Ok(()) => {
                    if let Err(message) = joined
                        .set_state(VoiceStateUpdate {
                            sharing_screen: Some(true),
                            ..VoiceStateUpdate::default()
                        })
                        .await
                    {
                        error.set(Some(message.to_string()));
                    }

                    // the picture goes on without it
                    if settings.audio {
                        match joined.send_screen_audio().await {
                            Ok(true) => share_audio_muted.set(Some(false)),
                            Ok(false) => error.set(Some(
                                "Sharing without sound. On the web, choose a separate browser tab with tab audio enabled.".into(),
                            )),
                            Err(failure) => error.set(Some(format!(
                                "Sharing without sound: {failure}"
                            ))),
                        }
                    }
                }
                // the browser's picker dismissed: nothing to report
                Err(failure) if failure.to_string().contains("Permission denied") => {}
                Err(failure) => error.set(Some(format!("Could not share the screen: {failure}"))),
            }

            share_task.set(None);
            share.set(if active { ShareControl::Sharing } else { ShareControl::Idle });
        })));
    };

    // in category order, then channel order
    let category_position = |category: Option<i64>| {
        category
            .and_then(|id| categories.read().get(&id).map(|category| category.position))
            .unwrap_or(i64::MAX)
    };
    let mut text_channels: Vec<Channel> = Vec::new();
    let mut voice_channels: Vec<Channel> = Vec::new();
    for channel in channels.read().values().filter(|channel| !channel.is_dm) {
        match channel.kind {
            ChannelType::Text => text_channels.push(channel.clone()),
            ChannelType::Voice => voice_channels.push(channel.clone()),
        }
    }
    text_channels.sort_by_key(|channel| (category_position(channel.category_id), channel.position));
    voice_channels
        .sort_by_key(|channel| (category_position(channel.category_id), channel.position));

    // the open text channel was deleted or hidden: open the first one left
    if let View::Text(id) = view()
        && !channels.read().contains_key(&id)
    {
        let next = text_channels
            .first()
            .map_or(View::Voice, |channel| View::Text(channel.id));
        view.set(next);
    }

    // owners and moderators pick the Commander from the voice tiles' crowns. The server
    // checks `SET_COMMANDER` itself; this only decides whether the crowns are offered
    let can_command = connection.server.can("SET_COMMANDER");
    let set_commander = {
        let session = connection.session.clone();

        move |channel_id: i64, commander: Option<i64>| {
            let session = session.clone();

            spawn(async move {
                if let Err(failure) = session.set_voice_commander(channel_id, commander).await {
                    error.set(Some(format!("Could not change the Commander: {failure}")));
                }
            });
        }
    };

    let name_of = move |user_id: i64| {
        members
            .read()
            .get(&user_id)
            .map_or_else(|| format!("User {user_id}"), |member| member.name.clone())
    };
    let channel_name = |id: i64| {
        channels
            .read()
            .get(&id)
            .map(|channel| channel.name.clone())
            .unwrap_or_default()
    };
    let current_name = current_channel().map(channel_name);
    let connected = current_channel().is_some();
    let remote_screen_count = if crate::voice::IN_APP_SCREEN_PLAYBACK {
        current_channel()
            .and_then(|channel| {
                presence.read().get(&channel).map(|participants| {
                    participants
                        .iter()
                        .filter(|(id, state)| **id != own_id && state.sharing_screen)
                        .count()
                })
            })
            .unwrap_or_default()
    } else {
        0
    };
    let stacked_shares = preferences.read().stacked_shares;
    let show_stacked = stacked_shares && remote_screen_count >= 2;
    let voice_main_class = if show_stacked {
        "voice-main with-screen stacked-shares"
    } else if remote_screen_count > 0 {
        "voice-main with-screen"
    } else {
        "voice-main"
    };

    let leave_click = {
        let leave = leave.clone();
        move |_| {
            if *busy.peek() || voice.peek().is_none() {
                return;
            }
            // A leave is scoped to the server session. Let it finish and drop
            // the old engine before a new join can reuse that session.
            busy.set(true);
            let leave = leave.clone();
            spawn(async move {
                leave().await;
                busy.set(false);
            });
        }
    };
    let leave_dock = leave_click.clone();
    let mic_label = if ptt {
        binding().hint()
    } else if mic_muted {
        "Unmute"
    } else {
        "Mute"
    };
    let mic_tooltip = if server_muted {
        "Muted by a moderator"
    } else if ptt && sound_muted {
        "Undeafen before talking"
    } else if ptt {
        binding().hint()
    } else if mic_muted {
        "Unmute microphone"
    } else {
        "Mute microphone"
    };
    let sound_label = if sound_muted { "Undeafen" } else { "Deafen" };
    let mic_icon = if mic_muted { Icon::MicOff } else { Icon::Mic };
    let sound_icon = if sound_muted {
        Icon::HeadphonesOff
    } else {
        Icon::Headphones
    };
    let mute_disabled = ptt || sound_muted || (server_muted && mic_muted);
    let share_action = share().label();
    let share_title = if SCREEN_SHARE_SUPPORTED {
        share_action
    } else {
        "This desktop build cannot share the screen (build with the vaapi feature on Linux)"
    };

    let member_name = |user_id: i64| {
        members.read().get(&user_id).map_or_else(
            || format!("User {user_id}"),
            |member| {
                if member.name == DELETED_USER_NAME {
                    "Deleted user".into()
                } else {
                    member.name.clone()
                }
            },
        )
    };
    let mut dm_list = conversations
        .read()
        .values()
        .filter(|dm| {
            members.read().get(&dm.user_id).is_some_and(|member| {
                member.name != DELETED_USER_NAME && !member.is_system_account()
            }) && dm
                .closed_at
                .is_none_or(|closed_at| dm.last_message_at > closed_at)
        })
        .cloned()
        .collect::<Vec<_>>();
    dm_list.sort_by_key(|dm| std::cmp::Reverse((dm.last_message_at, dm.channel_id)));
    let focused_chat = window_focused().then(&*active_chat).flatten();
    let unread_count = |id| {
        if focused_chat == Some(id) {
            0
        } else {
            unread.read().get(&id).copied().unwrap_or_default()
        }
    };
    let is_muted = |conversation| {
        preferences
            .read()
            .notifications
            .is_muted(&notification_scope, conversation)
    };

    rsx! {
        div { class: if matches!(view(), View::Settings(_)) { "workspace settings-open" } else { "workspace" },
            onclick: move |_| {
                #[cfg(target_arch = "wasm32")]
                ring_cues.prepare();
            },
            onkeydown: {
                let activity = member_activity.clone();
                #[cfg(target_arch = "wasm32")]
                let ring_cues = keyboard_ring_cues.clone();
                move |_| {
                    activity.set(true);
                    #[cfg(target_arch = "wasm32")]
                    ring_cues.prepare();
                }
            },
            onmousemove: { let activity = member_activity.clone(); move |_| activity.set(true) },
            onmousedown: { let activity = member_activity.clone(); move |_| activity.set(true) },
            ontouchstart: { let activity = member_activity.clone(); move |_| activity.set(true) },
            onwheel: { let activity = member_activity.clone(); move |_| activity.set(true) },
            aside { class: "sidebar", aria_label: "Server navigation",
                div { class: "sidebar-navigation",
                    div { class: "server-name",
                        crate::brand::ServerEmblem { logo_url: branding.read().logo_url.clone(), size: 40 }
                        div { class: "server-name-text",
                            if crate::server_picker::SUPPORTED {
                                button {
                                    class: "server-switch",
                                    title: "Switch server",
                                    aria_expanded: server_menu(),
                                    onclick: move |_| server_menu.toggle(),
                                    h2 { "{branding.read().name}" }
                                    Svg {
                                        icon: if server_menu() { Icon::ChevronUp } else { Icon::ChevronDown },
                                        size: 16,
                                    }
                                }
                            } else {
                                h2 { "{branding.read().name}" }
                            }
                            button {
                                class: "profile-name",
                                title: "Edit display name",
                                aria_label: "Edit display name",
                                onclick: move |_| dialog.set(Some(Dialog::Profile)),
                                "Signed in as {name_of(own_id)}"
                            }
                        }
                    }
                    if server_menu() {
                        crate::server_picker::ServerMenu {
                            current: connection.session.server().as_str().to_owned(),
                            in_call: current_channel().is_some(),
                            on_action: on_server,
                            on_close: move |_| server_menu.set(false),
                        }
                    }
                    if can_claim || claim_pending() {
                        ClaimServer {
                            pending: claim_pending,
                            connection: connection.clone(),
                            on_claim: {
                                let updated = connection.clone();
                                move |_| {
                                    let original = updated.clone();
                                    let mut updated = original.clone();
                                    let server = Rc::make_mut(&mut updated.server);
                                    server.can_claim_ownership = false;
                                    if let Some(member) = server.users.iter_mut().find(|member| member.id == own_id) {
                                        member.role_ids.push(OWNER_ROLE_ID);
                                    }
                                    claimed.set(Some((original, updated)));
                                    view.set(View::Settings(crate::settings::SettingsPage::Overview));
                                }
                            },
                        }
                    }
                    button {
                        class: "row members-toggle",
                        aria_controls: "server-members",
                        aria_expanded: show_members(),
                        onclick: move |_| show_members.toggle(),
                        Svg { icon: Icon::Users }
                        "Server members"
                    }
                    if !text_channels.is_empty() {
                        section {
                            h3 { "Text channels" }
                            for channel in text_channels {
                                button {
                                    key: "{channel.id}",
                                    class: if view() == View::Text(channel.id) { "row selected" } else { "row" },
                                    aria_current: if view() == View::Text(channel.id) { "page" } else { "false" },
                                    onclick: move |_| view.set(View::Text(channel.id)),
                                    Svg { icon: Icon::Hash }
                                    span { class: "member-name", "{channel.name}" }
                                    ChatIndicator {
                                        count: unread_count(channel.id),
                                        muted: is_muted(Conversation::Channel(channel.id)),
                                    }
                                }
                            }
                        }
                    }
                    if dms_enabled && !dm_list.is_empty() {
                        section {
                            h3 { "Direct messages" }
                            for dm in dm_list {
                                {
                                    let name = member_name(dm.user_id);
                                    let avatar_url = members
                                        .read()
                                        .get(&dm.user_id)
                                        .and_then(|member| member.avatar.as_ref())
                                        .map(|file| connection.session.message_file_url(file));
                                    rsx! {
                                        button {
                                            key: "{dm.channel_id}",
                                            class: if view() == View::DirectMessage(dm.channel_id, dm.user_id) { "row selected" } else { "row" },
                                            onclick: move |_| view.set(View::DirectMessage(dm.channel_id, dm.user_id)),
                                            crate::voice::Avatar {
                                                user_id: dm.user_id,
                                                name: name.clone(),
                                                url: avatar_url,
                                                size: "tiny",
                                            }
                                            span { class: "member-name", title: "{name}", "{name}" }
                                            ChatIndicator {
                                                count: unread_count(dm.channel_id),
                                                muted: is_muted(Conversation::DirectMessage(dm.user_id)),
                                            }
                                        }
                                    }
                                }
                            }
                        }
                    }
                    section {
                        h3 { "Voice channels" }
                        if voice_channels.is_empty() {
                            p { class: "secondary row", "No voice channels." }
                        }
                        for channel in voice_channels {
                            div { key: "{channel.id}",
                                button {
                                    class: if current_channel() == Some(channel.id) && view() == View::Voice { "row selected" } else { "row" },
                                    disabled: busy(),
                                    onclick: {
                                        let join = join.clone();
                                        move |_| {
                                            if current_channel() == Some(channel.id) {
                                                view.set(View::Voice);
                                            } else {
                                                restore_mic.set(None);
                                                spawn(join(channel.id, JoinState::default(), false));
                                            }
                                        }
                                    },
                                    Svg { icon: Icon::Speaker }
                                    span { "{channel.name}" }
                                }
                                ul { class: "voice-members",
                                    for (user_id, state) in presence.read().get(&channel.id).cloned().unwrap_or_default() {
                                        li {
                                            key: "{user_id}",
                                            class: if speaking.read().contains(&user_id) && !state.mic_muted { "member speaking" } else { "member" },
                                            onmousedown: move |event| {
                                                if user_id != own_id {
                                                    crate::voice::open_volume_menu(&event, user_id, &name_of(user_id));
                                                }
                                            },
                                            oncontextmenu: move |event| {
                                                if user_id != own_id {
                                                    event.prevent_default();
                                                }
                                            },
                                            crate::voice::Avatar {
                                                user_id,
                                                name: name_of(user_id),
                                                url: members
                                                    .read()
                                                    .get(&user_id)
                                                    .and_then(|member| member.avatar.as_ref())
                                                    .map(|file| connection.session.message_file_url(file)),
                                                size: "tiny",
                                            }
                                            span { class: "member-name", "{name_of(user_id)}" }
                                            if commanders.read().get(&channel.id) == Some(&user_id) {
                                                span { class: "commander-mark", title: "Commander", Svg { icon: Icon::Crown, size: 14 } }
                                            }
                                            if state.sharing_screen {
                                                span { title: "Sharing screen", Svg { icon: Icon::Monitor, size: 14 } }
                                            }
                                            if state.mic_muted {
                                                span { title: "Muted", Svg { icon: Icon::MicOff, size: 14 } }
                                            }
                                            if state.sound_muted {
                                                span { title: "Deafened", Svg { icon: Icon::HeadphonesOff, size: 14 } }
                                            }
                                        }
                                    }
                                }
                            }
                        }
                    }
                }
                section { class: "dock", aria_label: "Voice connection",
                    if let Some(name) = current_name.clone() {
                        div { class: "dock-status",
                            span { class: "presence", Svg { icon: Icon::Voice, size: 16 } }
                            span { class: "dock-name", title: "{name}", "{name}" }
                            span { class: "presence", if ptt { "{mic_tooltip}" } else { "· Connected" } }
                        }
                        div { class: "dock-actions",
                            button {
                                class: if mic_muted { "icon-button active" } else { "icon-button" },
                                aria_label: mic_label,
                                title: mic_label,
                                aria_pressed: mic_muted,
                                disabled: mute_disabled,
                                onclick: toggle_mute,
                                Svg { icon: mic_icon }
                            }
                            button {
                                class: if sound_muted { "icon-button active" } else { "icon-button" },
                                aria_label: sound_label,
                                title: sound_label,
                                aria_pressed: sound_muted,
                                onclick: toggle_deafen,
                                Svg { icon: sound_icon }
                            }
                            button {
                                class: "icon-button danger",
                                aria_label: "Leave voice",
                                title: "Leave voice",
                                onclick: leave_dock,
                                Svg { icon: Icon::PhoneOff }
                            }
                        }
                    } else {
                        div { class: "dock-status",
                            span { class: "secondary", "Not in voice" }
                        }
                        div { class: "dock-actions",
                            button {
                                class: "icon-button",
                                aria_label: "Voice devices",
                                title: "Voice devices",
                                onclick: move |_| dialog.set(Some(Dialog::Devices)),
                                Svg { icon: Icon::Sliders }
                            }
                        }
                    }
                }
            }
            main { class: "main",
                if cfg!(not(target_arch = "wasm32")) {
                    UpdateNoticeHere { in_call: voice.read().is_some() }
                }
                if let Some(message) = error() {
                    div { class: "banner error", role: "alert",
                        span { "{message}" }
                        button {
                            class: "icon-button",
                            aria_label: "Dismiss",
                            onclick: move |_| error.set(None),
                            Svg { icon: Icon::Close, size: 16 }
                        }
                    }
                }
                if let Some(notice) = recovery() {
                    div { class: "banner error", role: "status",
                        span { {recovery_message(notice, name_of)} }
                        if notice.problem == RecoveryProblem::Unavailable {
                            button {
                                onclick: move |_| {
                                    let joined = voice.peek().clone();
                                    if let Some(call) = joined {
                                        call.retry_recovery(notice);
                                    }
                                },
                                "Retry"
                            }
                        }
                        button {
                            class: "icon-button",
                            aria_label: "Dismiss recovery notice",
                            onclick: move |_| {
                                let joined = voice.peek().clone();
                                if let Some(call) = joined {
                                    call.dismiss_recovery(notice);
                                    recovery.set(call.recovery_notice());
                                }
                            },
                            Svg { icon: Icon::Close, size: 16 }
                        }
                    }
                }
                match view() {
                    View::Settings(page) => rsx! {
                        crate::settings::SettingsView {
                            connection: connection.clone(),
                            members,
                            channels,
                            categories,
                            page,
                            voice,
                            mic_clipping: mic_clipping() && !mic_muted,
                            test_blocked: if busy() { Some("Wait for the call to finish connecting.") }
                                else if share() != ShareControl::Idle { Some("Stop sharing your screen before testing.") }
                                else if voice.read().is_some() && !mic_muted { Some("Mute your microphone in the call before testing.") }
                                else { None },
                            devices,
                            on_page: move |page| view.set(View::Settings(page)),
                            branding: branding.read().clone(),
                            on_edit_branding: move |_| branding_open.set(true),
                            on_edit_profile: move |_| dialog.set(Some(Dialog::Profile)),
                            on_close: move |_| {
                                let back = if current_channel().is_some() {
                                    View::Voice
                                } else {
                                    first_text.map_or(View::Voice, View::Text)
                                };
                                view.set(back);
                            },
                        }
                    },
                    View::Text(channel_id) => rsx! {
                        div { key: "{channel_id}", class: "pane",
                            header { class: "toolbar",
                                Svg { icon: Icon::Hash, size: 22 }
                                h1 { "{channel_name(channel_id)}" }
                                MuteChat { scope: notification_scope.clone(), conversation: Conversation::Channel(channel_id) }
                            }
                            crate::chat::Chat {
                                connection: connection.clone(),
                                attachment_limit,
                                channel_id,
                                channel_name: channel_name(channel_id),
                                members,
                            }
                        }
                    },
                    View::DirectMessage(channel_id, user_id) => rsx! {
                        div { key: "dm-{channel_id}", class: "pane",
                            header { class: "toolbar",
                                h1 { {member_name(user_id)} }
                                MuteChat { scope: notification_scope.clone(), conversation: Conversation::DirectMessage(user_id) }
                            }
                            crate::chat::Chat {
                                connection: connection.clone(),
                                attachment_limit,
                                channel_id,
                                channel_name: member_name(user_id),
                                members,
                                direct_message: true,
                                allow_attachments: connection.server.public_settings.storage_file_sharing_in_direct_messages == Some(true),
                            }
                        }
                    },
                    View::Voice => match (current_channel(), current_name.clone()) {
                        (Some(channel_id), Some(name)) => rsx! {
                            header { class: "toolbar",
                                span { class: "accent", Svg { icon: Icon::Voice, size: 22 } }
                                h1 { "{name}" }
                                if remote_screen_count > 0 {
                                    CallTooltip { label: "Stack shares",
                                        button {
                                            class: if stacked_shares { "quiet icon-button active" } else { "quiet icon-button" },
                                            aria_label: "Stack shares",
                                            aria_pressed: stacked_shares,
                                            onclick: move |_| {
                                                let mut prefs = preferences.write();
                                                prefs.stacked_shares = !prefs.stacked_shares;
                                                prefs.save();
                                            },
                                            Svg { icon: Icon::StackedShares }
                                        }
                                    }
                                }
                                CallTooltip { label: "Voice chat",
                                    button {
                                        class: if voice_chat_open() { "quiet icon-button active" } else { "quiet icon-button" },
                                        aria_label: "Toggle voice chat",
                                        aria_pressed: voice_chat_open(),
                                        onclick: move |_| voice_chat_open.toggle(),
                                        Svg { icon: Icon::Chat }
                                    }
                                }
                            }
                            div { class: if voice_chat_open() { "voice-view with-chat" } else { "voice-view" },
                                div { class: voice_main_class,
                                    div { class: "call-media",
                                        div { class: "call-shares",
                                            crate::voice::ScreenShareStage {
                                                voice,
                                                members,
                                                stacked: show_stacked,
                                            }
                                        }
                                        crate::voice::VoiceGrid {
                                            participants: crate::voice::participants(
                                                &presence.read().get(&channel_id).cloned().unwrap_or_default(),
                                                &speaking.read(),
                                                own_id,
                                                commanders.read().get(&channel_id).copied(),
                                                |user_id| {
                                                    let member = members.read().get(&user_id).cloned();
                                                    let url = |file: Option<&accordance_api::types::MessageFile>| {
                                                        file.map(|file| connection.session.message_file_url(file))
                                                    };
                                                    crate::voice::Profile {
                                                        name: name_of(user_id),
                                                        avatar_url: url(member.as_ref().and_then(|m| m.avatar.as_ref())),
                                                        banner_url: url(member.as_ref().and_then(|m| m.banner.as_ref())),
                                                    }
                                                },
                                            ),
                                            volume_scope: notification_scope.clone(),
                                            voice,
                                            can_command,
                                            on_commander: {
                                                let set_commander = set_commander.clone();
                                                move |commander| set_commander(channel_id, commander)
                                            },
                                        }
                                    }
                                    div { class: "controls", aria_label: "Call controls", role: "group",
                                        div { class: "control-row primary-controls", role: "group", aria_label: "Microphone, camera, sharing and devices",
                                            CallTooltip { label: mic_tooltip,
                                                button {
                                                    class: if mic_muted { "control active" } else { "control" },
                                                    aria_pressed: mic_muted,
                                                    disabled: mute_disabled,
                                                    aria_label: mic_tooltip,
                                                    onclick: toggle_mute,
                                                    Svg { icon: mic_icon }
                                                }
                                            }
                                            CallTooltip { label: sound_label,
                                                button {
                                                    class: if sound_muted { "control active" } else { "control" },
                                                    aria_pressed: sound_muted,
                                                    aria_label: sound_label,
                                                    onclick: toggle_deafen,
                                                    Svg { icon: sound_icon }
                                                }
                                            }
                                            CallTooltip { label: "Camera is unavailable",
                                                button {
                                                    class: "control",
                                                    disabled: true,
                                                    aria_label: "Camera",
                                                    Svg { icon: Icon::Camera }
                                                }
                                            }
                                            button {
                                                class: if share() == ShareControl::Sharing { "control labeled selected" } else { "control labeled" },
                                                aria_pressed: share() == ShareControl::Sharing,
                                                disabled: share().busy() || !SCREEN_SHARE_SUPPORTED,
                                                title: share_title,
                                                aria_label: share_action,
                                                onclick: {
                                                    let mut stop_share = stop_share;
                                                    move |_| {
                                                        if share().busy() || !SCREEN_SHARE_SUPPORTED {
                                                            return;
                                                        }

                                                        if matches!(share(), ShareControl::Sharing | ShareControl::Retry) {
                                                            stop_share(false);
                                                        } else {
                                                            dialog.set(Some(Dialog::Share));
                                                        }
                                                    }
                                                },
                                                Svg { icon: Icon::Monitor }
                                                "Share"
                                            }
                                            CallTooltip { label: "Voice devices",
                                                button {
                                                    class: "control",
                                                    aria_label: "Voice devices",
                                                    onclick: move |_| dialog.set(Some(Dialog::Devices)),
                                                    Svg { icon: Icon::Sliders }
                                                }
                                            }
                                        }
                                        div { class: "control-row", role: "group", aria_label: "Other call actions",
                                            if ptt { span { class: "secondary", if talking { "Talking" } else { "{mic_tooltip}" } } }
                                            if mic_clipping() && !mic_muted {
                                                crate::settings::MicClipWarning {}
                                            }
                                            if share() == ShareControl::Sharing && let Some(muted) = share_audio_muted() {
                                                button {
                                                    class: if muted { "control labeled active" } else { "control labeled" },
                                                    aria_pressed: muted,
                                                    onclick: toggle_share_audio,
                                                    Svg { icon: if muted { Icon::SpeakerOff } else { Icon::Speaker } }
                                                    if muted { "Unmute share audio" } else { "Mute share audio" }
                                                }
                                            }
                                            button {
                                                class: "control labeled",
                                                title: "Share diagnostics",
                                                aria_label: "Share diagnostics",
                                                onclick: move |_| dialog.set(Some(Dialog::ShareDiagnostics)),
                                                Svg { icon: Icon::Activity }
                                                "Share diagnostics"
                                            }
                                            button {
                                                class: "control labeled",
                                                title: "Soundboard",
                                                aria_label: "Soundboard",
                                                onclick: move |_| dialog.set(Some(Dialog::Soundboard)),
                                                Svg { icon: Icon::Music }
                                                "Soundboard"
                                            }
                                            button {
                                                class: "control labeled",
                                                title: "Ring a member",
                                                aria_label: "Ring a member",
                                                onclick: move |_| dialog.set(Some(Dialog::RingMember)),
                                                Svg { icon: Icon::Bell }
                                                "Ring a member"
                                            }
                                            span { class: "divider", aria_hidden: "true" }
                                            button { class: "control labeled danger", onclick: leave_click,
                                                title: "Leave voice", aria_label: "Leave voice",
                                                Svg { icon: Icon::PhoneOff }
                                                "Leave voice"
                                            }
                                        }
                                    }
                                }
                                if voice_chat_open() {
                                    aside { class: "voice-chat", aria_label: "Voice channel chat",
                                        crate::chat::Chat {
                                            key: "{channel_id}",
                                            connection: connection.clone(),
                                            attachment_limit,
                                            channel_id,
                                            channel_name: name.clone(),
                                            members,
                                        }
                                    }
                                }
                            }
                        },
                        _ => rsx! {
                            div { class: "empty-state",
                                if busy() {
                                    p { role: "status", "Updating voice connection…" }
                                } else {
                                    p { class: "secondary", "Pick a voice channel to join it." }
                                }
                            }
                        },
                    },
                }
            }
            MemberSidebar {
                connection: connection.clone(),
                members,
                activity: member_activity.clone(),
                expanded: show_members(),
                opening_dm: opening_dm(),
                settings_open: matches!(view(), View::Settings(_)),
                on_settings: move |_| {
                    show_members.set(false);
                    view.set(View::Settings(crate::settings::SettingsPage::Appearance));
                },
                on_sign_out,
                on_close: move |_| show_members.set(false),
                on_dm: move |user_id| {
                    show_members.set(false);
                    open_dm(user_id);
                },
            }
            if let Some(target) = volume_menu() {
                crate::voice::MemberVolumeMenu {
                    key: "{target.user_id}",
                    target,
                    scope: notification_scope.clone(),
                    voice,
                    on_close: move |_| volume_menu.set(None),
                }
            }
            if branding_open() {
                crate::brand::BrandingDialog {
                    connection: connection.clone(),
                    branding: branding.read().clone(),
                    on_close: move |_| branding_open.set(false),
                    on_saved: move |_| branding_open.set(false),
                }
            }
            match dialog() {
                Some(Dialog::Share) => rsx! {
                    ShareDialog {
                        settings: preferences.read().screen,
                        on_cancel: move |_| dialog.set(None),
                        on_start: move |(settings, source): (ScreenShareSettings, Option<String>)| {
                            if share() != ShareControl::Idle || !SCREEN_SHARE_SUPPORTED || voice().is_none() {
                                return;
                            }

                            {
                                let mut current = preferences.write();
                                current.screen = settings;
                                current.save();
                            }
                            start_share(settings, source);
                        },
                    }
                },
                Some(Dialog::Profile) => {
                    let member = members.read().get(&own_id).cloned();
                    if let Some(member) = member {
                        rsx! {
                            EditDisplayName {
                                connection: connection.clone(),
                                member,
                                on_close: move |_| dialog.set(None),
                                on_save: move |name| {
                                    if let Some(member) = members.write().get_mut(&own_id) {
                                        member.name = name;
                                    }
                                    dialog.set(None);
                                },
                            }
                        }
                    } else {
                        rsx! {}
                    }
                },
                Some(Dialog::RingMember) if connected => rsx! {
                    RingMember {
                        connection: connection.clone(),
                        members,
                        in_channel: current_channel().and_then(|channel| presence.read().get(&channel).cloned()).unwrap_or_default(),
                        on_close: move |_| dialog.set(None),
                    }
                },
                Some(Dialog::RingMember) => rsx! {},
                Some(Dialog::Soundboard) if connected => rsx! {
                    Soundboard { connection: connection.clone(), on_close: move |_| dialog.set(None) }
                },
                Some(Dialog::Soundboard) => rsx! {},
                Some(Dialog::ShareDiagnostics) if connected => rsx! {
                    ShareDiagnostics { voice, on_close: move |_| dialog.set(None) }
                },
                Some(Dialog::ShareDiagnostics) => rsx! {},
                Some(Dialog::Devices) => rsx! {
                    Modal { title: "Voice devices", on_close: move |_| dialog.set(None),
                        p { class: "secondary",
                            if connected { "Changes apply the next time you join." } else { "Used when you join a voice channel." }
                        }
                        DevicePicker {
                            label: "Microphone",
                            devices: devices.read().as_ref().and_then(|found| found.as_ref().ok()).map(|found| found.inputs.clone()),
                            selected: preferences.read().input_device.clone(),
                            disabled: test_tone(),
                            on_change: move |id| {
                                let mut current = preferences.write();
                                current.input_device = id;
                                current.save();
                            },
                        }
                        DevicePicker {
                            label: "Speakers",
                            devices: devices.read().as_ref().and_then(|found| found.as_ref().ok()).map(|found| found.outputs.clone()),
                            selected: preferences.read().output_device.clone(),
                            disabled: false,
                            on_change: move |id| {
                                let mut current = preferences.write();
                                current.output_device = id;
                                current.save();
                            },
                        }
                        crate::settings::Switch {
                            label: "Send a test tone instead of the microphone",
                            checked: test_tone(),
                            compact: true,
                            on_change: move |on| test_tone.set(on),
                        }
                        div { class: "dialog-actions",
                            button { class: "quiet", onclick: move |_| devices.restart(), "Refresh devices" }
                            button { class: "primary", onclick: move |_| dialog.set(None), "Done" }
                        }
                    }
                },
                None => rsx! {},
            }
            if let Some(ring) = incoming_ring().filter(|ring| current_channel() != Some(ring.channel_id)) {
                Modal { title: "Incoming call invite", on_close: move |_| incoming_ring.set(None),
                    p { "{name_of(ring.caller_id)} is inviting you to {channel_name(ring.channel_id)}." }
                    div { class: "dialog-actions",
                        button { class: "quiet", onclick: move |_| incoming_ring.set(None), "Decline" }
                        button {
                            class: "primary",
                            disabled: busy(),
                            onclick: {
                                let join = join.clone();
                                move |_| {
                                    incoming_ring.set(None);
                                    restore_mic.set(None);
                                    spawn(join(ring.channel_id, JoinState::default(), false));
                                }
                            },
                            "Accept"
                        }
                    }
                }
            }
        }
    }
}

fn presence_mode_label(mode: PresenceMode) -> &'static str {
    match mode {
        PresenceMode::Automatic => "Automatic",
        PresenceMode::Away => "Away",
        PresenceMode::Offline => "Appear offline",
        PresenceMode::Dynamic => "Dynamic",
    }
}

#[component]
fn ShareDiagnostics(voice: Signal<Option<Rc<Voice>>>, on_close: EventHandler<()>) -> Element {
    let mut report = use_signal(|| None::<String>);
    let mut copied = use_signal(|| None::<bool>);
    use_future(move || async move {
        loop {
            let joined = voice.peek().clone();
            let Some(joined) = joined else { break };
            let sample = joined.screen_share_diagnostics().await;
            let platform = if cfg!(target_arch = "wasm32") {
                "web"
            } else {
                std::env::consts::OS
            };
            let next = format!(
                "Accordance {} ({platform})\n{sample}",
                crate::version::VERSION
            );
            if report.peek().as_ref() != Some(&next) {
                report.set(Some(next));
            }
            sleep(Duration::from_secs(2)).await;
        }
    });

    rsx! {
        Modal { title: "Screen share diagnostics", on_close,
            if let Some(text) = report() {
                textarea {
                    class: "share-diagnostics-report",
                    aria_label: "Screen share diagnostics report",
                    readonly: true,
                    rows: 10,
                    value: "{text}",
                }
            } else {
                p { role: "status", class: "secondary", "Collecting diagnostics…" }
            }
            div { class: "dialog-actions",
                span { role: "status",
                    match copied() {
                        Some(true) => "Copied.",
                        Some(false) => "Could not copy. The report can be selected above.",
                        None => "",
                    }
                }
                button {
                    class: "primary",
                    disabled: report.read().is_none(),
                    onclick: move |_| {
                        let Some(text) = report() else { return };
                        crate::clipboard_text::copy(text, move |ok| copied.set(Some(ok)));
                    },
                    "Copy diagnostics"
                }
            }
        }
    }
}

#[component]
fn RingMember(
    connection: Connection,
    members: ReadSignal<BTreeMap<i64, PublicUser>>,
    in_channel: BTreeMap<i64, VoiceUserState>,
    on_close: EventHandler<()>,
) -> Element {
    let mut busy = use_signal(|| false);
    let mut error = use_signal(|| None::<String>);
    let mut sent = use_signal(|| None::<String>);
    let mut recipients: Vec<_> = members
        .read()
        .values()
        .filter(|member| {
            member.id != connection.server.own_user_id
                && member.name != DELETED_USER_NAME
                && !member.is_system_account()
                && !in_channel.contains_key(&member.id)
        })
        .map(|member| (member.name.clone(), member.id))
        .collect();
    recipients.sort_unstable_by_key(|(name, _)| name.to_lowercase());
    let session = connection.session.clone();
    rsx! {
        Modal { title: "Ring a member", on_close,
            if recipients.is_empty() {
                p { class: "secondary", "No other members to invite." }
            }
            if let Some(name) = sent() {
                p { role: "status", "Ring sent to {name}." }
            }
            if let Some(message) = error() {
                p { class: "error", role: "alert", "{message}" }
            }
            for (name, id) in recipients {
                button {
                    key: "{id}",
                    class: "row",
                    disabled: busy(),
                    onclick: {
                        let session = session.clone();
                        let name = name.clone();
                        move |_| {
                            if *busy.peek() {
                                return;
                            }
                            busy.set(true);
                            error.set(None);
                            sent.set(None);
                            let session = session.clone();
                            let name = name.clone();
                            spawn(async move {
                                match session.ring_voice_member(id).await {
                                    Ok(()) => sent.set(Some(name)),
                                    Err(failure) => error.set(Some(failure.to_string())),
                                }
                                busy.set(false);
                            });
                        }
                    },
                    Svg { icon: Icon::Bell, size: 16 }
                    span { "{name}" }
                }
            }
        }
    }
}

#[component]
fn Soundboard(connection: Connection, on_close: EventHandler<()>) -> Element {
    let session = connection.session.clone();
    let mut items = use_resource(move || {
        let session = session.clone();
        async move {
            match session.soundboard_items().await {
                Err(accordance_api::Error::Server(error))
                    if error.code_name() == Some("NOT_FOUND") =>
                {
                    Ok(accordance_api::types::SoundboardClip::ALL
                        .into_iter()
                        .map(|clip| accordance_api::types::SoundboardItem {
                            id: clip.id().into(),
                            name: clip.label().into(),
                        })
                        .collect())
                }
                result => result,
            }
        }
    });
    let mut busy = use_signal(|| false);
    let mut error = use_signal(|| None::<String>);
    rsx! {
        Modal { title: "Soundboard", on_close,
            div { class: "controls",
                match items.read().as_ref() {
                    None => rsx! { p { role: "status", "Loading soundboard…" } },
                    Some(Err(error)) => rsx! { p { role: "alert", "{error}" } },
                    Some(Ok(items)) if items.is_empty() => rsx! { p { class: "secondary", "No clips on this soundboard." } },
                    Some(Ok(entries)) => rsx! {
                        for item in entries.iter() {
                            button {
                                key: "{item.id}",
                                disabled: busy(),
                                onclick: {
                                    let session = connection.session.clone();
                                    let id = item.id.clone();
                                    move |_| {
                                        if *busy.peek() { return; }
                                        let id = id.clone();
                                        let session = session.clone();
                                        busy.set(true);
                                        error.set(None);
                                        spawn(async move {
                                            if let Err(failure) = session.play_soundboard(&id).await {
                                                if matches!(&failure, accordance_api::Error::Server(server) if server.code_name() == Some("NOT_FOUND")) {
                                                    items.restart();
                                                }
                                                error.set(Some(failure.to_string()));
                                            }
                                            busy.set(false);
                                        });
                                    }
                                },
                                "{item.name}"
                            }
                        }
                    },
                }
            }
            if let Some(error) = error() {
                p { role: "alert", class: "secondary", "{error}" }
            }
        }
    }
}

#[component]
fn MemberSidebar(
    connection: Connection,
    members: Signal<BTreeMap<i64, PublicUser>>,
    activity: Rc<Cell<bool>>,
    expanded: bool,
    opening_dm: bool,
    settings_open: bool,
    on_settings: EventHandler<()>,
    on_sign_out: EventHandler<()>,
    on_close: EventHandler<()>,
    on_dm: EventHandler<i64>,
) -> Element {
    let mut statuses = use_signal(|| {
        connection
            .server
            .users
            .iter()
            .map(|member| (member.id, member.status))
            .collect::<BTreeMap<_, _>>()
    });
    let mut mode = use_signal(PresenceMode::default);
    let mut activities = use_signal(BTreeMap::<i64, MemberActivity>::new);
    let mut status_open = use_signal(|| false);
    let mut changing = use_signal(|| false);
    let mut status_error = use_signal(|| None::<String>);
    let mut change_generation = use_signal(|| 0_u64);
    let session = connection.session.clone();
    use_future(move || {
        let session = session.clone();
        let activity = activity.clone();
        async move {
            let mut idle_monitor = crate::member_idle::Monitor::new().await;
            let mut retry_input = false;
            loop {
                let desktop_input = idle_monitor.recent_input().await;
                let had_input = desktop_input.unwrap_or(activity.replace(false)) || retry_input;
                let generation = *change_generation.peek();
                let local = if *mode.peek() == PresenceMode::Dynamic {
                    crate::member_activity::detect().await
                } else {
                    MemberActivity::default()
                };
                match session.member_activity(had_input, local, None).await {
                    Ok(snapshot) => {
                        retry_input = false;
                        if generation == *change_generation.peek() && !*changing.peek() {
                            if *mode.peek() != snapshot.mode {
                                mode.set(snapshot.mode);
                            }
                            if *statuses.peek() != snapshot.statuses {
                                statuses.set(snapshot.statuses);
                            }
                            if *activities.peek() != snapshot.activities {
                                activities.set(snapshot.activities);
                            }
                        }
                    }
                    Err(accordance_api::Error::Closed { .. }) => break,
                    Err(accordance_api::Error::Server(error))
                        if error.code_name() == Some("NOT_FOUND") =>
                    {
                        match session.member_presence(had_input).await {
                            Ok(snapshot) => {
                                retry_input = false;
                                if *statuses.peek() != snapshot {
                                    statuses.set(snapshot);
                                }
                            }
                            Err(accordance_api::Error::Closed { .. }) => break,
                            Err(_) => retry_input = had_input,
                        }
                    }
                    Err(_) => retry_input = had_input,
                }
                sleep(crate::member_idle::POLL_INTERVAL).await;
            }
        }
    });

    let mut roster = members
        .read()
        .values()
        .filter(|member| member.name != DELETED_USER_NAME && !member.is_system_account())
        .map(|member| (member.name.to_lowercase(), member.id, member.name.clone()))
        .collect::<Vec<_>>();
    roster.sort_unstable();

    rsx! {
        aside {
            id: "server-members",
            class: if expanded { "members-sidebar expanded" } else { "members-sidebar" },
            aria_label: "Server members",
            div { class: "members-actions",
                button {
                    class: if settings_open { "icon-button selected" } else { "icon-button" },
                    aria_label: "Settings",
                    title: "Settings",
                    aria_pressed: settings_open,
                    onclick: move |_| on_settings.call(()),
                    Svg { icon: Icon::Gear }
                }
                div { class: "member-status-picker",
                    button {
                        class: "quiet member-status-button",
                        aria_label: "Status: {presence_mode_label(mode())}",
                        aria_haspopup: "dialog",
                        aria_expanded: status_open(),
                        onclick: move |_| {
                            status_error.set(None);
                            status_open.set(true);
                        },
                        span {
                            class: match mode() {
                                PresenceMode::Away => "member-status away",
                                PresenceMode::Offline => "member-status",
                                _ => "member-status online",
                            },
                        }
                        span { class: "member-status-label",
                            if mode() == PresenceMode::Offline { "Offline" }
                            else { "{presence_mode_label(mode())}" }
                        }
                    }
                }
                button {
                    class: "icon-button",
                    aria_label: "Sign out",
                    title: "Sign out",
                    onclick: move |_| on_sign_out.call(()),
                    Svg { icon: Icon::SignOut }
                }
            }
            header { class: "members-header",
                h3 { "Server members" }
                button {
                    class: "icon-button members-toggle",
                    aria_label: "Close server members",
                    onclick: move |_| on_close.call(()),
                    Svg { icon: Icon::Close }
                }
            }
            ul { class: "members-list",
                for (_, id, name) in roster {
                    {
                        let (class, label) = match statuses.read().get(&id).copied().unwrap_or_default() {
                            MemberStatus::Online => ("member-status online", "Online"),
                            MemberStatus::Away => ("member-status away", "Away from keyboard"),
                            MemberStatus::Offline => ("member-status", "Offline"),
                        };
                        let content = rsx! {
                            span { class, role: "img", aria_label: label, title: label }
                            span { class: "member-details",
                                span { class: "member-name", title: "{name}", "{name}" }
                                if let Some(activity) = activities.read().get(&id) {
                                    if let Some(game) = &activity.game {
                                        GameActivity { game: game.clone(), on_steam: activity.game_on_steam }
                                    } else if let Some(music) = &activity.music {
                                        span { class: "member-activity", title: "Listening to {music}", "Listening to {music}" }
                                    }
                                }
                            }
                        };
                        rsx! {
                            li { key: "{id}",
                                if connection.server.public_settings.direct_messages_enabled == Some(true)
                                    && id != connection.server.own_user_id
                                {
                                    button {
                                        class: "row",
                                        disabled: opening_dm,
                                        title: "Open direct message",
                                        onclick: move |_| on_dm.call(id),
                                        {content}
                                    }
                                } else {
                                    div { class: "row", {content} }
                                }
                            }
                        }
                    }
                }
            }
        }
        if status_open() {
            Modal { title: "Presence status", on_close: move |_| status_open.set(false),
                div { class: "member-status-options", role: "group", aria_label: "Presence options",
                    for option in [PresenceMode::Automatic, PresenceMode::Away, PresenceMode::Offline, PresenceMode::Dynamic] {
                        button {
                            class: if mode() == option { "row selected" } else { "row" },
                            disabled: changing(),
                            aria_pressed: mode() == option,
                            onclick: {
                                let session = connection.session.clone();
                                move |_| {
                                    if *changing.peek() { return; }
                                    let session = session.clone();
                                    changing.set(true);
                                    status_error.set(None);
                                    *change_generation.write() += 1;
                                    spawn(async move {
                                        let local = if option == PresenceMode::Dynamic {
                                            crate::member_activity::detect().await
                                        } else {
                                            MemberActivity::default()
                                        };
                                        match session.member_activity(false, local, Some(option)).await {
                                            Ok(snapshot) => {
                                                mode.set(snapshot.mode);
                                                statuses.set(snapshot.statuses);
                                                activities.set(snapshot.activities);
                                                status_open.set(false);
                                            }
                                            Err(accordance_api::Error::Server(error))
                                                if error.code_name() == Some("NOT_FOUND") =>
                                            {
                                                status_error.set(Some("This server needs to be updated to change presence status.".into()));
                                            }
                                            Err(_) => status_error.set(Some("Could not change your status.".into())),
                                        }
                                        changing.set(false);
                                    });
                                }
                            },
                            "{presence_mode_label(option)}"
                        }
                    }
                }
                p { class: "secondary",
                    if cfg!(target_arch = "wasm32") {
                        "Activity appears here when Accordance for Linux or Windows is signed in to this server with Dynamic selected."
                    } else {
                        "Dynamic shares your game while playing, or your Spotify track when no game is detected."
                    }
                }
                if mode() == PresenceMode::Dynamic {
                    p { role: "status",
                        if let Some(activity) = activities.read().get(&connection.server.own_user_id) {
                            if let Some(game) = &activity.game {
                                GameActivity { game: game.clone(), on_steam: activity.game_on_steam }
                            } else if let Some(music) = &activity.music {
                                "Listening to {music}"
                            }
                        } else {
                            "No game or Spotify track is being shared."
                        }
                    }
                }
                if let Some(error) = status_error() {
                    p { role: "alert", "{error}" }
                }
            }
        }
    }
}

#[component]
fn GameActivity(game: String, on_steam: bool) -> Element {
    const STEAM_ICON: &str = include_str!(concat!(env!("OUT_DIR"), "/steam-icon.txt"));
    rsx! {
        span { class: "member-game", title: "{game}",
            if on_steam {
                img { class: "member-game-icon", src: STEAM_ICON, alt: "Steam" }
            }
            span { class: "member-activity", "{game}" }
        }
    }
}

#[component]
fn EditDisplayName(
    connection: Connection,
    member: PublicUser,
    on_close: EventHandler<()>,
    on_save: EventHandler<String>,
) -> Element {
    let mut name = use_signal(|| member.name.clone());
    let mut busy = use_signal(|| false);
    let mut error = use_signal(|| None::<String>);
    let submit = use_callback(move |()| {
        let name = name().trim().to_owned();
        if busy() || name.is_empty() {
            return;
        }
        busy.set(true);
        error.set(None);
        let session = connection.session.clone();
        let member = member.clone();
        spawn(async move {
            let result = session.update_display_name(&member, &name).await;
            busy.set(false);
            match result {
                Ok(()) => on_save.call(name),
                Err(error_value) => error.set(Some(error_value.to_string())),
            }
        });
    });
    rsx! {
        Modal { title: "Edit display name", on_close,
            label { class: "field",
                "Display name"
                input {
                    value: "{name}",
                    maxlength: "24",
                    disabled: busy().then_some(true),
                    oninput: move |event| name.set(event.value()),
                    onkeydown: move |event| {
                        if event.key() == Key::Enter {
                            event.prevent_default();
                            submit.call(());
                        }
                    },
                }
            }
            if let Some(message) = error() {
                p { class: "error", role: "alert", "{message}" }
            }
            div { class: "dialog-actions",
                button { class: "quiet", onclick: move |_| on_close.call(()), "Cancel" }
                button {
                    class: "primary",
                    disabled: busy() || name.read().trim().is_empty(),
                    onclick: move |_| submit.call(()),
                    "Save name"
                }
            }
        }
    }
}

/// a dialog over the workspace; Escape or the close button dismisses it
#[component]
pub(crate) fn Modal(title: &'static str, on_close: EventHandler<()>, children: Element) -> Element {
    crate::escape::use_escape(on_close);

    rsx! {
        div {
            class: "backdrop",
            div { class: "dialog", role: "dialog", aria_modal: "true", aria_label: title,
                div { class: "dialog-header",
                    h2 { "{title}" }
                    button {
                        class: "icon-button",
                        aria_label: "Close",
                        autofocus: true,
                        onclick: move |_| on_close.call(()),
                        Svg { icon: Icon::Close }
                    }
                }
                {children}
            }
        }
    }
}

/// the screen share settings, as the React client's screen share dialog asks before a
/// desktop share: size, frame rate and bitrate
#[component]
fn ShareDialog(
    settings: ScreenShareSettings,
    on_cancel: EventHandler<()>,
    on_start: EventHandler<(ScreenShareSettings, Option<String>)>,
) -> Element {
    let mut chosen = use_signal(|| settings);
    let source = use_signal(|| None::<String>);
    let mut choose_first = use_signal(|| false);
    let share = chosen();
    let auto_bitrate_mbps = f64::from(share.automatic_bitrate_kbps()) / 1000.0;
    let mut bitrate_choices = vec![(
        "auto".to_owned(),
        format!("Auto · up to {auto_bitrate_mbps} Mb/s"),
    )];
    bitrate_choices.extend(ScreenShareSettings::BITRATES_KBPS.map(|kbps| {
        (
            kbps.to_string(),
            format!("Up to {} Mb/s", f64::from(kbps) / 1000.0),
        )
    }));
    let picker_note = if cfg!(target_arch = "wasm32") {
        "Your browser asks which screen, window or tab to share next."
    } else {
        "Your system asks which screen or window to share next."
    };

    rsx! {
        Modal { title: "Share your screen", on_close: on_cancel,
            if voice_engine::SCREEN_PICKER_IN_APP {
                SharePicker { source }
            }
            SettingPicker {
                label: "Resolution",
                current: chosen().height.to_string(),
                choices: ScreenShareSettings::HEIGHTS.into_iter()
                    .map(|height| (height.to_string(), format!("{height}p"))).collect::<Vec<_>>(),
                on_change: move |value: String| {
                    if let Ok(height) = value.parse() {
                        chosen.write().height = height;
                    }
                },
            }
            SettingPicker {
                label: "Frame rate",
                current: chosen().fps.to_string(),
                choices: ScreenShareSettings::FRAME_RATES.into_iter()
                    .map(|fps| (fps.to_string(), format!("{fps} fps"))).collect::<Vec<_>>(),
                on_change: move |value: String| {
                    if let Ok(fps) = value.parse() {
                        chosen.write().fps = fps;
                    }
                },
            }
            SettingPicker {
                label: "Bitrate",
                current: if share.automatic_bitrate { "auto".to_owned() } else { share.bitrate_kbps.to_string() },
                choices: bitrate_choices,
                on_change: move |value: String| {
                    if value == "auto" {
                        chosen.write().automatic_bitrate = true;
                    } else if let Ok(kbps) = value.parse() {
                        let mut settings = chosen.write();
                        settings.bitrate_kbps = kbps;
                        settings.automatic_bitrate = false;
                    }
                },
            }
            if voice_engine::SCREEN_AUDIO_SUPPORTED {
                SettingPicker {
                    label: "Sound",
                    current: chosen().audio.to_string(),
                    choices: vec![
                        ("false".to_owned(), "No sound".to_owned()),
                        ("true".to_owned(), if cfg!(target_arch = "wasm32") { "Share tab sound" } else { "Share computer sound" }.to_owned()),
                    ],
                    on_change: move |value: String| chosen.write().audio = value == "true",
                }
                if chosen().audio && cfg!(not(target_arch = "wasm32")) {
                    p { class: "secondary",
                        "Others hear every program on this computer except Accordance, even when you share one window."
                    }
                }
            }
            if !voice_engine::SCREEN_PICKER_IN_APP {
                p { class: "secondary", "{picker_note}" }
            }
            if choose_first() && source.read().is_none() {
                p { class: "error", role: "alert", "Choose a screen or window from the list first." }
            }
            div { class: "dialog-actions",
                button { class: "quiet", onclick: move |_| on_cancel.call(()), "Cancel" }
                button {
                    class: "primary",
                    onclick: move |_| {
                        if voice_engine::SCREEN_PICKER_IN_APP && source.read().is_none() {
                            choose_first.set(true);
                        } else {
                            on_start.call((chosen(), source()));
                        }
                    },
                    Svg { icon: Icon::Monitor }
                    "Share"
                }
            }
        }
    }
}

/// Screen or Window, then which one, where the system has no picker of its own
#[component]
fn SharePicker(mut source: Signal<Option<String>>) -> Element {
    let mut window = use_signal(|| false);
    let mut sources = use_resource(voice_engine::screen_sources);
    // the first screen starts chosen, so Share works straight away. A window never does:
    // sharing the wrong one could show something private
    use_effect(move || {
        let unchosen = source.read().is_none();
        if !window()
            && unchosen
            && let Some(found) = sources.read().as_ref()
            && let Some(screen) = found.iter().find(|found| !found.window)
        {
            source.set(Some(screen.id.clone()));
        }
    });

    let choices = sources.read().as_ref().map(|found| {
        found
            .iter()
            .filter(|found| found.window == window())
            .map(|found| (found.id.clone(), found.name.clone()))
            .collect::<Vec<_>>()
    });

    rsx! {
        SettingPicker {
            label: "Share",
            current: window().to_string(),
            choices: vec![
                ("false".to_owned(), "Screen".to_owned()),
                ("true".to_owned(), "Window".to_owned()),
            ],
            on_change: move |value: String| {
                let chosen = value == "true";
                if chosen != window() {
                    source.set(None);
                    window.set(chosen);
                }
            },
        }
        match choices {
            None => rsx! { p { class: "secondary", "Looking for screens and windows…" } },
            Some(choices) if choices.is_empty() => rsx! {
                p { class: "secondary",
                    if window() { "No open windows found." } else { "No screens found." }
                }
            },
            Some(choices) => rsx! {
                div { class: "field", role: "group",
                    aria_label: if window() { "Window to share" } else { "Screen to share" },
                    div { class: "setting-options",
                        for (id, name) in choices {
                            button {
                                key: "{id}",
                                r#type: "button",
                                aria_pressed: source.read().as_ref() == Some(&id),
                                onclick: move |_| source.set(Some(id.clone())),
                                "{name}"
                            }
                        }
                    }
                }
            },
        }
        button {
            class: "quiet",
            r#type: "button",
            onclick: move |_| {
                source.set(None);
                sources.restart();
            },
            "Refresh list"
        }
    }
}

/// A choice of microphone or speakers, including any saved device that is unavailable.
#[component]
pub(crate) fn DevicePicker(
    label: &'static str,
    devices: Option<Vec<AudioDevice>>,
    selected: Option<String>,
    disabled: bool,
    on_change: EventHandler<Option<String>>,
) -> Element {
    let loaded = devices.is_some();
    let devices = devices.unwrap_or_default();
    let current = selected.unwrap_or_default();
    let mut choices = Vec::with_capacity(devices.len() + 2);
    choices.push((String::new(), "System default".to_owned()));
    if !current.is_empty() && !devices.iter().any(|device| device.id == current) {
        let label = if loaded {
            "Saved device (unavailable)"
        } else {
            "Saved device"
        };
        choices.push((current.clone(), label.to_owned()));
    }
    choices.extend(devices.into_iter().map(|device| (device.id, device.name)));

    rsx! {
        SettingPicker {
            label,
            choices,
            current,
            disabled,
            on_change: move |id: String| on_change.call((!id.is_empty()).then_some(id)),
        }
    }
}

/// Blitz does not implement an HTML select. Use ordinary buttons on that renderer.
#[component]
fn CallTooltip(label: &'static str, children: Element) -> Element {
    rsx! {
        span { class: "call-tooltip",
            {children}
            span { class: "call-tooltip-label", aria_hidden: "true", "{label}" }
        }
    }
}

#[component]
pub(crate) fn SettingPicker(
    label: &'static str,
    choices: Vec<(String, String)>,
    current: String,
    #[props(default)] disabled: bool,
    on_change: EventHandler<String>,
) -> Element {
    #[cfg(all(
        feature = "native",
        not(feature = "desktop"),
        not(target_arch = "wasm32")
    ))]
    {
        let mut open = use_signal(|| false);
        let selected = choices.iter().find(|(id, _)| id == &current);
        let selected_name = selected.map_or("", |(_, name)| name.as_str());

        rsx! {
            div { class: "field", role: "group", aria_label: label,
                span { "{label}" }
                button {
                    class: "setting-menu",
                    r#type: "button",
                    disabled,
                    aria_expanded: open() && !disabled,
                    onclick: move |_| {
                        if !disabled {
                            open.toggle();
                        }
                    },
                    span { "{selected_name}" }
                    Svg { icon: Icon::ChevronDown, size: 16 }
                }
                if open() && !disabled {
                    div { class: "setting-options",
                        for (id, name) in choices {
                            button {
                                key: "{id}",
                                r#type: "button",
                                aria_pressed: id == current,
                                onclick: move |_| {
                                    open.set(false);
                                    on_change.call(id.clone());
                                },
                                "{name}"
                            }
                        }
                    }
                }
            }
        }
    }

    #[cfg(not(all(
        feature = "native",
        not(feature = "desktop"),
        not(target_arch = "wasm32")
    )))]
    rsx! {
        label { class: "field",
            "{label}"
            select {
                disabled,
                value: "{current}",
                onchange: move |event| on_change.call(event.value()),
                for (id, name) in choices {
                    option { key: "{id}", value: "{id}", selected: id == current, "{name}" }
                }
            }
        }
    }
}

#[component]
fn ClaimServer(
    connection: Connection,
    mut pending: Signal<bool>,
    on_claim: EventHandler<()>,
) -> Element {
    let mut token = use_signal(String::new);
    let mut error = use_signal(|| None::<String>);
    rsx! {
        form {
            class: "settings-card invite-form",
            aria_label: "Claim server",
            onsubmit: move |event| {
                event.prevent_default();
                if pending() || token.read().trim().is_empty() {
                    return;
                }
                let value = std::mem::take(&mut *token.write());
                pending.set(true);
                error.set(None);
                let session = connection.session.clone();
                spawn(async move {
                    let result = session.claim_ownership(value.trim()).await;
                    pending.set(false);
                    match result {
                        Ok(()) => on_claim.call(()),
                        Err(error_value) => error.set(Some(error_value.to_string())),
                    }
                });
            },
            h3 { "Claim server" }
            label { class: "field",
                "Setup token from the server logs"
                input {
                    r#type: "password",
                    value: "{token}",
                    autocomplete: "off",
                    disabled: pending().then_some(true),
                    oninput: move |event| token.set(event.value()),
                    onkeydown: crate::login::block_password_copy,
                }
            }
            if let Some(message) = error() {
                p { role: "alert", "{message}" }
            }
            button { class: "primary", r#type: "submit", disabled: pending() || token.read().trim().is_empty(),
                "Claim server"
            }
        }
    }
}

/// the update notice on the desktop (`update.rs`); nothing on the web, which the server
/// updates
#[component]
fn UpdateNoticeHere(in_call: bool) -> Element {
    #[cfg(not(target_arch = "wasm32"))]
    return rsx! { crate::update::UpdateNotice { in_call } };
    #[cfg(target_arch = "wasm32")]
    {
        let _ = in_call;
        rsx! {}
    }
}
