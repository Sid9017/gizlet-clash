//! The service owns routing. Mihomo receives an already-open, nonpersistent TUN
//! descriptor and never inherits CAP_NET_ADMIN or a caller-supplied route plan.
#[cfg(any(target_os = "linux", test))]
use crate::{Error, Result};

#[cfg(any(target_os = "linux", test))]
mod dns;
#[cfg(any(target_os = "linux", test))]
pub(crate) use dns::Dns;
#[cfg(target_os = "linux")]
mod linux;
#[cfg(target_os = "linux")]
mod stub;
#[cfg(target_os = "linux")]
pub use linux::{available, Device, Routes};

#[cfg(not(target_os = "linux"))]
pub fn available() -> bool {
    false
}

/// The addresses below are local to the point-to-point link. Do not install a
/// connected route for an entire fake-IP pool or replace the system resolver.
pub const DEVICE: &str = "gzlclash0";
#[cfg(any(target_os = "linux", test))]
const V6: &str = "fdfe:dcba:9876::1/126";

#[cfg(any(target_os = "linux", test))]
pub(crate) fn overlay(
    mut config: serde_yaml::Value,
    fd: i32,
    ipv6: bool,
    plan: Dns,
) -> Result<Vec<u8>> {
    plan.apply(&mut config)?;
    let dns = plan != Dns::Off;
    // A browser may still have an address cached from before the switch.
    // Keep explicit sniffer settings and existing fake-IP mappings intact.
    if dns && config["dns"]["enhanced-mode"] == "fake-ip" && config.get("sniffer").is_none() {
        config["sniffer"] = serde_yaml::to_value(serde_json::json!({
            "enable": true,
            "parse-pure-ip": true,
            "force-dns-mapping": false,
            "skip-src-address": ["127.0.0.0/8", "::1/128"],
            "sniff": {"TLS": {"ports": ["443"], "override-destination": true}}
        }))
        .map_err(|_| Error::Invalid)?;
    }
    config["tun"] = serde_yaml::to_value(serde_json::json!({
        "enable":true, "device":DEVICE, "stack":"gvisor", "mtu":1500,
        "file-descriptor":fd, "auto-route":false, "auto-redirect":false,
        "auto-detect-interface":false, "dns-mode":"disabled",
        "dns-hijack": if dns {vec!["any:53","[::]:53"]} else {vec![]},
        "inet6-address": if ipv6 {vec![V6]} else {vec![]},
    }))
    .map_err(|_| Error::Invalid)?;
    Ok(serde_yaml::to_string(&config)
        .map_err(|_| Error::Invalid)?
        .into_bytes())
}

#[cfg(test)]
mod tests {
    use super::*;
    fn parse(s: &str) -> serde_yaml::Value {
        let cfg: serde_yaml::Value = serde_yaml::from_str(s).unwrap();
        let ipv6 = cfg["ipv6"].as_bool().unwrap_or(true);
        let dns = if cfg["dns"]["enable"] == false {
            Dns::Off
        } else {
            Dns::Direct
        };
        let yaml = overlay(cfg, 7, ipv6, dns).unwrap();
        serde_yaml::from_slice(&yaml).unwrap()
    }

    #[test]
    fn fake_ip_recovers_missing_https_hostnames_without_overriding_user_policy() {
        let input = "dns: {enable: true, enhanced-mode: fake-ip}\n";
        let cfg = parse(input);
        let sniffer = &cfg["sniffer"];
        assert_eq!(sniffer["enable"], true);
        assert_eq!(sniffer["parse-pure-ip"], true);
        assert_eq!(sniffer["force-dns-mapping"], false);
        assert_eq!(sniffer["sniff"]["TLS"]["ports"][0], "443");
        assert_eq!(sniffer["sniff"]["TLS"]["override-destination"], true);
        for custom in [
            "{enable: false}",
            "{enable: true, sniff: {HTTP: {ports: [80]}}}",
        ] {
            let original = format!("{input}sniffer: {custom}\n");
            assert_eq!(
                parse(&original)["sniffer"],
                serde_yaml::from_str::<serde_yaml::Value>(custom).unwrap()
            );
        }
        for s in [
            "dns: {enable: false, enhanced-mode: fake-ip}",
            "dns: {enable: true, enhanced-mode: redir-host}",
        ] {
            assert!(parse(s).get("sniffer").is_none());
        }
    }

    #[test]
    fn runtime_overlay_is_owned_by_service() {
        let cfg = parse("ipv6: false\ndns: {enable: true}\ntun: {auto-route: true, file-descriptor: 200, device: wlan0}\n");
        assert!(cfg["tun"]["inet6-address"]
            .as_sequence()
            .unwrap()
            .is_empty());
        assert_eq!(cfg["tun"]["device"], DEVICE);
        assert_eq!(cfg["tun"]["file-descriptor"], 7);
        assert_eq!(cfg["tun"]["auto-route"], false);
        assert_eq!(cfg["tun"]["auto-redirect"], false);
        assert_eq!(cfg["tun"]["dns-hijack"][0], "any:53");
        let cfg = parse("mode: rule\n");
        assert_eq!(cfg["dns"]["enable"], true);
        assert_eq!(cfg["dns"]["enhanced-mode"], "fake-ip");
        assert_eq!(cfg["dns"]["nameserver"][0], "system");
        assert!(cfg["dns"].get("listen").is_none());
        let cfg = parse("dns: {enable: false}\n");
        assert_eq!(cfg["dns"]["enable"], false);
        assert!(cfg["tun"]["dns-hijack"].as_sequence().unwrap().is_empty());
    }
}
