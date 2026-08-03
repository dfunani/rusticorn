use http::{HeaderMap, HeaderValue};
use std::net::{IpAddr, SocketAddr};

/// Apply reverse-proxy headers to derive client address and scheme.
pub fn apply_proxy_headers(
    headers: &HeaderMap,
    client: Option<SocketAddr>,
    scheme: &str,
    forwarded_allow_ips: &[String],
    proxy_headers_enabled: bool,
) -> (Option<SocketAddr>, String) {
    let mut result_client = client;
    let mut result_scheme = scheme.to_string();

    if !proxy_headers_enabled {
        return (result_client, result_scheme);
    }

    if !is_trusted_proxy(client, forwarded_allow_ips) {
        return (result_client, result_scheme);
    }

    if let Some(forwarded) = headers.get("x-forwarded-for") {
        if let Ok(s) = forwarded.to_str() {
            if let Some(first) = s.split(',').next() {
                if let Ok(ip) = first.trim().parse::<IpAddr>() {
                    let port = client.map(|c| c.port()).unwrap_or(0);
                    result_client = Some(SocketAddr::new(ip, port));
                }
            }
        }
    }

    if let Some(proto) = headers.get("x-forwarded-proto") {
        if let Ok(s) = proto.to_str() {
            result_scheme = s.to_string();
        }
    }

    (result_client, result_scheme)
}

fn is_trusted_proxy(client: Option<SocketAddr>, allow_ips: &[String]) -> bool {
    let Some(addr) = client else {
        return false;
    };
    let ip = addr.ip().to_string();
    allow_ips.iter().any(|allowed| {
        allowed == "*"
            || allowed == &ip
            || (allowed.ends_with("*") && ip.starts_with(allowed.trim_end_matches('*')))
    })
}

pub fn inject_extra_headers(headers: &mut HeaderMap, extra: &[(String, String)]) {
    for (name, value) in extra {
        if let (Ok(n), Ok(v)) = (
            http::header::HeaderName::from_bytes(name.as_bytes()),
            HeaderValue::from_str(value),
        ) {
            headers.insert(n, v);
        }
    }
}
