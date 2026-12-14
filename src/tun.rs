//! The service owns routing. Mihomo receives an already-open, nonpersistent TUN
//! descriptor and never inherits CAP_NET_ADMIN or a caller-supplied route plan.
use crate::{Error, Result};

#[cfg(target_os = "linux")]
mod linux;
#[cfg(target_os = "linux")]
pub use linux::{available, Device, Routes};

#[cfg(not(target_os = "linux"))]
pub fn available() -> bool {
    false
}

/// The addresses below are local to the point-to-point link. Do not install a
/// connected route for an entire fake-IP pool or replace the system resolver.
pub const DEVICE: &str = "gzlclash0";
const V6: &str = "fdfe:dcba:9876::1/126";

pub fn overlay(bytes: &[u8], fd: i32) -> Result<(Vec<u8>, bool)> {
    let mut config: serde_yaml::Value =
        serde_yaml::from_slice(bytes).map_err(|_| Error::Invalid)?;
    let ipv6 = config.get("ipv6").and_then(|v| v.as_bool()).unwrap_or(true);
    let dns = config
        .get("dns")
        .and_then(|v| v.get("enable"))
        .and_then(|v| v.as_bool())
        .unwrap_or(false);
    config["tun"] = serde_yaml::to_value(serde_json::json!({
        "enable":true, "device":DEVICE, "stack":"gvisor", "mtu":1500,
        "file-descriptor":fd, "auto-route":false, "auto-redirect":false,
        "auto-detect-interface":false, "dns-mode":"disabled",
        "dns-hijack": if dns {vec!["any:53","[::]:53"]} else {vec![]},
        "inet6-address": if ipv6 {vec![V6]} else {vec![]},
    }))
    .map_err(|_| Error::Invalid)?;
    Ok((
        serde_yaml::to_string(&config)
            .map_err(|_| Error::Invalid)?
            .into_bytes(),
        ipv6,
    ))
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn runtime_overlay_is_owned_by_service() {
        let (yaml,v6)=overlay(b"ipv6: false\ndns: {enable: true}\ntun: {auto-route: true, file-descriptor: 200, device: wlan0}\n",7).unwrap();
        let cfg: serde_yaml::Value = serde_yaml::from_slice(&yaml).unwrap();
        assert!(!v6);
        assert_eq!(cfg["tun"]["device"], DEVICE);
        assert_eq!(cfg["tun"]["file-descriptor"], 7);
        assert_eq!(cfg["tun"]["auto-route"], false);
        assert_eq!(cfg["tun"]["auto-redirect"], false);
        assert_eq!(cfg["tun"]["dns-hijack"][0], "any:53");
        let (yaml, _) = overlay(b"mode: rule\n", 9).unwrap();
        let cfg: serde_yaml::Value = serde_yaml::from_slice(&yaml).unwrap();
        assert!(cfg["tun"]["dns-hijack"].as_sequence().unwrap().is_empty());
    }
}
