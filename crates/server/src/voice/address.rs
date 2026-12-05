//! The address WebRTC announces to clients for the media port: `webRtc.announcedAddress`
//! in `config.ini` (or `ACCORDANCE_WEBRTC_ANNOUNCED_ADDRESS`), the server's DNS name,
//! is the only source. It is announced as written, and each new transport also carries
//! the addresses the name resolves to at that moment (`add_resolved_candidates` in
//! `runtime.rs`), since Firefox ignores named candidates. A home connection whose public
//! IP changes keeps working when the name follows it.
//!
//! The reference server looks the public IP up from ipify or ifconfig.me when nothing is
//! set; this one contacts no outside service and guesses nothing (docs/PLAN.md, "Outside
//! services"). Without the setting, media listens on loopback only.

pub fn resolve(configured: &str) -> Option<String> {
    let configured = configured.trim();

    if configured.is_empty() {
        tracing::warn!(
            "webRtc.announcedAddress is not set: calls work on this machine only. Set it to the server's DNS name in config.ini"
        );
        return None;
    }

    Some(configured.to_owned())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn announces_the_configured_name_as_written() {
        assert_eq!(
            resolve(" chat.example.com "),
            Some("chat.example.com".into())
        );
        assert_eq!(resolve(""), None);
    }
}
