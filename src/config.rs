//! Pure config preparation. No file reads, network requests, or kernel invocation.
//! Only the copy returned here may be passed to Mihomo, including for `-t`.
mod dependencies;
mod manual;
#[cfg(test)]
mod tests;
mod yaml;

use crate::{Error, Result};
pub use manual::manual;
use serde_yaml::{Mapping, Value};

// The serialized copy can contain credentials. Never derive Debug here.
pub struct Prepared {
    pub yaml: Vec<u8>,
    pub mode: String,
    /// Proxy ports in preference order (mixed, HTTP, SOCKS).
    pub ports: Vec<u16>,
    pub domains: Vec<String>,
    pub adjustments: Vec<String>,
    /// Only local dependencies to open safely relative to the profile directory.
    pub resources: Vec<String>,
}

pub fn prepare(raw: &[u8], port: Option<u16>) -> Result<Prepared> {
    let mut root = yaml::parse(raw)?;
    let mut adjustments = vec![];
    validate(&root)?;
    let mode = match root.get("mode") {
        Some(v) => v.as_str().ok_or(Error::Invalid)?.to_ascii_lowercase(),
        None => "rule".to_owned(),
    };
    if !matches!(mode.as_str(), "rule" | "direct" | "global") {
        return Err(Error::Invalid);
    }
    root.insert("mode".into(), mode.as_str().into());
    let ports = listeners(&mut root, port, &mut adjustments)?;
    let deps = dependencies::collect(&mut root, &mut adjustments)?;
    Ok(Prepared {
        yaml: serialize(&root)?,
        mode,
        ports,
        adjustments,
        domains: deps.domains.into_iter().collect(),
        resources: deps.resources.into_iter().collect(),
    })
}

fn serialize(value: &impl serde::Serialize) -> Result<Vec<u8>> {
    let yaml = serde_yaml::to_string(value).map_err(|_| Error::Invalid)?;
    if yaml.len() > 2 * yaml::MAX_INPUT {
        return Err(Error::TooLarge);
    }
    Ok(yaml.into_bytes())
}

fn validate(root: &Mapping) -> Result<()> {
    let mut populated = false;
    for key in ["proxies", "proxy-groups", "rules"] {
        if let Some(value) = root.get(key).filter(|v| !v.is_null()) {
            let items = value.as_sequence().ok_or(Error::Invalid)?;
            for item in items {
                if key == "rules" {
                    if item.as_str().is_none_or(|v| v.trim().is_empty()) {
                        return Err(Error::Invalid);
                    }
                } else if ["name", "type"]
                    .iter()
                    .any(|k| item[*k].as_str().is_none_or(|v| v.trim().is_empty()))
                {
                    return Err(Error::Invalid);
                }
            }
            populated |= !items.is_empty();
        }
    }
    populated |= root
        .get("proxy-providers")
        .and_then(Value::as_mapping)
        .is_some_and(|v| !v.is_empty());
    if !populated {
        return Err(Error::Invalid);
    }
    // Mihomo silently drops malformed auth lines, which could disable authentication.
    if let Some(auth) = root.get("authentication").filter(|v| !v.is_null()) {
        for line in auth.as_sequence().ok_or(Error::Invalid)? {
            let (user, _) = line
                .as_str()
                .and_then(|v| v.split_once(':'))
                .ok_or(Error::Invalid)?;
            if user.is_empty() {
                return Err(Error::Invalid);
            }
        }
    }
    dependencies::check_options(root)
}

fn set(root: &mut Mapping, key: &str, value: Value, changes: &mut Vec<String>) {
    if root.get(key) != Some(&value) {
        root.insert(key.into(), value);
        changes.push(key.to_owned());
    }
}

fn listeners(root: &mut Mapping, port: Option<u16>, changes: &mut Vec<String>) -> Result<Vec<u16>> {
    // Controller ownership stays entirely with the supervisor, including the Unix socket.
    for field in [
        "external-controller",
        "external-controller-unix",
        "external-controller-pipe",
        "external-controller-tls",
        "external-controller-cors",
        "external-controller-routing-mark",
        "external-ui",
        "external-ui-url",
        "external-ui-name",
        "external-doh-server",
        "secret",
        "tls",
        "listeners",
        "tunnels",
        "redir-port",
        "tproxy-port",
        "ss-config",
        "vmess-config",
        "tuic-server",
        "iptables",
        "skip-auth-prefixes",
        "lan-allowed-ips",
        "lan-disallowed-ips",
        "ntp",
        "routing-mark",
        "interface-name",
        "geo-auto-update",
    ] {
        if root.shift_remove(field).is_some() {
            changes.push(field.to_owned());
        }
    }
    // Copy only supported v1.19.35 top-level fields. Anchor templates have
    // already been expanded. Do not re-emit hidden controllers or duplicate
    // credentials from otherwise unused templates in the runtime file.
    root.retain(|key, _| {
        matches!(
            key.as_str(),
            Some(
                "port"
                    | "mixed-port"
                    | "socks-port"
                    | "inbound-tfo"
                    | "inbound-mptcp"
                    | "authentication"
                    | "allow-lan"
                    | "bind-address"
                    | "mode"
                    | "unified-delay"
                    | "log-level"
                    | "ipv6"
                    | "geo-update-interval"
                    | "geodata-mode"
                    | "geodata-loader"
                    | "geosite-matcher"
                    | "tcp-concurrent"
                    | "find-process-mode"
                    | "global-client-fingerprint"
                    | "global-ua"
                    | "etag-support"
                    | "keep-alive-idle"
                    | "keep-alive-interval"
                    | "disable-keep-alive"
                    | "proxy-providers"
                    | "rule-providers"
                    | "proxies"
                    | "proxy-groups"
                    | "rules"
                    | "sub-rules"
                    | "hosts"
                    | "dns"
                    | "tun"
                    | "experimental"
                    | "profile"
                    | "geox-url"
                    | "sniffer"
                    | "clash-for-android"
            )
        )
    });
    set(root, "allow-lan", false.into(), changes);
    set(root, "bind-address", "127.0.0.1".into(), changes);
    let mut tun = Mapping::new();
    tun.insert("enable".into(), false.into());
    if root.contains_key("tun") {
        set(root, "tun", Value::Mapping(tun), changes);
    } else {
        root.insert("tun".into(), Value::Mapping(tun));
    }
    // Keep Mihomo's internal resolver, including fake-IP and upstream policies.
    if let Some(dns) = root.get_mut("dns").filter(|v| !v.is_null()) {
        let dns = dns.as_mapping_mut().ok_or(Error::Invalid)?;
        for field in ["listen", "listen-routing-mark"] {
            if dns.shift_remove(field).is_some() {
                changes.push(format!("dns.{field}"));
            }
        }
    }
    if port == Some(0) {
        return Err(Error::Invalid);
    }
    let mut ports = Vec::new();
    for field in ["mixed-port", "port", "socks-port"] {
        let Some(value) = root.get(field) else {
            continue;
        };
        let original = value
            .as_u64()
            .and_then(|v| u16::try_from(v).ok())
            .ok_or(Error::Invalid)?;
        if original == 0 {
            continue;
        }
        let actual = if ports.is_empty() {
            port.unwrap_or(original)
        } else {
            original
        };
        if ports.contains(&actual) {
            return Err(Error::Conflict);
        }
        ports.push(actual);
        set(root, field, actual.into(), changes);
    }
    if ports.is_empty() {
        let actual = port.unwrap_or(7890);
        ports.push(actual);
        set(root, "mixed-port", actual.into(), changes);
    }
    Ok(ports)
}
