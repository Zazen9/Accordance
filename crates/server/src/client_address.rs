//! Only a configured immediate peer may supply a forwarding chain. Walk the
//! chain back from that peer so a client cannot choose its own address bucket.

use axum::http::HeaderMap;
use std::net::IpAddr;

pub const DEFAULT_TRUSTED_PROXIES: &[&str] = &[
    "127.0.0.1",
    "::1",
    "10.0.0.0/8",
    "172.16.0.0/12",
    "192.168.0.0/16",
    "fc00::/7",
];

#[derive(Debug, Clone, Copy)]
pub struct ProxyRange {
    base: IpAddr,
    bits: u32,
}

impl ProxyRange {
    pub fn parse(value: &str) -> Option<Self> {
        let value = value.trim();
        let Some((host, prefix)) = value.split_once('/') else {
            let base = normalize(value)?;
            return Some(Self {
                base,
                bits: if base.is_ipv4() { 32 } else { 128 },
            });
        };
        let base: IpAddr = host.parse().ok()?;
        let bits: u32 = prefix.parse().ok()?;
        match base {
            IpAddr::V4(_) if bits <= 32 => Some(Self { base, bits }),
            IpAddr::V6(ip) if bits <= 128 => {
                if bits >= 96
                    && let Some(mapped) = ip.to_ipv4_mapped()
                {
                    return Some(Self {
                        base: mapped.into(),
                        bits: bits - 96,
                    });
                }
                Some(Self { base, bits })
            }
            _ => None,
        }
    }

    fn contains(self, address: IpAddr) -> bool {
        match (self.base, address) {
            (IpAddr::V4(a), IpAddr::V4(b)) => {
                self.bits == 0 || (u32::from(a) ^ u32::from(b)).leading_zeros() >= self.bits
            }
            (IpAddr::V6(a), IpAddr::V6(b)) => {
                self.bits == 0 || (u128::from(a) ^ u128::from(b)).leading_zeros() >= self.bits
            }
            _ => false,
        }
    }
}

/// the socket peer is one of `server.trustedProxies`
pub fn is_trusted(peer: IpAddr, trusted: &[ProxyRange]) -> bool {
    let peer = peer.to_canonical();
    trusted.iter().any(|range| range.contains(peer))
}

/// loopback, private, shared (CGNAT, as Tailscale uses) and link-local addresses:
/// clients on the server's own machine or network
pub fn is_local(address: IpAddr) -> bool {
    match address.to_canonical() {
        IpAddr::V4(v4) => {
            let [a, b, ..] = v4.octets();
            v4.is_loopback()
                || v4.is_private()
                || v4.is_link_local()
                || (a == 100 && (64..128).contains(&b))
        }
        IpAddr::V6(v6) => {
            let first = v6.segments()[0];
            v6.is_loopback() || (first & 0xfe00) == 0xfc00 || (first & 0xffc0) == 0xfe80
        }
    }
}

/// the scheme the client used, as a trusted proxy reports it: `X-Forwarded-Proto`, else
/// `proto=` in `Forwarded` (the first entry: the client side of the chain)
pub fn forwarded_proto(headers: &HeaderMap) -> Option<String> {
    if let Some(value) = headers
        .get("x-forwarded-proto")
        .and_then(|v| v.to_str().ok())
    {
        return value
            .split(',')
            .next()
            .map(|proto| proto.trim().to_ascii_lowercase());
    }
    let forwarded = headers.get("forwarded")?.to_str().ok()?;
    let first = forwarded.split(',').next()?;
    first.split(';').find_map(|pair| {
        let (key, value) = pair.split_once('=')?;
        key.trim()
            .eq_ignore_ascii_case("proto")
            .then(|| value.trim().trim_matches('"').to_ascii_lowercase())
    })
}

fn normalize(input: &str) -> Option<IpAddr> {
    let mut value = input.trim();
    if value
        .get(..4)
        .is_some_and(|part| part.eq_ignore_ascii_case("for="))
    {
        value = value.get(4..)?.trim();
    }
    value = value.trim_matches(['"', '\'']);
    if let Some(bracketed) = value.strip_prefix('[') {
        value = bracketed.split_once(']')?.0;
    } else if value.contains('.') && value.bytes().filter(|b| *b == b':').count() == 1 {
        value = value.split_once(':')?.0;
    }
    let (value, _) = value
        .split_once('%')
        .filter(|(address, _)| address.contains(':'))
        .unwrap_or((value, ""));
    value.parse::<IpAddr>().ok().map(|addr| addr.to_canonical())
}

fn header(headers: &HeaderMap, name: &str) -> Result<Option<String>, ()> {
    const MAX_LENGTH: usize = 2048;
    let mut joined = String::new();
    for value in headers.get_all(name) {
        let value = value.to_str().map_err(|_| ())?.trim();
        if value.is_empty() {
            continue;
        }
        if joined.len() + value.len() + usize::from(!joined.is_empty()) > MAX_LENGTH {
            return Err(());
        }
        if !joined.is_empty() {
            joined.push(',');
        }
        joined.push_str(value);
    }
    Ok((!joined.is_empty()).then_some(joined))
}

pub fn resolve(peer: IpAddr, headers: &HeaderMap, trusted: &[ProxyRange]) -> IpAddr {
    let peer = peer.to_canonical();
    let is_trusted = |addr| trusted.iter().any(|range| range.contains(addr));
    if !is_trusted(peer) {
        return peer;
    }
    let pick = |candidates: &mut dyn Iterator<Item = &str>| {
        let mut hops = Vec::new();
        for (index, candidate) in candidates.enumerate() {
            if index == 20 {
                // Never discard right-hand hops: they are the ones our proxies added.
                return Err(());
            }
            hops.extend(normalize(candidate));
        }
        Ok(hops
            .iter()
            .rev()
            .copied()
            .find(|addr| !is_trusted(*addr))
            .or_else(|| hops.first().copied()))
    };

    match header(headers, "x-forwarded-for") {
        Ok(Some(value)) => match pick(&mut value.split(',').filter(|v| !v.trim().is_empty())) {
            Ok(Some(ip)) => return ip,
            Err(()) => return peer,
            Ok(None) => {}
        },
        Err(()) => return peer,
        Ok(None) => {}
    }
    let Ok(Some(value)) = header(headers, "forwarded") else {
        return peer;
    };
    pick(&mut value.split([',', ';']).map(str::trim).filter(|v| {
        v.get(..4)
            .is_some_and(|prefix| prefix.eq_ignore_ascii_case("for="))
    }))
    .ok()
    .flatten()
    .unwrap_or(peer)
}

#[cfg(test)]
mod tests {
    use super::*;
    use axum::http::HeaderValue;

    #[test]
    fn local_addresses() {
        for local in [
            "127.0.0.1",
            "10.1.2.3",
            "172.20.0.5",
            "192.168.1.9",
            "100.101.102.103",
            "169.254.1.1",
            "::1",
            "fd00::1",
            "fe80::1",
            "::ffff:192.168.1.2",
        ] {
            assert!(is_local(local.parse().unwrap()), "{local}");
        }
        for public in [
            "8.8.8.8",
            "100.128.0.1",
            "172.32.0.1",
            "2001:db8::1",
            "::ffff:8.8.8.8",
        ] {
            assert!(!is_local(public.parse().unwrap()), "{public}");
        }
    }

    #[test]
    fn reads_the_forwarded_scheme() {
        let mut headers = HeaderMap::new();
        assert_eq!(forwarded_proto(&headers), None);
        headers.insert(
            "forwarded",
            "for=1.2.3.4;proto=HTTPS, for=10.0.0.1;proto=http"
                .parse()
                .unwrap(),
        );
        assert_eq!(forwarded_proto(&headers).as_deref(), Some("https"));
        headers.insert("x-forwarded-proto", "http, https".parse().unwrap());
        assert_eq!(forwarded_proto(&headers).as_deref(), Some("http"));
    }

    #[test]
    fn stops_at_the_first_untrusted_hop_from_the_right() {
        let trusted: Vec<_> = ["::ffff:10.0.0.0/104", "127.0.0.1"]
            .into_iter()
            .map(|entry| ProxyRange::parse(entry).unwrap())
            .collect();
        let mut headers = HeaderMap::new();
        headers.insert(
            "x-forwarded-for",
            HeaderValue::from_static("198.51.100.1, 203.0.113.9, 10.0.0.5"),
        );
        assert_eq!(
            resolve("::ffff:127.0.0.1".parse().unwrap(), &headers, &trusted).to_string(),
            "203.0.113.9"
        );
        assert_eq!(
            resolve("192.0.2.1".parse().unwrap(), &headers, &trusted).to_string(),
            "192.0.2.1"
        );
    }

    #[test]
    fn falls_back_to_forwarded_and_ignores_single_value_vendor_headers() {
        let trusted = [ProxyRange::parse("127.0.0.1").unwrap()];
        let peer = "127.0.0.1".parse().unwrap();
        let mut headers = HeaderMap::new();
        headers.insert("x-forwarded-for", HeaderValue::from_static("unknown"));
        headers.insert("x-real-ip", HeaderValue::from_static("192.0.2.1"));
        assert_eq!(resolve(peer, &headers, &trusted), peer);
        headers.insert(
            "forwarded",
            HeaderValue::from_static("for=\"[2001:db8::1]:8443\";proto=https"),
        );
        assert_eq!(resolve(peer, &headers, &trusted).to_string(), "2001:db8::1");
    }

    #[test]
    fn rejects_an_overlong_chain_instead_of_discarding_the_last_proxy_hop() {
        let trusted = [ProxyRange::parse("127.0.0.1").unwrap()];
        let peer = "127.0.0.1".parse().unwrap();
        let mut headers = HeaderMap::new();
        let chain = format!("{}203.0.113.5", "198.51.100.3, ".repeat(20));
        headers.insert("x-forwarded-for", HeaderValue::from_str(&chain).unwrap());
        headers.insert("forwarded", HeaderValue::from_static("for=192.0.2.9"));
        assert_eq!(resolve(peer, &headers, &trusted), peer);
    }
}
