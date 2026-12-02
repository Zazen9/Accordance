//! Fixed-window HTTP login throttling and escalating failed-login blocks.
//! Both maps have a fixed capacity. No guard is held during authentication.

use crate::rate_limits::{FixedWindow, RateLimitSettings, Window};
use std::{
    collections::HashMap,
    net::{IpAddr, Ipv6Addr},
    sync::Mutex,
    time::{Duration, Instant},
};

const CAPACITY: usize = 10_000;
struct Block {
    failures: u32,
    reset: Instant,
    until: Instant,
    strikes: u32,
}

pub struct LoginLimits {
    requests: FixedWindow<IpAddr>,
    failures: Mutex<HashMap<IpAddr, Block>>,
}

pub enum Rejection {
    Rate(Duration),
    Lockout(Duration),
}

fn lockout_key(ip: IpAddr) -> IpAddr {
    match ip.to_canonical() {
        IpAddr::V4(ip) => ip.into(),
        IpAddr::V6(ip) => Ipv6Addr::from(u128::from(ip) & (u128::MAX << 64)).into(),
    }
}

impl LoginLimits {
    pub fn new() -> Self {
        Self {
            requests: FixedWindow::new(CAPACITY),
            failures: Mutex::new(HashMap::new()),
        }
    }

    pub fn check(&self, ip: IpAddr, settings: RateLimitSettings) -> Result<(), Rejection> {
        self.check_at(ip, settings.login_window(), Instant::now())
    }

    fn check_at(&self, ip: IpAddr, window: Window, now: Instant) -> Result<(), Rejection> {
        if let Some(left) = self
            .failures
            .lock()
            .unwrap()
            .get(&lockout_key(ip))
            .and_then(|entry| entry.until.checked_duration_since(now))
            && !left.is_zero()
        {
            return Err(Rejection::Lockout(left));
        }
        self.requests
            .check(ip.to_canonical(), window, now)
            .map_err(Rejection::Rate)
    }

    pub fn failure(&self, ip: IpAddr, settings: RateLimitSettings) {
        self.failure_at(ip, settings, Instant::now());
    }

    fn failure_at(&self, ip: IpAddr, settings: RateLimitSettings, now: Instant) {
        let config = settings.login_lockout;
        let max_block = Duration::from_millis(config.max_block_ms);
        let forget = |entry: &Block| {
            if entry.strikes == 0 {
                entry.reset
            } else {
                entry.reset.max(entry.until + max_block)
            }
        };
        let key = lockout_key(ip);
        let mut failures = self.failures.lock().unwrap();
        if failures.len() >= CAPACITY && !failures.contains_key(&key) {
            failures.retain(|_, entry| forget(entry) > now);
            if failures.len() >= CAPACITY {
                let replace = failures
                    .iter()
                    .find(|(_, entry)| entry.until <= now)
                    .map(|(ip, _)| *ip);
                let Some(ip) = replace else { return };
                failures.remove(&ip);
            }
        }
        let fresh = || Block {
            failures: 0,
            reset: now,
            until: now,
            strikes: 0,
        };
        let entry = failures.entry(key).or_insert_with(fresh);
        if entry.until > now {
            return;
        }
        if forget(entry) <= now {
            *entry = fresh();
        }
        if entry.reset <= now {
            entry.failures = 0;
            entry.reset = now + Duration::from_millis(config.window_ms);
        }
        entry.failures += 1;
        if entry.failures >= config.max_failures {
            let multiplier = 1u64.checked_shl(entry.strikes).unwrap_or(u64::MAX);
            let block = config
                .block_ms
                .saturating_mul(multiplier)
                .min(config.max_block_ms);
            entry.failures = 0;
            entry.strikes = entry.strikes.saturating_add(1);
            entry.until = now + Duration::from_millis(block);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn checks_fixed_windows_and_escalates_ipv6_network_blocks() {
        let limiter = LoginLimits::new();
        let limits = crate::rate_limits::RateLimits::new(
            true,
            Some(
                r#"{"overrides":{"login":{"maxRequests":2,"windowMs":1000}},"loginLockout":{"maxFailures":1,"windowMs":1000,"blockMs":1000,"maxBlockMs":4000}}"#,
            ),
        );
        let settings = limits.settings();
        let window = settings.login_window();
        let peer = "2001:db8::1".parse().unwrap();
        let neighbor = "2001:db8::2".parse().unwrap();
        let now = Instant::now();
        assert!(limiter.check_at(peer, window, now).is_ok());
        assert!(limiter.check_at(peer, window, now).is_ok());
        assert!(matches!(
            limiter.check_at(peer, window, now),
            Err(Rejection::Rate(_))
        ));
        limiter.failure_at(peer, settings, now);
        assert!(
            matches!(limiter.check_at(neighbor, window, now), Err(Rejection::Lockout(span)) if span.as_secs() == 1)
        );
        let next = now + Duration::from_secs(1);
        assert!(limiter.check_at(peer, window, next).is_ok());
        limiter.failure_at(peer, settings, next);
        assert!(
            matches!(limiter.check_at(neighbor, window, next), Err(Rejection::Lockout(span)) if span.as_secs() == 2)
        );
    }
}
