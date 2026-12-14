//! Runtime-only DNS policy. The system stub and a direct nameserver require
//! different paths. In particular, never feed the intercepted stub back to DNS.
use crate::{Error, Result};
use serde_yaml::{Mapping, Value};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Dns {
    Off,
    Direct,
    Stub(u16),
}

impl Dns {
    #[cfg(target_os = "linux")]
    pub(crate) fn plan(config: &Value, ports: &[u16]) -> Result<Self> {
        use std::net::{Ipv4Addr, TcpListener, UdpSocket};
        if config["dns"]["enable"] == false {
            return Ok(Self::Off);
        }
        let resolv = std::fs::read_to_string("/etc/resolv.conf").map_err(|_| Error::Network)?;
        if !uses_stub(&resolv) {
            return Ok(Self::Direct);
        }
        // Check both transports before handing the ephemeral port to Mihomo.
        // The actual sockets are checked again before routing any queries.
        for _ in 0..8 {
            let tcp = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).map_err(|_| Error::Network)?;
            let addr = tcp.local_addr().map_err(|_| Error::Network)?;
            if !ports.contains(&addr.port()) && UdpSocket::bind(addr).is_ok() {
                return Ok(Self::Stub(addr.port()));
            }
        }
        Err(Error::Conflict)
    }

    pub(super) fn apply(self, config: &mut Value) -> Result<()> {
        if self == Self::Off {
            return Ok(());
        }
        let dns = &mut config["dns"];
        let defaults = dns.is_null() || dns.as_mapping().is_some_and(Mapping::is_empty);
        if dns.is_null() {
            *dns = Value::Mapping(Mapping::new());
        }
        let dns = dns.as_mapping_mut().ok_or(Error::Invalid)?;
        dns.insert("enable".into(), true.into());
        // Manual profiles have no DNS block. Keep the original system upstream
        // for real lookups and pass proxied destinations to nodes by hostname.
        if defaults {
            dns.insert("enhanced-mode".into(), "fake-ip".into());
        }
        let upstream = match self {
            Self::Stub(port) => {
                dns.insert("listen".into(), format!("127.0.0.1:{port}").into());
                for key in [
                    "nameserver",
                    "default-nameserver",
                    "proxy-server-nameserver",
                    "direct-nameserver",
                    "fallback",
                    "nameserver-policy",
                    "proxy-server-nameserver-policy",
                ] {
                    if let Some(value) = dns.get_mut(key) {
                        avoid_stub_loop(value);
                    }
                }
                // systemd-resolved's proxy socket follows DHCP and is never
                // routed through the stub bridge, including on Wi-Fi handover.
                "127.0.0.54"
            }
            _ => "system",
        };
        if !dns.contains_key("nameserver") {
            dns.insert("nameserver".into(), Value::Sequence(vec![upstream.into()]));
        }
        if dns.get("enhanced-mode").and_then(Value::as_str) == Some("fake-ip")
            && !dns.contains_key("fake-ip-filter")
            && !dns.contains_key("fake-ip-filter-mode")
        {
            // Retain v1.19.35's built-in connectivity check exceptions too.
            let skip = [
                "dns.msftncsi.com",
                "www.msftncsi.com",
                "www.msftconnecttest.com",
                "+.localhost",
                "+.local",
                "+.lan",
                "+.home.arpa",
            ];
            dns.insert(
                "fake-ip-filter".into(),
                Value::Sequence(skip.into_iter().map(Value::from).collect()),
            );
        }
        if !dns.contains_key("nameserver-policy") {
            let mut policy = Mapping::new();
            for suffix in ["+.local", "+.lan", "+.home.arpa"] {
                policy.insert(suffix.into(), upstream.into());
            }
            dns.insert("nameserver-policy".into(), Value::Mapping(policy));
        }
        Ok(())
    }
}

#[cfg(any(target_os = "linux", test))]
fn uses_stub(resolv: &str) -> bool {
    resolv.lines().any(|line| {
        let mut fields = line.split_whitespace();
        fields.next() == Some("nameserver") && fields.next() == Some("127.0.0.53")
    })
}

fn avoid_stub_loop(value: &mut Value) {
    match value {
        Value::Sequence(items) => items.iter_mut().for_each(avoid_stub_loop),
        Value::Mapping(map) => map.values_mut().for_each(avoid_stub_loop),
        Value::String(server) => {
            let (addr, suffix) = server.split_at(server.find('#').unwrap_or(server.len()));
            let (scheme, host) = addr.split_once("://").unwrap_or(("udp", addr));
            if matches!(addr, "system" | "dhcp://system") || scheme.eq_ignore_ascii_case("system") {
                *server = format!("127.0.0.54{suffix}");
            } else if matches!(host, "127.0.0.53" | "127.0.0.53:53") {
                *server = server.replacen("127.0.0.53", "127.0.0.54", 1);
            }
        }
        _ => {}
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_detect_the_system_stub() {
        assert!(uses_stub("# DNS\n  nameserver\t127.0.0.53 # stub\n"));
        assert!(!uses_stub(
            "#nameserver 127.0.0.53\nnameserver 127.0.0.54\nsearch 127.0.0.53"
        ));
    }

    #[test]
    fn rewrite_only_upstream_references_in_stub_mode() {
        let mut cfg: Value = serde_yaml::from_str(
            r#"
dns:
  enable: true
  enhanced-mode: fake-ip
  nameserver: [https://dns.example/dns-query, system, tcp://127.0.0.53:53#DIRECT]
  default-nameserver: [system://]
  direct-nameserver: [dhcp://system]
  proxy-server-nameserver: [192.0.2.1]
  nameserver-policy: {'+.corp': [127.0.0.53, 127.0.0.1:5353]}
  fake-ip-filter: ['+.corp']
"#,
        )
        .unwrap();
        let mut direct = cfg.clone();
        Dns::Direct.apply(&mut direct).unwrap();
        assert_eq!(direct, cfg);
        Dns::Stub(12553).apply(&mut cfg).unwrap();
        let dns = &cfg["dns"];
        assert_eq!(dns["listen"], "127.0.0.1:12553");
        assert_eq!(dns["nameserver"][0], "https://dns.example/dns-query");
        assert_eq!(dns["nameserver"][1], "127.0.0.54");
        assert_eq!(dns["nameserver"][2], "tcp://127.0.0.54:53#DIRECT");
        assert_eq!(dns["direct-nameserver"][0], "127.0.0.54");
        assert_eq!(dns["default-nameserver"][0], "127.0.0.54");
        assert_eq!(dns["proxy-server-nameserver"][0], "192.0.2.1");
        assert_eq!(dns["nameserver-policy"]["+.corp"][0], "127.0.0.54");
        assert_eq!(dns["nameserver-policy"]["+.corp"][1], "127.0.0.1:5353");
        assert_eq!(dns["fake-ip-filter"], direct["dns"]["fake-ip-filter"]);
    }
}
