//! Server administration calls for the app's Settings view. Each needs a permission the
//! server checks (MANAGE_SETTINGS, MANAGE_ROLES, ...); the app shows a page only to
//! members who hold it.

use crate::{Error, NO_INPUT, Session};
use serde::Deserialize;
use serde_json::{Map, Value};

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

impl Session {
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
