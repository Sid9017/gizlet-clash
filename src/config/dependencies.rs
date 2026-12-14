//! Enumerate every resource the kernel may need to initialize. File descriptors,
//! snapshots and the decision to allow a download belong to the supervisor.
use crate::{Error, Result};
use base64::{engine::general_purpose::STANDARD, Engine};
use serde_yaml::{Mapping, Value};
use sha2::{Digest, Sha256};
use std::collections::BTreeSet;
use url::{Host, Url};

#[derive(Default)]
pub(super) struct Dependencies {
    pub domains: BTreeSet<String>,
    pub resources: BTreeSet<String>,
    caches: BTreeSet<String>,
}

// Mihomo's weakly typed provider and proxy decoders also match keys using Go
// strings.EqualFold. Keep security-sensitive keys in their canonical spelling.
pub(super) fn check_options(map: &Mapping) -> Result<()> {
    for (key, value) in map {
        let key = key.as_str().ok_or(Error::Invalid)?;
        let folded = key.to_lowercase().replace('ſ', "s");
        match folded.as_str() {
            "script" | "scripts" | "exec" | "command" | "executable" | "plugins" | "hooks"
            | "path-in-bundle" | "state-dir" | "planet" => return Err(Error::Unsafe),
            k if k.starts_with("script-") => return Err(Error::Unsafe),
            "type"
                if matches!(
                    value.as_str(),
                    Some("easytier" | "tailscale" | "zerotier" | "script" | "exec")
                ) =>
            {
                return Err(Error::Unsafe);
            }
            // Only the in-process SS transports in the packaged kernel are supported.
            "plugin"
                if !matches!(
                    value.as_str(),
                    Some(
                        "obfs"
                            | "v2ray-plugin"
                            | "gost-plugin"
                            | "shadow-tls"
                            | "restls"
                            | "jls"
                            | "kcptun"
                    )
                ) =>
            {
                return Err(Error::Unsafe);
            }
            "type" | "path" | "private-key" | "certificate" | "plugin" | "payload"
            | "size-limit"
                if key != folded =>
            {
                return Err(Error::Unsafe)
            }
            _ => {}
        }
        check_nested(value)?;
    }
    Ok(())
}

fn check_nested(value: &Value) -> Result<()> {
    match value {
        Value::Mapping(map) => check_options(map),
        Value::Sequence(items) => items.iter().try_for_each(check_nested),
        _ => Ok(()),
    }
}

pub(super) fn collect(root: &mut Mapping, changes: &mut Vec<String>) -> Result<Dependencies> {
    let mut deps = Dependencies::default();
    let mut geo = Geo::default();
    for key in ["rules", "sub-rules", "dns", "sniffer"] {
        if let Some(value) = root.get(key) {
            geo.scan(value);
        }
    }
    if let Some(value) = root.get_mut("proxies") {
        deps.node_files(value)?;
    }
    for section in ["proxy-providers", "rule-providers"] {
        let Some(value) = root.get_mut(section).filter(|v| !v.is_null()) else {
            continue;
        };
        let entries = value.as_mapping_mut().ok_or(Error::Invalid)?;
        if entries.len() > 256 {
            return Err(Error::TooLarge);
        }
        for (name, entry) in entries {
            let name = name
                .as_str()
                .filter(|s| !s.trim().is_empty())
                .ok_or(Error::Invalid)?;
            let provider = entry.as_mapping_mut().ok_or(Error::Invalid)?;
            let kind = provider
                .get("type")
                .and_then(Value::as_str)
                .ok_or(Error::Invalid)?;
            if section == "rule-providers" {
                if let Some(payload) = provider.get("payload") {
                    geo.scan(payload);
                }
                if kind != "inline"
                    && provider.get("behavior").and_then(Value::as_str) == Some("classical")
                {
                    // A classical file can itself contain all three kinds of geo rules.
                    geo = Geo {
                        ip: true,
                        site: true,
                        asn: true,
                    };
                }
            } else if let Some(payload) = provider.get_mut("payload") {
                deps.node_files(payload)?;
            }
            match provider.get("type").and_then(Value::as_str) {
                Some("inline")
                    if !provider.contains_key("path") && !provider.contains_key("url") =>
                {
                    if provider
                        .get("payload")
                        .and_then(Value::as_sequence)
                        .is_none_or(Vec::is_empty)
                    {
                        return Err(Error::Invalid);
                    }
                }
                Some("file") if !provider.contains_key("url") => {
                    let path = provider.get_mut("path").ok_or(Error::Unsafe)?;
                    deps.resources.insert(resource_path(path)?);
                }
                Some("http") => {
                    deps.remote(provider, section, name, changes)?;
                }
                _ => return Err(Error::Unsafe),
            }
        }
    }
    if !deps.caches.is_disjoint(&deps.resources) {
        return Err(Error::Unsafe);
    }
    geo.finish(root, &mut deps.domains)?;
    Ok(deps)
}

impl Dependencies {
    fn remote(
        &mut self,
        provider: &mut Mapping,
        section: &str,
        name: &str,
        changes: &mut Vec<String>,
    ) -> Result<()> {
        let url = provider
            .get("url")
            .and_then(Value::as_str)
            .ok_or(Error::Invalid)?;
        self.domains.insert(remote_host(url)?);
        let path = if provider.contains_key("path") {
            resource_path(provider.get_mut("path").ok_or(Error::Unsafe)?)?
        } else {
            let hash = Sha256::digest(format!("{section}\0{name}\0{url}"));
            let path = format!("resources/{hash:x}");
            provider.insert("path".into(), path.as_str().into());
            path
        };
        if !self.caches.insert(path) {
            return Err(Error::Unsafe);
        }
        let limit = if section == "proxy-providers" {
            8 * 1024 * 1024
        } else {
            64 * 1024 * 1024
        };
        if !matches!(provider.get("size-limit").and_then(Value::as_u64), Some(n) if (1..=limit).contains(&n))
        {
            provider.insert("size-limit".into(), limit.into());
            if !changes.iter().any(|s| s == "size-limit") {
                changes.push("size-limit".to_owned());
            }
        }
        Ok(())
    }

    fn node_files(&mut self, value: &mut Value) -> Result<()> {
        match value {
            Value::Sequence(values) => values.iter_mut().try_for_each(|v| self.node_files(v)),
            Value::Mapping(map) => {
                let raw_key = matches!(
                    map.get("type").and_then(Value::as_str),
                    Some("wireguard" | "masque")
                );
                for (key, v) in map {
                    match key.as_str() {
                        Some("private-key") if raw_key => {
                            // WireGuard and MASQUE expect a Base64 key, never a path.
                            let key = v.as_str().ok_or(Error::Invalid)?;
                            if key.is_empty() || STANDARD.decode(key).is_err() {
                                return Err(Error::Invalid);
                            }
                        }
                        Some("certificate" | "private-key") => {
                            let text = v.as_str().ok_or(Error::Unsafe)?;
                            // On invalid PEM the kernel retries the value as a file name.
                            let pem = text.starts_with("-----BEGIN ")
                                && text.contains('\n')
                                && text.trim_end().ends_with("-----")
                                && !text.contains("..");
                            if !text.is_empty() && !pem {
                                self.resources.insert(resource_path(v)?);
                            }
                        }
                        _ => self.node_files(v)?,
                    }
                }
                Ok(())
            }
            _ => Ok(()),
        }
    }
}

fn resource_path(value: &mut Value) -> Result<String> {
    let input = value.as_str().ok_or(Error::Unsafe)?;
    let path = input.strip_prefix("./").unwrap_or(input);
    if !path.starts_with("resources/")
        || path.len() > 1024
        || path.contains(['\\', ':'])
        || path.chars().any(char::is_control)
        || path
            .split('/')
            .any(|s| matches!(s, "" | "." | "..") || s.len() > 255)
    {
        return Err(Error::Unsafe);
    }
    let path = path.to_owned();
    *value = path.as_str().into();
    Ok(path)
}

fn remote_host(input: &str) -> Result<String> {
    // Reject ambiguous authorities: Go's net/url and WHATWG URLs can disagree on
    // backslashes, percent-escaped hosts and noncanonical numeric addresses.
    if input.contains('\\') || input.chars().any(|c| c.is_control() || c.is_whitespace()) {
        return Err(Error::Unsafe);
    }
    let url = Url::parse(input).map_err(|_| Error::Unsafe)?;
    if !matches!(url.scheme(), "https" | "http") {
        return Err(Error::Unsafe);
    }
    let (scheme, rest) = input.split_once("://").ok_or(Error::Unsafe)?;
    if !scheme.eq_ignore_ascii_case(url.scheme()) || url.port() == Some(0) {
        return Err(Error::Unsafe);
    }
    let authority = rest.split(['/', '?', '#']).next().ok_or(Error::Unsafe)?;
    let host_port = authority.rsplit('@').next().ok_or(Error::Unsafe)?;
    let original = match host_port.rsplit_once(':') {
        Some((h, p)) if p.parse::<u16>().is_ok() => h,
        _ => host_port,
    };
    if !url
        .host_str()
        .is_some_and(|host| host.eq_ignore_ascii_case(original))
    {
        return Err(Error::Unsafe);
    }
    match url.host().ok_or(Error::Unsafe)? {
        Host::Domain(name) if super::manual::valid_domain(name) => Ok(name.to_owned()),
        Host::Ipv4(ip) => Ok(ip.to_string()),
        Host::Ipv6(ip) => Ok(ip.to_string()),
        _ => Err(Error::Unsafe),
    }
}

#[derive(Default)]
struct Geo {
    ip: bool,
    site: bool,
    asn: bool,
}

impl Geo {
    fn scan(&mut self, value: &Value) {
        match value {
            Value::Mapping(map) => {
                for (key, value) in map {
                    self.scan(key);
                    self.scan(value);
                }
            }
            Value::Sequence(items) => items.iter().for_each(|v| self.scan(v)),
            Value::String(s) => {
                // Covers rule lists, logical subexpressions and `geosite:...` DNS policy keys.
                let mut parts = s.split(['(', ')', ',', ':']).map(str::trim).peekable();
                while let Some(token) = parts.next() {
                    match token.to_ascii_uppercase().as_str() {
                        "GEOIP" | "SRC-GEOIP"
                            if parts.peek().is_some_and(|v| !v.eq_ignore_ascii_case("lan")) =>
                        {
                            self.ip = true
                        }
                        "GEOSITE" if parts.peek().is_some() => self.site = true,
                        "IP-ASN" | "SRC-IP-ASN" => self.asn = true,
                        _ => {}
                    }
                }
            }
            _ => {}
        }
    }

    fn finish(mut self, root: &mut Mapping, domains: &mut BTreeSet<String>) -> Result<()> {
        if let Some(dns) = root.get("dns") {
            if dns["fallback"].as_sequence().is_some_and(|v| !v.is_empty()) {
                let filter = &dns["fallback-filter"];
                self.ip |= filter["geoip"].as_bool().unwrap_or(true);
                self.site |= filter["geosite"]
                    .as_sequence()
                    .is_some_and(|v| !v.is_empty());
            }
        }
        let dat = match root.get("geodata-mode") {
            Some(v) => v.as_bool().ok_or(Error::Invalid)?,
            None => false,
        };
        let mut urls = match root.shift_remove("geox-url") {
            None => Mapping::new(),
            Some(Value::Mapping(map)) => map,
            _ => return Err(Error::Invalid),
        };
        for (key, needed) in [
            ("geoip", self.ip && dat),
            ("mmdb", self.ip && !dat),
            ("geosite", self.site),
            ("asn", self.asn),
        ] {
            let host = match urls.get(key) {
                Some(v) if v.as_str() == Some("") && !needed => None,
                Some(v) => Some(remote_host(v.as_str().ok_or(Error::Unsafe)?)?),
                None => None,
            };
            if needed {
                // All four packaged v1.19.35 defaults are hosted here.
                domains.insert(host.unwrap_or_else(|| "github.com".to_owned()));
            } else {
                // Fail closed if a nested rule turns out to need an undeclared download.
                urls.insert(key.into(), "".into());
            }
        }
        root.insert("geox-url".into(), Value::Mapping(urls));
        Ok(())
    }
}
