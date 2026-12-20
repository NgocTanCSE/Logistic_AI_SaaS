// Copyright 2026 SmartLogi contributors

// Licensed under the Apache License, Version 2.0 (the "License");
// you may not use this file except in compliance with the License.
// You may obtain a copy of the License at

//     http://www.apache.org/licenses/LICENSE-2.0

// Unless required by applicable law or agreed to in writing, software
// distributed under the License is distributed on an "AS IS" BASIS,
// WITHOUT WARRANTIES OR CONDITIONS OF ANY KIND, either express or implied.
// See the License for the specific language governing permissions and
// limitations under the License.

//! Xác định IP client tin cậy cho audit, rate limit và log.
//!
//! Ứng dụng chạy sau nginx nội bộ (loopback hoặc mạng private). Chỉ khi peer
//! socket nằm trong dải tin cậy mới đọc `X-Real-IP` / `X-Forwarded-For`; client
//! từ IP public gửi các header này bị bỏ qua hoàn toàn để không vượt được
//! throttle hay làm giả IP trong audit log.

use std::convert::Infallible;
use std::net::{IpAddr, Ipv4Addr, SocketAddr};

use axum::{
    extract::{connect_info::MockConnectInfo, ConnectInfo, FromRequestParts},
    http::{request::Parts, HeaderMap},
};

/// IP client đã được quyết định theo peer socket + header proxy đáng tin cậy.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ClientIp(pub String);

impl ClientIp {
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl<S> FromRequestParts<S> for ClientIp
where
    S: Send + Sync,
{
    type Rejection = Infallible;

    async fn from_request_parts(parts: &mut Parts, _state: &S) -> Result<Self, Self::Rejection> {
        let peer = parts
            .extensions
            .get::<ConnectInfo<SocketAddr>>()
            .map(|info| info.0.ip())
            .or_else(|| {
                parts
                    .extensions
                    .get::<MockConnectInfo<SocketAddr>>()
                    .map(|info| info.0.ip())
            });
        Ok(Self(resolve_client_ip(peer, &parts.headers)))
    }
}

/// Peer socket có phải proxy nội bộ (loopback/private) hay không.
pub fn is_trusted_proxy(ip: IpAddr) -> bool {
    match normalize_ip(ip) {
        IpAddr::V4(v4) => v4.is_loopback() || v4.is_private() || v4.is_link_local(),
        IpAddr::V6(v6) => {
            v6.is_loopback()
                || v6.is_unique_local()
                || v6.is_unicast_link_local()
                || v6
                    .to_ipv4_mapped()
                    .map(|mapped| {
                        mapped.is_loopback() || mapped.is_private() || mapped.is_link_local()
                    })
                    .unwrap_or(false)
        }
    }
}

fn normalize_ip(ip: IpAddr) -> IpAddr {
    match ip {
        IpAddr::V6(v6) => v6
            .to_ipv4_mapped()
            .map(IpAddr::V4)
            .unwrap_or(IpAddr::V6(v6)),
        other => other,
    }
}

fn parse_ip_token(raw: &str) -> Option<IpAddr> {
    let token = raw.trim().trim_matches('"').trim();
    if token.is_empty() {
        return None;
    }

    if let Ok(ip) = token.parse::<IpAddr>() {
        return Some(normalize_ip(ip));
    }

    // `[2001:db8::1]:443`
    if let Some(rest) = token.strip_prefix('[') {
        let (inside, _) = rest.split_once(']')?;
        return inside.parse::<IpAddr>().ok().map(normalize_ip);
    }

    // `203.0.113.7:1234` (IPv4 kèm cổng)
    let (host, port) = token.rsplit_once(':')?;
    if port.chars().all(|c| c.is_ascii_digit()) && !host.contains(':') {
        return host.parse::<Ipv4Addr>().ok().map(IpAddr::V4);
    }

    None
}

fn header_ip(headers: &HeaderMap, name: &str) -> Option<IpAddr> {
    headers
        .get(name)
        .and_then(|value| value.to_str().ok())
        .and_then(parse_ip_token)
}

/// Quyết định IP client từ peer socket và header.
///
/// - Peer loopback/private: tin `X-Real-IP` trước, sau đó phần tử hợp lệ đầu
///   tiên của `X-Forwarded-For`.
/// - Peer public/không rõ: bỏ qua mọi header, dùng chính peer.
pub fn resolve_client_ip(peer: Option<IpAddr>, headers: &HeaderMap) -> String {
    let Some(peer) = peer else {
        return "unknown".to_string();
    };
    let peer = normalize_ip(peer);

    if is_trusted_proxy(peer) {
        if let Some(ip) = header_ip(headers, "x-real-ip") {
            return ip.to_string();
        }
        if let Some(raw) = headers
            .get("x-forwarded-for")
            .and_then(|value| value.to_str().ok())
        {
            for part in raw.split(',') {
                if let Some(ip) = parse_ip_token(part) {
                    return ip.to_string();
                }
            }
        }
    }

    peer.to_string()
}

#[cfg(test)]
mod tests {
    use super::*;
    use axum::http::HeaderValue;

    fn headers(pairs: &[(&'static str, &'static str)]) -> HeaderMap {
        let mut map = HeaderMap::new();
        for (name, value) in pairs {
            map.insert(*name, HeaderValue::from_static(value));
        }
        map
    }

    #[test]
    fn public_peer_ignores_spoofed_headers() {
        let peer: IpAddr = "203.0.113.10".parse().expect("ip");
        let map = headers(&[
            ("x-real-ip", "1.2.3.4"),
            ("x-forwarded-for", "5.6.7.8, 9.9.9.9"),
        ]);
        assert_eq!(resolve_client_ip(Some(peer), &map), "203.0.113.10");
    }

    #[test]
    fn loopback_peer_trusts_x_real_ip_and_forwarded_chain() {
        let loopback: IpAddr = "127.0.0.1".parse().expect("ip");
        let with_real = headers(&[("x-real-ip", "198.51.100.7")]);
        assert_eq!(
            resolve_client_ip(Some(loopback), &with_real),
            "198.51.100.7"
        );

        let with_xff = headers(&[("x-forwarded-for", "not-an-ip, 198.51.100.9, 10.0.0.2")]);
        assert_eq!(resolve_client_ip(Some(loopback), &with_xff), "198.51.100.9");

        // X-Real-IP hỏng thì rơi xuống X-Forwarded-For.
        let fallback = headers(&[
            ("x-real-ip", "garbage"),
            ("x-forwarded-for", "2001:db8::7, 10.0.0.2"),
        ]);
        assert_eq!(resolve_client_ip(Some(loopback), &fallback), "2001:db8::7");
    }

    #[test]
    fn private_peer_trusts_headers_and_supports_ports_brackets() {
        let private: IpAddr = "172.18.0.3".parse().expect("ip");
        let map = headers(&[("x-forwarded-for", "203.0.113.4:51234")]);
        assert_eq!(resolve_client_ip(Some(private), &map), "203.0.113.4");

        let v6_private: IpAddr = "fd00::5".parse().expect("ip");
        let bracketed = headers(&[("x-real-ip", "[2001:db8::5]:443")]);
        assert_eq!(
            resolve_client_ip(Some(v6_private), &bracketed),
            "2001:db8::5"
        );
    }

    #[test]
    fn trusted_header_without_valid_ip_falls_back_to_peer() {
        let private: IpAddr = "192.168.1.4".parse().expect("ip");
        let map = headers(&[("x-real-ip", " "), ("x-forwarded-for", "bad, still-bad")]);
        assert_eq!(resolve_client_ip(Some(private), &map), "192.168.1.4");
    }

    #[test]
    fn ipv6_loopback_trusts_proxy_headers() {
        let loopback: IpAddr = "::1".parse().expect("ip");
        let map = headers(&[("x-forwarded-for", "198.51.100.20")]);
        assert_eq!(resolve_client_ip(Some(loopback), &map), "198.51.100.20");
    }

    #[test]
    fn missing_peer_is_never_spoofable() {
        let map = headers(&[("x-real-ip", "198.51.100.7")]);
        assert_eq!(resolve_client_ip(None, &map), "unknown");
    }

    #[test]
    fn ivp4_mapped_ipv6_peer_is_normalized() {
        let mapped: IpAddr = "::ffff:10.0.0.5".parse().expect("ip");
        assert!(is_trusted_proxy(mapped));
        assert_eq!(
            resolve_client_ip(Some(mapped), &HeaderMap::new()),
            "10.0.0.5"
        );
    }

    #[tokio::test]
    async fn extractor_uses_mock_peer_and_trusted_headers() {
        use axum::{body::Body, http::Request, routing::get, Router};
        use tower::ServiceExt;

        async fn echo(ClientIp(ip): ClientIp) -> String {
            ip
        }

        let app = Router::new().route("/", get(echo)).layer(MockConnectInfo(
            "127.0.0.1:8080".parse::<SocketAddr>().unwrap(),
        ));

        let response = app
            .oneshot(
                Request::builder()
                    .uri("/")
                    .header("x-real-ip", "198.51.100.42")
                    .body(Body::empty())
                    .expect("request"),
            )
            .await
            .expect("response");
        let body = axum::body::to_bytes(response.into_body(), 1024)
            .await
            .expect("body");
        assert_eq!(String::from_utf8_lossy(&body), "198.51.100.42");
    }
}
