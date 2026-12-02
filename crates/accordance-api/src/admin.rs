//! Server administration calls for the app's Settings view. Each needs a permission the
//! server checks (MANAGE_SETTINGS, MANAGE_ROLES, ...); the app shows a page only to
//! members who hold it.

use crate::{Error, NO_INPUT, Session};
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

impl Session {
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
