//! Runtime rate-limit settings and bounded fixed-window counters.

use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::{
    collections::HashMap,
    hash::Hash,
    net::IpAddr,
    sync::{Mutex, RwLock},
    time::{Duration, Instant},
};

const DAY_MS: u64 = 86_400_000;

#[derive(Clone, Copy, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Window {
    pub max_requests: u32,
    pub window_ms: u64,
}

impl Window {
    const fn new(max_requests: u32, window_ms: u64) -> Self {
        Self {
            max_requests,
            window_ms,
        }
    }

    fn valid(self, minimum: u32) -> bool {
        (minimum..=100_000).contains(&self.max_requests) && valid_duration(self.window_ms)
    }
}

fn valid_duration(ms: u64) -> bool {
    (1000..=DAY_MS).contains(&ms)
}

#[derive(Clone, Copy, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Lockout {
    pub max_failures: u32,
    pub window_ms: u64,
    pub block_ms: u64,
    pub max_block_ms: u64,
}

#[derive(Clone, Copy, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
struct Overrides {
    login: Window,
    join_server: Window,
    use_secret_token: Window,
    password: Window,
    send_message: Window,
    search: Window,
    signal_typing: Window,
    join_voice_channel: Window,
    voice_reaction: Window,
    voice_state: Window,
    voice_stream: Window,
    media_proxy: Window,
}

impl Overrides {
    fn windows(self) -> [Window; 12] {
        [
            self.login,
            self.join_server,
            self.use_secret_token,
            self.password,
            self.send_message,
            self.search,
            self.signal_typing,
            self.join_voice_channel,
            self.voice_reaction,
            self.voice_state,
            self.voice_stream,
            self.media_proxy,
        ]
    }
}

#[derive(Clone, Copy, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RateLimitSettings {
    enabled: bool,
    global: Window,
    overrides: Overrides,
    pub login_lockout: Lockout,
}

impl Default for RateLimitSettings {
    fn default() -> Self {
        Self {
            enabled: true,
            global: Window::new(120, 60_000),
            overrides: Overrides {
                // 9 rather than the reference's 5 (the user's call): a few mistyped passwords and
                // reconnects should not lock someone out for a minute
                login: Window::new(9, 60_000),
                join_server: Window::new(5, 60_000),
                use_secret_token: Window::new(2, 120_000),
                password: Window::new(5, 60_000),
                send_message: Window::new(15, 60_000),
                search: Window::new(15, 60_000),
                signal_typing: Window::new(40, 5_000),
                join_voice_channel: Window::new(20, 60_000),
                voice_reaction: Window::new(20, 30_000),
                voice_state: Window::new(300, 60_000),
                voice_stream: Window::new(200, 60_000),
                media_proxy: Window::new(1000, 60_000),
            },
            login_lockout: Lockout {
                max_failures: 20,
                window_ms: 900_000,
                block_ms: 900_000,
                max_block_ms: DAY_MS,
            },
        }
    }
}

impl RateLimitSettings {
    fn load(stored: Option<&str>) -> Self {
        let defaults = Self::default();
        let Some(stored) = stored.and_then(|stored| serde_json::from_str(stored).ok()) else {
            return defaults;
        };
        let mut merged = serde_json::to_value(defaults).expect("serializable settings");
        merge(&mut merged, stored);
        serde_json::from_value::<Self>(merged)
            .ok()
            .filter(|settings| settings.valid())
            .unwrap_or(defaults)
    }

    pub fn valid(self) -> bool {
        let lockout = self.login_lockout;
        self.global.valid(20)
            && self
                .overrides
                .windows()
                .into_iter()
                .all(|window| window.valid(1))
            && (1..=100_000).contains(&lockout.max_failures)
            && [lockout.window_ms, lockout.block_ms, lockout.max_block_ms]
                .into_iter()
                .all(valid_duration)
    }

    pub fn login_window(self) -> Window {
        self.overrides.login
    }

    fn procedure_window(self, path: &str) -> Window {
        let limits = self.overrides;
        match path {
            "others.joinServer" => limits.join_server,
            "others.useSecretToken" => limits.use_secret_token,
            "users.updatePassword" | "users.deleteOwn" => limits.password,
            "messages.send" | "messages.edit" => limits.send_message,
            "messages.search" => limits.search,
            "messages.signalTyping" => limits.signal_typing,
            "voice.join" | "voice.ring" => limits.join_voice_channel,
            "voice.sendReaction" => limits.voice_reaction,
            "voice.updateState" | "voice.closeProducer" => limits.voice_state,
            "voice.produce"
            | "voice.consume"
            | "voice.setConsumerPaused"
            | "voice.setConsumerQuality" => limits.voice_stream,
            _ => self.global,
        }
    }
}

fn merge(base: &mut Value, stored: Value) {
    if let (Some(base), Value::Object(stored)) = (base.as_object_mut(), &stored) {
        for (key, value) in stored {
            if let Some(target) = base.get_mut(key) {
                merge(target, value.clone());
            }
        }
    } else {
        *base = stored;
    }
}

pub struct RateLimits {
    enabled_in_config: bool,
    settings: RwLock<RateLimitSettings>,
    // Serialize the database write and publication without holding a settings lock over I/O.
    pub updates: tokio::sync::Semaphore,
    procedures: FixedWindow<(String, i64)>,
    upload: FixedWindow<IpAddr>,
    media_proxy: FixedWindow<IpAddr>,
}

#[derive(Clone, Copy)]
pub enum HttpLimit {
    Upload,
    MediaProxy,
}

impl RateLimits {
    pub fn new(enabled_in_config: bool, stored: Option<&str>) -> Self {
        Self {
            enabled_in_config,
            settings: RwLock::new(RateLimitSettings::load(stored)),
            updates: tokio::sync::Semaphore::new(1),
            procedures: FixedWindow::new(100_000),
            upload: FixedWindow::new(10_000),
            media_proxy: FixedWindow::new(10_000),
        }
    }

    pub fn enabled_in_config(&self) -> bool {
        self.enabled_in_config
    }

    pub fn settings(&self) -> RateLimitSettings {
        *self.settings.read().unwrap()
    }

    pub fn active(&self) -> Option<RateLimitSettings> {
        let settings = self.settings();
        (self.enabled_in_config && settings.enabled).then_some(settings)
    }

    pub fn publish(&self, settings: RateLimitSettings) {
        *self.settings.write().unwrap() = settings;
    }

    pub fn check_procedure(&self, path: &str, user_id: i64) -> Result<(), Duration> {
        if let Some(settings) = self.active() {
            self.procedures.check(
                (path.to_owned(), user_id),
                settings.procedure_window(path),
                Instant::now(),
            )?;
        }
        Ok(())
    }

    pub fn check_http(&self, route: HttpLimit, ip: IpAddr) -> Result<(), Duration> {
        if let Some(settings) = self.active() {
            let (limiter, window) = match route {
                HttpLimit::Upload => (&self.upload, settings.global),
                HttpLimit::MediaProxy => (&self.media_proxy, settings.overrides.media_proxy),
            };
            limiter.check(ip.to_canonical(), window, Instant::now())?;
        }
        Ok(())
    }
}

pub struct FixedWindow<K> {
    capacity: usize,
    state: Mutex<WindowState<K>>,
}

struct WindowState<K> {
    requests: HashMap<K, (u32, Instant)>,
    next_sweep: Option<Instant>,
}

impl<K: Eq + Hash> FixedWindow<K> {
    pub fn new(capacity: usize) -> Self {
        Self {
            capacity,
            state: Mutex::new(WindowState {
                requests: HashMap::new(),
                next_sweep: None,
            }),
        }
    }

    pub fn check(&self, key: K, window: Window, now: Instant) -> Result<(), Duration> {
        let mut state = self.state.lock().unwrap();
        let WindowState {
            requests,
            next_sweep,
        } = &mut *state;
        if requests.len() >= self.capacity && !requests.contains_key(&key) {
            if next_sweep.is_none_or(|sweep| sweep <= now) {
                requests.retain(|_, (_, reset)| *reset > now);
                // When the table stays full, skip scans until a slot can expire.
                *next_sweep = if requests.len() >= self.capacity {
                    requests.values().map(|(_, reset)| *reset).min()
                } else {
                    None
                };
            }
            if requests.len() >= self.capacity {
                return Err(Duration::from_secs(1));
            }
        }

        let (count, reset) = requests.entry(key).or_insert((0, now));
        if *reset <= now {
            *count = 0;
            *reset = now + Duration::from_millis(window.window_ms);
        }
        if *count >= window.max_requests {
            return Err(*reset - now);
        }
        *count += 1;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn stored_partial_settings_merge_and_invalid_settings_fall_back() {
        let settings = RateLimitSettings::load(Some(
            r#"{"global":{"maxRequests":25},"overrides":{"search":{"windowMs":2000}}}"#,
        ));
        assert_eq!(settings.global.max_requests, 25);
        assert_eq!(settings.global.window_ms, 60_000);
        assert_eq!(settings.overrides.search.max_requests, 15);
        assert_eq!(settings.overrides.search.window_ms, 2000);
        assert_eq!(
            RateLimitSettings::load(Some(r#"{"global":{"maxRequests":0}}"#))
                .global
                .max_requests,
            120
        );
    }

    #[test]
    fn procedures_and_users_have_separate_quotas_and_live_updates() {
        let limits = RateLimits::new(
            true,
            Some(r#"{"overrides":{"sendMessage":{"maxRequests":1}}}"#),
        );
        let first = 1;
        assert!(limits.check_procedure("messages.send", first).is_ok());
        assert!(limits.check_procedure("messages.send", first).is_err());
        assert!(limits.check_procedure("messages.edit", first).is_ok());
        assert!(limits.check_procedure("messages.send", 2).is_ok());

        let mut settings = limits.settings();
        settings.overrides.send_message.max_requests = 2;
        limits.publish(settings);
        assert!(limits.check_procedure("messages.send", first).is_ok());
        assert!(limits.check_procedure("messages.send", first).is_err());

        settings.enabled = false;
        limits.publish(settings);
        assert!(limits.check_procedure("messages.send", first).is_ok());
        assert!(RateLimits::new(false, None).active().is_none());
    }

    #[test]
    fn fixed_window_keeps_quotas_at_capacity_and_recovers_after_expiry() {
        let limiter = FixedWindow::new(1);
        let now = Instant::now();
        let window = Window::new(1, 1000);
        assert!(limiter.check(1, window, now).is_ok());
        assert!(limiter.check(2, window, now).is_err());
        assert!(limiter.check(1, window, now).is_err());
        assert!(
            limiter
                .check(2, window, now + Duration::from_secs(1))
                .is_ok()
        );
    }
}
