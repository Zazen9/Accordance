//! Server administration calls for the app's Settings view. Each needs a permission the
//! server checks (MANAGE_SETTINGS, MANAGE_ROLES, ...); the app shows a page only to
//! members who hold it.

use crate::{
    Error, NO_INPUT, Session,
    types::{ChannelType, MessageFile},
};
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value, json};

/// `others.getSettings`: the general settings an owner edits (MANAGE_SETTINGS). Storage
/// settings and the logo are read elsewhere
#[derive(Debug, Clone, Default, PartialEq, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct GeneralSettings {
    pub name: String,
    pub description: Option<String>,
    pub allow_new_users: bool,
    pub only_ask_for_password_on_first_join: bool,
    pub direct_messages_enabled: bool,
    pub enable_search: bool,
    pub enable_link_previews: bool,
    pub show_welcome_dialog: bool,
    pub web_rtc_simulcast_enabled: bool,
    pub show_share_diagnostics: bool,
    /// the join password, kept in plain text by the server so owners can see it
    pub password: Option<String>,
}

/// `invites.getAll`: an invite with who made it and the role it grants
#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Invite {
    pub id: i64,
    pub code: String,
    /// 0 or none for unlimited
    pub max_uses: Option<i64>,
    pub uses: i64,
    /// milliseconds since 1970; none for never
    pub expires_at: Option<i64>,
    pub created_at: i64,
    pub creator: InviteCreator,
    pub role: Option<InviteRole>,
}

#[derive(Debug, Clone, PartialEq, Deserialize)]
pub struct InviteCreator {
    pub id: i64,
    pub name: String,
}

#[derive(Debug, Clone, PartialEq, Deserialize)]
pub struct InviteRole {
    pub id: i64,
    pub name: String,
    pub color: String,
}

/// `invites.add`: 0 uses for unlimited, no expiry for never, an optional role to grant
/// and an optional code (4 to 64 letters, digits, `_` or `-`; random when absent)
#[derive(Debug, Clone, Default, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct NewInvite {
    pub max_uses: i64,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub expires_at: Option<i64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub role_id: Option<i64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub code: Option<String>,
}

/// `roles.getAll` (MANAGE_ROLES)
#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RoleDetails {
    pub id: i64,
    pub name: String,
    pub color: String,
    pub is_persistent: bool,
    pub is_default: bool,
    pub storage_quota_override_enabled: bool,
    /// bytes, used when the override is on
    pub storage_space_quota: i64,
    #[serde(default)]
    pub permissions: Vec<String>,
}

/// `roles.update`: every field, as the server expects them all
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RoleUpdate {
    pub role_id: i64,
    pub name: String,
    pub color: String,
    pub permissions: Vec<String>,
    pub storage_quota_override_enabled: bool,
    pub storage_space_quota: i64,
}

/// `users.getAll` (MANAGE_USERS): a member as the moderation list shows them
#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AdminMember {
    pub id: i64,
    pub name: String,
    pub banned: bool,
    pub ban_reason: Option<String>,
    pub created_at: i64,
    pub last_login_at: Option<i64>,
    #[serde(default)]
    pub role_ids: Vec<i64>,
    /// open connections right now
    #[serde(default)]
    pub session_count: i64,
}

/// `users.getSessions`: one open connection of a member. The address needs
/// VIEW_USER_SENSITIVE_DATA and is empty otherwise
#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MemberSession {
    pub id: String,
    pub connected_at: i64,
    pub last_active_at: i64,
    pub ip: Option<String>,
    pub os: Option<String>,
    pub device: Option<String>,
    pub browser: Option<String>,
    pub desktop_version: Option<String>,
    pub voice_channel_id: Option<i64>,
}

/// `emojis.getAll`: a server emoji, its image (a signed link where the server signs
/// assets; [`Session::message_file_url`]) and who added it
#[derive(Debug, Clone, Deserialize)]
pub struct EmojiDetails {
    pub id: i64,
    pub name: String,
    pub file: MessageFile,
    pub user: EmojiCreator,
}

#[derive(Debug, Clone, Deserialize)]
pub struct EmojiCreator {
    pub id: i64,
    pub name: String,
}

/// `others.getStorageSettings` (MANAGE_STORAGE): the storage settings, keyed as the
/// server names them (`storageQuota`, ...; sizes in bytes), and the disk they live on
#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct StorageOverview {
    pub storage_settings: Map<String, Value>,
    pub disk_metrics: DiskMetrics,
}

/// bytes on the data folder's disk
#[derive(Debug, Clone, Copy, PartialEq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DiskMetrics {
    pub total_space: i64,
    pub used_space: i64,
    pub free_space: i64,
    /// what Accordance's own files take
    pub accordance_used_space: i64,
}

/// one row of a channel's permission overrides: a role's or a member's setting for
/// one channel permission (`VIEW_CHANNEL`, `SEND_MESSAGES`, `JOIN`, `SPEAK`,
/// `SHARE_SCREEN`, `WEBCAM`)
#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PermissionOverride {
    #[serde(default)]
    pub role_id: Option<i64>,
    #[serde(default)]
    pub user_id: Option<i64>,
    pub permission: String,
    pub allow: bool,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
struct ChannelPermissionLists {
    role_permissions: Vec<PermissionOverride>,
    user_permissions: Vec<PermissionOverride>,
}

/// whose override: a role or one member
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum OverrideTarget {
    Role(i64),
    Member(i64),
}

impl OverrideTarget {
    fn input(self, channel_id: i64) -> Value {
        match self {
            OverrideTarget::Role(id) => json!({ "channelId": channel_id, "roleId": id }),
            OverrideTarget::Member(id) => json!({ "channelId": channel_id, "userId": id }),
        }
    }
}

impl Session {
    /// MANAGE_CHANNEL_PERMISSIONS: every override row of a channel
    pub async fn channel_permissions(
        &self,
        channel_id: i64,
    ) -> Result<Vec<PermissionOverride>, Error> {
        let lists: ChannelPermissionLists = self
            .client
            .query(
                "channels.getPermissions",
                Some(json!({ "channelId": channel_id })),
            )
            .await?;
        Ok(lists
            .role_permissions
            .into_iter()
            .chain(lists.user_permissions)
            .collect())
    }

    /// sets a target's override: the permissions named are allowed, the rest denied.
    /// `create` adds a new target with nothing allowed
    pub async fn set_channel_permissions(
        &self,
        channel_id: i64,
        target: OverrideTarget,
        allowed: &[String],
        create: bool,
    ) -> Result<(), Error> {
        let mut input = target.input(channel_id);
        input["permissions"] = json!(allowed);
        if create {
            input["isCreate"] = json!(true);
        }
        self.client
            .mutation::<Value>("channels.updatePermissions", Some(input))
            .await?;
        Ok(())
    }

    /// removes a target's override, so the role's or member's usual rights apply again
    pub async fn remove_channel_permissions(
        &self,
        channel_id: i64,
        target: OverrideTarget,
    ) -> Result<(), Error> {
        self.client
            .mutation::<Value>("channels.deletePermissions", Some(target.input(channel_id)))
            .await?;
        Ok(())
    }

    /// MANAGE_CHANNELS: a channel at the end of a category; answers its id
    pub async fn create_channel(
        &self,
        kind: ChannelType,
        name: &str,
        category_id: i64,
    ) -> Result<i64, Error> {
        self.client
            .mutation(
                "channels.add",
                Some(json!({ "type": kind, "name": name, "categoryId": category_id })),
            )
            .await
    }

    /// only the values given change; `topic: Some(None)` clears the topic
    pub async fn update_channel(
        &self,
        channel_id: i64,
        name: Option<&str>,
        topic: Option<Option<&str>>,
        private: Option<bool>,
    ) -> Result<(), Error> {
        let mut input = json!({ "channelId": channel_id });
        if let Some(name) = name {
            input["name"] = json!(name);
        }
        if let Some(topic) = topic {
            input["topic"] = json!(topic);
        }
        if let Some(private) = private {
            input["private"] = json!(private);
        }
        self.client
            .mutation::<Value>("channels.update", Some(input))
            .await?;
        Ok(())
    }

    pub async fn delete_channel(&self, channel_id: i64) -> Result<(), Error> {
        self.client
            .mutation::<Value>("channels.delete", Some(json!({ "channelId": channel_id })))
            .await?;
        Ok(())
    }

    /// the category's channels in their new order (channels from elsewhere move in)
    pub async fn reorder_channels(
        &self,
        category_id: i64,
        channel_ids: &[i64],
    ) -> Result<(), Error> {
        self.client
            .mutation::<Value>(
                "channels.reorder",
                Some(json!({ "categoryId": category_id, "channelIds": channel_ids })),
            )
            .await?;
        Ok(())
    }

    /// MANAGE_CATEGORIES; answers the new category's id
    pub async fn create_category(&self, name: &str) -> Result<i64, Error> {
        self.client
            .mutation("categories.add", Some(json!({ "name": name })))
            .await
    }

    pub async fn rename_category(&self, category_id: i64, name: &str) -> Result<(), Error> {
        self.client
            .mutation::<Value>(
                "categories.update",
                Some(json!({ "categoryId": category_id, "name": name })),
            )
            .await?;
        Ok(())
    }

    /// deletes the category and every channel in it
    pub async fn delete_category(&self, category_id: i64) -> Result<(), Error> {
        self.client
            .mutation::<Value>(
                "categories.delete",
                Some(json!({ "categoryId": category_id })),
            )
            .await?;
        Ok(())
    }

    pub async fn reorder_categories(&self, category_ids: &[i64]) -> Result<(), Error> {
        self.client
            .mutation::<Value>(
                "categories.reorder",
                Some(json!({ "categoryIds": category_ids })),
            )
            .await?;
        Ok(())
    }

    pub async fn storage_overview(&self) -> Result<StorageOverview, Error> {
        self.client
            .query("others.getStorageSettings", NO_INPUT)
            .await
    }

    /// MANAGE_EMOJIS
    pub async fn emojis(&self) -> Result<Vec<EmojiDetails>, Error> {
        self.client.query("emojis.getAll", NO_INPUT).await
    }

    /// `emojis.add` with one uploaded image ([`Session::upload_file`]). The server
    /// lowercases the name, turns spaces into `_`, trims it to 24 characters and adds
    /// `_1`, `_2` ... when it is taken
    pub async fn add_emoji(&self, file_id: &str, name: &str) -> Result<(), Error> {
        self.client
            .mutation::<Value>(
                "emojis.add",
                Some(json!([{ "fileId": file_id, "name": name }])),
            )
            .await?;
        Ok(())
    }

    pub async fn rename_emoji(&self, emoji_id: i64, name: &str) -> Result<(), Error> {
        self.client
            .mutation::<Value>(
                "emojis.update",
                Some(json!({ "emojiId": emoji_id, "name": name })),
            )
            .await?;
        Ok(())
    }

    pub async fn delete_emoji(&self, emoji_id: i64) -> Result<(), Error> {
        self.client
            .mutation::<Value>("emojis.delete", Some(json!({ "emojiId": emoji_id })))
            .await?;
        Ok(())
    }

    pub async fn admin_members(&self) -> Result<Vec<AdminMember>, Error> {
        self.client.query("users.getAll", NO_INPUT).await
    }

    pub async fn member_sessions(&self, user_id: i64) -> Result<Vec<MemberSession>, Error> {
        self.client
            .query("users.getSessions", Some(json!({ "userId": user_id })))
            .await
    }

    /// closes one of a member's connections; the reason is shown to them
    pub async fn disconnect_member_session(
        &self,
        user_id: i64,
        session_id: &str,
        reason: Option<&str>,
    ) -> Result<(), Error> {
        let mut input = json!({ "userId": user_id, "sessionId": session_id });
        if let Some(reason) = reason.filter(|reason| !reason.is_empty()) {
            input["reason"] = json!(reason);
        }
        self.client
            .mutation::<Value>("users.disconnectSession", Some(input))
            .await?;
        Ok(())
    }

    /// `users.kick` or `users.ban`, with an optional reason the member sees
    pub async fn remove_member(
        &self,
        user_id: i64,
        ban: bool,
        reason: Option<&str>,
    ) -> Result<(), Error> {
        let mut input = json!({ "userId": user_id });
        if let Some(reason) = reason.filter(|reason| !reason.is_empty()) {
            input["reason"] = json!(reason);
        }
        let path = if ban { "users.ban" } else { "users.kick" };
        self.client.mutation::<Value>(path, Some(input)).await?;
        Ok(())
    }

    pub async fn unban_member(&self, user_id: i64) -> Result<(), Error> {
        self.client
            .mutation::<Value>("users.unban", Some(json!({ "userId": user_id })))
            .await?;
        Ok(())
    }

    /// Permanently remove an account and its data. Older servers also honor `wipe: true`.
    pub async fn delete_member(&self, user_id: i64) -> Result<(), Error> {
        self.client
            .mutation::<Value>(
                "users.delete",
                Some(json!({ "userId": user_id, "wipe": true })),
            )
            .await?;
        Ok(())
    }

    pub async fn transfer_ownership(&self, user_id: i64) -> Result<(), Error> {
        self.client
            .mutation::<Value>(
                "users.transferOwnership",
                Some(json!({ "userId": user_id })),
            )
            .await?;
        Ok(())
    }

    pub async fn roles(&self) -> Result<Vec<RoleDetails>, Error> {
        self.client.query("roles.getAll", NO_INPUT).await
    }

    /// a "New Role" without permissions; answers its id
    pub async fn create_role(&self) -> Result<i64, Error> {
        self.client.mutation("roles.add", NO_INPUT).await
    }

    pub async fn update_role(&self, update: &RoleUpdate) -> Result<(), Error> {
        self.client
            .mutation::<Value>("roles.update", Some(update))
            .await?;
        Ok(())
    }

    pub async fn delete_role(&self, role_id: i64) -> Result<(), Error> {
        self.client
            .mutation::<Value>("roles.delete", Some(json!({ "roleId": role_id })))
            .await?;
        Ok(())
    }

    pub async fn set_default_role(&self, role_id: i64) -> Result<(), Error> {
        self.client
            .mutation::<Value>("roles.setDefault", Some(json!({ "roleId": role_id })))
            .await?;
        Ok(())
    }

    /// `users.addRole` / `users.removeRole`
    pub async fn set_member_role(
        &self,
        user_id: i64,
        role_id: i64,
        give: bool,
    ) -> Result<(), Error> {
        let path = if give {
            "users.addRole"
        } else {
            "users.removeRole"
        };
        self.client
            .mutation::<Value>(path, Some(json!({ "userId": user_id, "roleId": role_id })))
            .await?;
        Ok(())
    }

    /// MANAGE_INVITES
    pub async fn invites(&self) -> Result<Vec<Invite>, Error> {
        self.client.query("invites.getAll", NO_INPUT).await
    }

    pub async fn create_invite(&self, invite: &NewInvite) -> Result<(), Error> {
        self.client
            .mutation::<Value>("invites.add", Some(invite))
            .await?;
        Ok(())
    }

    pub async fn delete_invite(&self, invite_id: i64) -> Result<(), Error> {
        self.client
            .mutation::<Value>("invites.delete", Some(json!({ "inviteId": invite_id })))
            .await?;
        Ok(())
    }

    pub async fn get_settings(&self) -> Result<GeneralSettings, Error> {
        self.client.query("others.getSettings", NO_INPUT).await
    }

    /// `others.updateSettings` with only the changed values, keyed as the server names
    /// them (`allowNewUsers`, `description`, ...)
    pub async fn update_settings(&self, values: Map<String, Value>) -> Result<(), Error> {
        self.client
            .mutation::<Value>("others.updateSettings", Some(Value::Object(values)))
            .await?;
        Ok(())
    }
}
