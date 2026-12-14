use crate::{Error, Manual, Protocol, Result};
use base64::{engine::general_purpose::URL_SAFE_NO_PAD, Engine};
use serde_json::json;
use std::net::IpAddr;

/// Only serialize fields for the selected protocol. Hidden form fields can still
/// contain secrets from a previously selected protocol.
pub fn manual(m: &Manual) -> Result<Vec<u8>> {
    const GROUP: &str = "节点选择";
    let name = m.name.trim();
    if name.is_empty()
        || name.chars().any(char::is_control)
        || m.port == 0
        || matches!(
            name,
            "DIRECT"
                | "REJECT"
                | "REJECT-DROP"
                | "PASS"
                | "PASS-RULE"
                | "COMPATIBLE"
                | "GLOBAL"
                | GROUP
        )
    {
        return Err(Error::Invalid);
    }
    let mut node = json!({"name": name, "server": host(&m.server)?, "port": m.port});
    match m.protocol {
        Protocol::Socks5 | Protocol::Http => {
            node["type"] = json!(if m.protocol == Protocol::Socks5 {
                "socks5"
            } else {
                "http"
            });
            if !m.username.is_empty() || !m.password.is_empty() {
                if m.username.trim().is_empty()
                    || m.password.is_empty()
                    || m.username.contains(':')
                    || m.username.chars().any(char::is_control)
                    || m.password.chars().any(char::is_control)
                    || (m.protocol == Protocol::Socks5
                        && (m.username.len() > 255 || m.password.len() > 255))
                {
                    return Err(Error::Invalid);
                }
                node["username"] = json!(m.username);
                node["password"] = json!(m.password);
            }
        }
        Protocol::Shadowsocks => {
            let cipher = m.cipher.to_ascii_lowercase();
            if m.password.is_empty()
                || m.password.contains('\0')
                || !matches!(
                    cipher.as_str(),
                    "aes-128-gcm"
                        | "aes-192-gcm"
                        | "aes-256-gcm"
                        | "chacha20-ietf-poly1305"
                        | "xchacha20-ietf-poly1305"
                )
            {
                return Err(Error::Invalid);
            }
            node["type"] = json!("ss");
            node["cipher"] = json!(cipher);
            node["password"] = json!(m.password);
        }
        Protocol::Vless => {
            let fingerprint = m.fingerprint.to_ascii_lowercase();
            if !uuid(&m.uuid)
                || !matches!(fingerprint.as_str(), "chrome" | "firefox")
                || m.public_key.len() != 43
                || URL_SAFE_NO_PAD.decode(&m.public_key).is_err()
                || m.short_id.len() > 16
                || !m.short_id.len().is_multiple_of(2)
                || !m.short_id.bytes().all(|c| c.is_ascii_hexdigit())
            {
                return Err(Error::Invalid);
            }
            node["type"] = json!("vless");
            node["network"] = json!("tcp");
            node["tls"] = json!(true);
            node["flow"] = json!("xtls-rprx-vision");
            node["udp"] = json!(m.udp);
            node["uuid"] = json!(m.uuid);
            node["servername"] = json!(host(&m.servername)?);
            node["client-fingerprint"] = json!(fingerprint);
            node["reality-opts"] = json!({
                "public-key": m.public_key, "short-id": m.short_id,
                "support-x25519mlkem768": m.mlkem,
            });
        }
    }
    super::serialize(&json!({
        "mode": "rule", "mixed-port": 7890, "allow-lan": false, "bind-address": "127.0.0.1",
        "proxies": [node],
        "proxy-groups": [{"name": GROUP, "type": "select", "proxies": [name, "DIRECT"]}],
        "rules": [format!("MATCH,{GROUP}")],
    }))
}

fn host(input: &str) -> Result<String> {
    if let Ok(ip) = input.parse::<IpAddr>() {
        return Ok(ip.to_string());
    }
    match url::Host::parse(input).map_err(|_| Error::Invalid)? {
        url::Host::Ipv6(ip) => Ok(ip.to_string()),
        url::Host::Domain(domain) if !input.contains('%') && valid_domain(&domain) => Ok(domain),
        _ => Err(Error::Invalid),
    }
}

pub(super) fn valid_domain(domain: &str) -> bool {
    let domain = domain.strip_suffix('.').unwrap_or(domain);
    domain.len() <= 253
        && domain.split('.').all(|label| {
            (1..=63).contains(&label.len())
                && !label.starts_with('-')
                && !label.ends_with('-')
                && label
                    .bytes()
                    .all(|c| c.is_ascii_alphanumeric() || c == b'-')
        })
}

fn uuid(id: &str) -> bool {
    id.len() == 36
        && id.bytes().enumerate().all(|(i, c)| {
            if matches!(i, 8 | 13 | 18 | 23) {
                c == b'-'
            } else {
                c.is_ascii_hexdigit()
            }
        })
}
