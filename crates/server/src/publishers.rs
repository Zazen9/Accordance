//! Realtime events (`db/publishers.ts`): build the payload once and hand it to the
//! users it concerns.

use crate::{
    messages, permissions, queries, schema, settings,
    state::{AppState, events},
};
use serde_json::{Value, json};
use std::collections::HashSet;

/// `publishMessage`: the message to everyone online who can see the channel, and for a
/// root message, one more unread to everyone but its author
pub async fn publish_message(
    state: &AppState,
    message_id: i64,
    channel_id: i64,
    create: bool,
) -> Result<(), sqlx::Error> {
    let Some(message) = messages::get_message(state, message_id).await? else {
        return Ok(());
    };

    let audience = permissions::affected_online_user_ids(state, channel_id, "VIEW_CHANNEL").await?;
    let topic = if create {
        events::NEW_MESSAGE
    } else {
        events::MESSAGE_UPDATE
    };
    let author = message.get("userId").and_then(serde_json::Value::as_i64);
    let is_reply = !message
        .get("parentMessageId")
        .unwrap_or(&serde_json::Value::Null)
        .is_null();

    state.pubsub.publish_for(audience.clone(), topic, message);

    if is_reply {
        return Ok(());
    }

    let others: Vec<i64> = audience
        .into_iter()
        .filter(|id| Some(*id) != author)
        .collect();

    if !others.is_empty() {
        state.pubsub.publish_for(
            others,
            events::CHANNEL_READ_STATES_DELTA,
            json!({ "channelId": channel_id, "delta": 1 }),
        );
    }

    Ok(())
}

/// `publishDirectMessageConversation`: one conversation's state, to that participant
pub async fn publish_dm_conversation(
    state: &AppState,
    user_id: i64,
    channel_id: i64,
) -> Result<(), sqlx::Error> {
    let conversation = queries::get_direct_message_conversations(&state.pool, user_id)
        .await?
        .into_iter()
        .find(|c| c.get("channelId").and_then(serde_json::Value::as_i64) == Some(channel_id));

    if let Some(conversation) = conversation {
        state
            .pubsub
            .publish_for(vec![user_id], events::DM_CONVERSATION_UPDATE, conversation);
    }

    Ok(())
}

/// `publishChannelPermissions`: each user's resolved channel permissions, to them
pub async fn publish_channel_permissions(
    state: &AppState,
    user_ids: &[i64],
) -> Result<(), sqlx::Error> {
    for user_id in user_ids {
        let permissions = queries::get_all_channel_user_permissions(&state.pool, *user_id).await?;
        state.pubsub.publish_for(
            vec![*user_id],
            events::CHANNEL_PERMISSIONS_UPDATE,
            permissions,
        );
    }

    Ok(())
}

/// Publish visibility transitions and refreshed permissions to their recipients.
pub async fn publish_channel_access_change(
    state: &AppState,
    channel_id: i64,
    before: Vec<i64>,
) -> Result<(), sqlx::Error> {
    let after = permissions::affected_online_user_ids(state, channel_id, "VIEW_CHANNEL").await?;
    let before_set: HashSet<_> = before.iter().copied().collect();
    let after_set: HashSet<_> = after.iter().copied().collect();
    let gained: Vec<_> = after
        .iter()
        .copied()
        .filter(|id| !before_set.contains(id))
        .collect();
    let lost: Vec<_> = before
        .iter()
        .copied()
        .filter(|id| !after_set.contains(id))
        .collect();
    if !gained.is_empty()
        && let Some(row) = sqlx::query("SELECT * FROM channels WHERE id = ?")
            .bind(channel_id)
            .fetch_optional(&state.pool)
            .await?
    {
        state.pubsub.publish_for(
            gained.clone(),
            events::CHANNEL_CREATE,
            Value::Object(schema::row("channels", &row)),
        );
        sync_voice_state_for_viewers(state, channel_id, &gained, true);
    }
    if !lost.is_empty() {
        state.pubsub.publish_for(
            lost.clone(),
            events::CHANNEL_DELETE,
            Value::from(channel_id),
        );
        sync_voice_state_for_viewers(state, channel_id, &lost, false);
    }
    let mut affected = before;
    affected.extend(after.into_iter().filter(|id| !before_set.contains(id)));
    publish_channel_permissions(state, &affected).await
}

/// `publishSettings`: the public settings, to everyone.
pub async fn publish_settings(state: &AppState) -> Result<(), sqlx::Error> {
    let settings = settings::get(state).await?;
    state.pubsub.publish(
        events::SERVER_SETTINGS_UPDATE,
        settings::public(state, &settings),
    );
    Ok(())
}

/// `publishUser` (`getPublicUserById`): one member's public profile, without presence
pub async fn publish_user(
    state: &AppState,
    user_id: i64,
    topic: &'static str,
) -> Result<(), sqlx::Error> {
    let settings = crate::settings::get(state).await?;
    let user = queries::get_public_users(state, &settings)
        .await?
        .into_iter()
        .find(|user| user.get("id").and_then(Value::as_i64) == Some(user_id));

    if let Some(mut user) = user {
        user.remove("_identity");
        state.pubsub.publish(topic, Value::Object(user));
    }

    Ok(())
}

/// `publishChannelListChange`: after a member's roles change, the channels they can now
/// see appear, the ones they lost go away, and their channel permissions are resent
pub async fn publish_channel_list_change(
    state: &AppState,
    user_id: i64,
    before: Vec<i64>,
) -> Result<(), sqlx::Error> {
    let after = queries::get_channels_for_user(&state.pool, user_id).await?;
    let before_set: HashSet<i64> = before.iter().copied().collect();
    let after_ids: HashSet<i64> = after
        .iter()
        .filter_map(|c| c.get("id").and_then(Value::as_i64))
        .collect();

    for channel in after {
        if let Some(id) = channel
            .get("id")
            .and_then(Value::as_i64)
            .filter(|id| !before_set.contains(id))
        {
            state
                .pubsub
                .publish_for(vec![user_id], events::CHANNEL_CREATE, channel);
            sync_voice_state_for_viewers(state, id, &[user_id], true);
        }
    }

    for id in before {
        if !after_ids.contains(&id) {
            state
                .pubsub
                .publish_for(vec![user_id], events::CHANNEL_DELETE, Value::from(id));
            sync_voice_state_for_viewers(state, id, &[user_id], false);
        }
    }

    publish_channel_permissions(state, &[user_id]).await
}

/// `syncVoiceStateForViewers`: someone who gains sight of a channel is told who is in
/// its call; someone who loses it is told they all left. Members are left alone
pub fn sync_voice_state_for_viewers(
    state: &AppState,
    channel_id: i64,
    user_ids: &[i64],
    can_view: bool,
) {
    let Some(runtime) = state.voice.runtime(channel_id) else {
        return;
    };

    let members = runtime.user_ids();
    let targets: Vec<i64> = user_ids
        .iter()
        .copied()
        .filter(|id| !members.contains(id))
        .collect();

    if targets.is_empty() {
        return;
    }

    if can_view {
        state.pubsub.publish_for(
            targets.clone(),
            events::VOICE_CHANNEL_STATE_UPDATE,
            json!({ "channelId": channel_id, "state": { "activeSince": runtime.voice_map_entry()["activeSince"] } }),
        );
    }

    for member in members {
        if can_view {
            state.pubsub.publish_for(
                targets.clone(),
                events::USER_JOIN_VOICE,
                json!({ "channelId": channel_id, "userId": member, "state": runtime.user_state(member) }),
            );
        } else {
            state.pubsub.publish_for(
                targets.clone(),
                events::USER_LEAVE_VOICE,
                json!({ "channelId": channel_id, "userId": member }),
            );
        }
    }
}
