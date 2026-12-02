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

impl Session {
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
