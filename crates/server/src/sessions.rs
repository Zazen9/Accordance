//! Metadata retained only while a joined WebSocket is open.

use regex::Regex;
use serde::Serialize;
use std::{net::IpAddr, sync::LazyLock};

#[derive(Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SessionDetails {
    pub id: String,
    #[serde(skip)]
    pub token_version: i64,
    pub connected_at: i64,
    pub last_active_at: i64,
    pub voice_channel_id: Option<i64>,
    pub ip: Option<IpAddr>,
    // Live geolocation needs an external lookup and is deferred to the login-history work.
    pub location: Option<()>,
    os: Option<String>,
    device: Option<String>,
    browser: Option<String>,
    user_agent: Option<String>,
    client_version: Option<String>,
    desktop_version: Option<String>,
}

impl SessionDetails {
    pub fn new(
        ip: IpAddr,
        user_agent: Option<&str>,
        client_version: Option<String>,
        token_version: i64,
    ) -> Self {
        let user_agent = user_agent.filter(|agent| !agent.is_empty());
        let agent = user_agent.unwrap_or_default();
        let (os, device, browser) = describe_agent(agent);
        static DESKTOP: LazyLock<Regex> =
            LazyLock::new(|| Regex::new(r"accordance-app/([A-Za-z0-9_.-]{1,32})").unwrap());
        let desktop_version = DESKTOP.captures(agent).map(|capture| capture[1].to_owned());
        let now = crate::db::now_millis();

        Self {
            id: uuid::Uuid::now_v7().to_string(),
            token_version,
            connected_at: now,
            last_active_at: now,
            voice_channel_id: None,
            ip: Some(ip.to_canonical()),
            location: None,
            os,
            device,
            browser,
            user_agent: user_agent.map(str::to_owned),
            client_version,
            desktop_version,
        }
    }
}

/// Common browser and desktop user agents. Unknown fields stay null.
fn describe_agent(agent: &str) -> (Option<String>, Option<String>, Option<String>) {
    if agent.is_empty() {
        return (None, None, None);
    }

    let version = |marker: &str| {
        let tail = agent.split_once(marker)?.1;
        let value = tail
            .split(|c: char| !c.is_ascii_digit() && c != '.' && c != '_')
            .next()?;
        (!value.is_empty()).then(|| value.replace('_', "."))
    };
    let label = |name: &str, version: Option<String>| {
        Some(version.map_or_else(|| name.to_owned(), |version| format!("{name} {version}")))
    };
    let apple_mobile = ["iPhone", "iPad", "iPod"]
        .into_iter()
        .find(|model| agent.contains(model));
    let android = agent.contains("Android");
    let os = if apple_mobile.is_some() {
        label("iOS", version("OS "))
    } else if android {
        label("Android", version("Android "))
    } else if let Some(nt) = version("Windows NT ") {
        let version = match nt.as_str() {
            "10.0" => "10",
            "6.3" => "8.1",
            "6.2" => "8",
            "6.1" => "7",
            "6.0" => "Vista",
            "5.1" => "XP",
            _ => &nt,
        };
        label("Windows", Some(version.to_owned()))
    } else if agent.contains("Macintosh") {
        label("macOS", version("Mac OS X "))
    } else if agent.contains("CrOS") {
        label(
            "Chromium OS",
            agent
                .split("CrOS ")
                .nth(1)
                .and_then(|tail| tail.split_whitespace().nth(1))
                .map(|value| value.trim_end_matches(')').to_owned()),
        )
    } else if agent.contains("Linux") {
        label("Linux", None)
    } else {
        None
    };

    let device = if let Some(model) = apple_mobile {
        Some(format!("Apple {model}"))
    } else if android {
        static ANDROID_MODEL: LazyLock<Regex> = LazyLock::new(|| {
            Regex::new(r"Android [^;)]+;\s*([^;)]+?)(?: Build/[^;)]+)?[;)]").unwrap()
        });
        ANDROID_MODEL
            .captures(agent)
            .and_then(|capture| capture.get(1))
            .map(|model| model.as_str().trim())
            .filter(|model| !model.is_empty())
            .map(|model| {
                if model.starts_with("Pixel") {
                    format!("Google {model}")
                } else if model.starts_with("SM-") {
                    format!("Samsung {model}")
                } else {
                    model.to_owned()
                }
            })
    } else {
        Some("Desktop".to_owned())
    };

    let browser = [
        ("Electron/", "Electron"),
        ("EdgiOS/", "Edge"),
        ("EdgA/", "Edge"),
        ("Edg/", "Edge"),
        ("OPR/", "Opera"),
        ("SamsungBrowser/", "Samsung Internet"),
        ("CriOS/", "Mobile Chrome"),
        (
            "Chrome/",
            if agent.contains("Mobile") {
                "Mobile Chrome"
            } else {
                "Chrome"
            },
        ),
        ("FxiOS/", "Mobile Firefox"),
        (
            "Firefox/",
            if agent.contains("Mobile") {
                "Mobile Firefox"
            } else {
                "Firefox"
            },
        ),
    ]
    .into_iter()
    .find_map(|(marker, name)| version(marker).and_then(|value| label(name, Some(value))))
    .or_else(|| {
        if agent.contains("Safari/") {
            label(
                if apple_mobile.is_some() {
                    "Mobile Safari"
                } else {
                    "Safari"
                },
                version("Version/"),
            )
        } else {
            None
        }
    });

    (os, device, browser)
}
