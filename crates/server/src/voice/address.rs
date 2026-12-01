//! The address WebRTC announces to clients (`resolveAnnouncedAddress` in
//! `helpers/network.ts`): `webRtc.announcedAddress` when it is an IPv4 address or a
//! hostname that resolves to one, otherwise the public address as ipify (then
//! ifconfig.me) reports it, each lookup bounded to 3 seconds.

use std::{net::IpAddr, time::Duration};

const LOOKUP_TIMEOUT: Duration = Duration::from_secs(3);

pub async fn resolve(configured: &str) -> Option<String> {
    let configured = configured.trim();

    if configured.is_empty() {
        return public_ip().await;
    }

    match configured.parse::<IpAddr>() {
        Ok(IpAddr::V4(ip)) => return Some(ip.to_string()),
        Ok(IpAddr::V6(_)) => {
            tracing::warn!(
                "webRtc.announcedAddress \"{configured}\" is not an IPv4 address; falling back to the public IP"
            );
            return public_ip().await;
        }
        Err(_) => {}
    }

    let resolved = tokio::time::timeout(LOOKUP_TIMEOUT, tokio::net::lookup_host((configured, 0)))
        .await
        .ok()
        .and_then(Result::ok)
        .and_then(|mut addresses| addresses.find(|a| a.is_ipv4()))
        .map(|address| address.ip().to_string());

    if resolved.is_none() {
        tracing::warn!(
            "could not resolve webRtc.announcedAddress \"{configured}\" to IPv4; falling back to the public IP"
        );
        return public_ip().await;
    }

    resolved
}

async fn public_ip() -> Option<String> {
    let client = reqwest::Client::builder()
        .timeout(LOOKUP_TIMEOUT)
        .build()
        .ok()?;

    if let Ok(response) = client.get("https://api.ipify.org?format=json").send().await
        && let Ok(body) = response.json::<serde_json::Value>().await
        && let Some(ip) = body["ip"].as_str()
    {
        return Some(ip.to_owned());
    }

    let text = client
        .get("https://ifconfig.me/ip")
        .send()
        .await
        .ok()?
        .text()
        .await
        .ok()?;
    let ip = text.trim();

    (!ip.is_empty()).then(|| ip.to_owned())
}
