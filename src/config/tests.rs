use super::*;
use crate::{Manual, Protocol};
use base64::{engine::general_purpose::URL_SAFE_NO_PAD, Engine};

fn decode(yaml: &[u8]) -> Value {
    serde_yaml::from_slice(yaml).unwrap()
}

fn direct(settings: &str) -> Result<Prepared> {
    prepare(
        format!("rules: ['MATCH,DIRECT']\n{settings}").as_bytes(),
        None,
    )
}

fn form(protocol: Protocol) -> Manual {
    Manual {
        protocol,
        name: "节点: '测试' #1".into(),
        server: "proxy.example.com".into(),
        port: 443,
        uuid: "00000000-0000-4000-8000-000000000001".into(),
        servername: "front.example.org".into(),
        fingerprint: "Chrome".into(),
        public_key: URL_SAFE_NO_PAD.encode([1; 32]),
        short_id: "00123456".into(),
        mlkem: true,
        udp: true,
        cipher: "AES-256-GCM".into(),
        ..Manual::default()
    }
}

#[test]
fn manual_roundtrips_each_protocol_and_only_its_own_fields() {
    for (protocol, kind) in [
        (Protocol::Http, "http"),
        (Protocol::Socks5, "socks5"),
        (Protocol::Shadowsocks, "ss"),
        (Protocol::Vless, "vless"),
    ] {
        let mut m = form(protocol);
        m.username = "user".into();
        m.password = " #p: 'a' *b".into();
        let result = prepare(&manual(&m).unwrap(), None).unwrap();
        assert_eq!(result.ports, [7890]);
        assert!(result.domains.is_empty() && result.resources.is_empty());
        let cfg = decode(&result.yaml);
        let node = &cfg["proxies"][0];
        assert_eq!(node["name"], m.name);
        assert_eq!(node["type"], kind);
        let group = &cfg["proxy-groups"][0];
        assert_eq!(group["type"], "select");
        assert_eq!(group["proxies"][0], m.name);
        assert_eq!(group["proxies"][1], "DIRECT");
        assert_eq!(
            cfg["rules"][0],
            format!("MATCH,{}", group["name"].as_str().unwrap())
        );
        if protocol == Protocol::Vless {
            assert!(node.get("password").is_none());
            assert_eq!(node["flow"], "xtls-rprx-vision");
            assert_eq!(node["client-fingerprint"], "chrome");
            assert_eq!(node["network"], "tcp");
            assert_eq!(node["servername"], m.servername);
            assert_eq!(node["tls"], true);
            assert_eq!(node["udp"], true);
            assert_eq!(node["reality-opts"]["public-key"], m.public_key);
            assert_eq!(node["reality-opts"]["short-id"], m.short_id);
            assert_eq!(node["reality-opts"]["support-x25519mlkem768"], true);
        } else {
            assert!(node.get("uuid").is_none());
            assert_eq!(node["password"], m.password);
            if protocol == Protocol::Shadowsocks {
                assert!(node.get("username").is_none());
                assert_eq!(node["cipher"], "aes-256-gcm");
            } else {
                assert_eq!(node["username"], m.username);
            }
        }
    }
}

#[test]
fn form_validates_before_serialization() {
    let mut m = form(Protocol::Socks5);
    m.server = "[2001:db8::1]".into();
    assert_eq!(
        decode(&manual(&m).unwrap())["proxies"][0]["server"],
        "2001:db8::1"
    );
    for host in [
        "",
        "a:1234",
        "http://example.org",
        "a b",
        "a@b",
        "foo/bar",
        "x\nabc",
        "a..b",
    ] {
        m.server = host.into();
        assert_eq!(manual(&m), Err(Error::Invalid));
    }
    let mut m = form(Protocol::Http);
    m.password = "no username".into();
    assert_eq!(manual(&m), Err(Error::Invalid));
    m.username = "user".into();
    m.port = 0;
    assert_eq!(manual(&m), Err(Error::Invalid));
    m.port = u16::MAX;
    m.name = "DIRECT".into();
    assert_eq!(manual(&m), Err(Error::Invalid));
    assert_eq!(manual(&form(Protocol::Shadowsocks)), Err(Error::Invalid));
    let mut m = form(Protocol::Vless);
    for invalid in ["xyz", "123", "001122334455667788"] {
        m.short_id = invalid.into();
        assert_eq!(manual(&m), Err(Error::Invalid));
    }
    m.short_id.clear(); // Empty is an allowed REALITY short ID.
    assert!(manual(&m).is_ok());
    m.public_key = "invalid".into();
    assert_eq!(manual(&m), Err(Error::Invalid));
    let mut m = form(Protocol::Vless);
    m.uuid = "not-a-uuid".into();
    assert_eq!(manual(&m), Err(Error::Invalid));
}

#[test]
fn limits_listeners_but_keeps_authentication_and_dns_policy() {
    let result = direct(
        r#"
mode: GLOBAL
bind-address: '*'
allow-lan: true
authentication: ['test:pw:extra']
skip-auth-prefixes: [127.0.0.0/8]
external-controller: 0.0.0.0:9090
external-controller-unix: /tmp/other
external-controller-pipe: example
external-controller-tls: 0.0.0.0:9091
external-controller-cors: {allow-origins: ['*']}
external-doh-server: /dns-query
external-ui: /tmp/panel
external-ui-url: https://panel.example.com/
secret: hidden
listeners: [{name: lan, type: mixed, port: 9999}]
tunnels: ['tcp,127.0.0.1:9901,localhost:8080,DIRECT']
redir-port: 8412
tproxy-port: 8413
ss-config: hidden
vmess-config: hidden
tuic-server: {enable: true}
iptables: {enable: true}
tun: {enable: true, auto-route: true, file-descriptor: 5}
dns:
  enable: true
  ipv6: false
  listen: 0.0.0.0:5353
  enhanced-mode: fake-ip
  fake-ip-range: 198.18.0.1/16
  nameserver: [https://dns.example.com/dns-query, https://doh.example.org/dns-query]
"#,
    )
    .unwrap();
    assert_eq!(result.ports, [7890]);
    assert_eq!(result.mode, "global");
    assert!(result.domains.is_empty());
    assert!(result.adjustments.iter().all(|v| !v.contains("hidden")));
    let cfg = decode(&result.yaml);
    assert_eq!(cfg["authentication"][0], "test:pw:extra");
    assert_eq!(cfg["allow-lan"], false);
    assert_eq!(cfg["bind-address"], "127.0.0.1");
    assert_eq!(cfg["tun"]["enable"], false);
    assert!(cfg["tun"].get("file-descriptor").is_none());
    assert!(cfg["dns"].get("listen").is_none());
    assert_eq!(cfg["dns"]["enhanced-mode"], "fake-ip");
    assert_eq!(
        cfg["dns"]["nameserver"][1],
        "https://doh.example.org/dns-query"
    );
    for key in cfg.as_mapping().unwrap().keys() {
        let key = key.as_str().unwrap();
        assert!(!key.starts_with("external-"));
        assert!(!matches!(
            key,
            "secret"
                | "listeners"
                | "tunnels"
                | "ss-config"
                | "vmess-config"
                | "tuic-server"
                | "iptables"
                | "redir-port"
                | "tproxy-port"
                | "skip-auth-prefixes"
        ));
    }
    assert!(direct("authentication: ['malformed']").is_err());
}

#[test]
fn port_edit_only_replaces_the_preferred_entry() {
    let raw = b"socks-port: 1080\nport: 8118\nmixed-port: 8022\nrules: ['MATCH,DIRECT']";
    assert_eq!(prepare(raw, None).unwrap().ports, [8022, 8118, 1080]);
    assert_eq!(prepare(raw, Some(8666)).unwrap().ports, [8666, 8118, 1080]);
    assert!(matches!(prepare(raw, Some(1080)), Err(Error::Conflict)));
    assert!(prepare(raw, Some(0)).is_err());
    assert_eq!(
        direct("mixed-port: 0\nsocks-port: 65535").unwrap().ports,
        [65535]
    );
    assert_eq!(direct("port: 0").unwrap().ports, [7890]);
    assert!(direct("mixed-port: 65536").is_err());
    assert!(direct("socks-port: -1").is_err());
    assert!(direct("port: 1080\nsocks-port: 1080").is_err());
}

#[test]
fn anchors_merge_bottom_up_before_security_checks_and_keep_group_order() {
    let raw = "\u{feff}---
base: &base {type: trojan, server: edge.example.org, port: 443}
shared: &shared {<<: *base, password: '01234'}
proxies:
  - {<<: *shared, name: '第一个'}
  - {<<: [*shared, {port: 1080}], name: '第二个', port: 8443}
proxy-groups:
  - {name: '小组', type: select, proxies: ['第一个']}
  - {name: '主组', type: select, proxies: ['小组', '第二个']}
<<: {<<: {allow-lan: true, external-controller: '0.0.0.0:9090'}}
rules: ['MATCH,主组']";
    let result = prepare(raw.as_bytes(), None).unwrap();
    let cfg = decode(&result.yaml);
    assert_eq!(cfg["allow-lan"], false);
    assert!(cfg.get("external-controller").is_none());
    assert!(!String::from_utf8(result.yaml).unwrap().contains("<<"));
    assert_eq!(cfg["proxies"][0]["type"], "trojan");
    assert_eq!(cfg["proxies"][1]["password"], "01234");
    assert_eq!(cfg["proxies"][1]["port"], 8443);
    assert_eq!(
        cfg["proxy-groups"][0]["proxies"]
            .as_sequence()
            .unwrap()
            .len(),
        1
    );
    assert_eq!(cfg["proxy-groups"][1]["proxies"][0], "小组");
}

#[test]
fn rejects_non_configs_duplicates_tags_and_unsafe_expansions() {
    for raw in [
        "",
        "# comment",
        "{}",
        "proxies: []",
        "banana: true",
        "https://example.org/sub",
        "dmxlc3M6Ly8=",
        "vless://x",
        "rules: ['MATCH,DIRECT']\n---\nrules: ['MATCH,DIRECT']",
        "rules: ['MATCH,DIRECT']\nrules: ['MATCH,REJECT']",
        "rules: ['MATCH,DIRECT']\ndns: {enable: true, 'enable': false}",
        "rules: ['MATCH,DIRECT']\ndns: {<<: {listen: 1, listen: 2}}",
        "rules: ['MATCH,DIRECT']\n<<: {port: 80}\n<<: {port: 81}",
        "rules: ['MATCH,DIRECT']\n<<: 1",
        "rules: ['MATCH,DIRECT']\nx: !tag {port: 80}",
        "rules: ['MATCH,DIRECT']\nx: &loop [*loop]",
        "rules: ['MATCH,DIRECT']\n1: invalid",
        "rules: ['MATCH,DIRECT']\nx: *undefined",
    ] {
        assert!(prepare(raw.as_bytes(), None).is_err(), "{raw}");
    }
    assert!(prepare(&[0xff, 0], None).is_err());
    assert!(matches!(
        prepare(&vec![0; yaml::MAX_INPUT + 1], None),
        Err(Error::TooLarge)
    ));
    let huge = format!(
        "a: &large '{}'\nb: [{}]",
        "x".repeat(4096),
        "*large,".repeat(100)
    );
    assert!(direct(&huge).is_err());
}

#[test]
fn providers_separate_local_files_from_caches_and_redact_urls() {
    let result = direct(r#"
proxy-providers:
  remote: {type: http, url: 'https://user:pass@Sub.Example.org:8080/p?token=secret', path: ./resources/sub.yaml}
  local: {type: file, path: ./resources/sub/local.yaml}
  embedded: {type: inline, payload: [{type: socks5, name: Local, server: local.example.org, port: 1080}]}
rule-providers:
  ads: {type: http, behavior: domain, url: 'https://sub.example.org/rules?key=value', size-limit: 4096}
  lan: {type: file, behavior: ipcidr, path: resources/lan.mrs, format: mrs}
"#).unwrap();
    assert_eq!(result.domains, ["sub.example.org"]);
    assert_eq!(
        result.resources,
        ["resources/lan.mrs", "resources/sub/local.yaml"]
    );
    let cfg = decode(&result.yaml);
    let remote = &cfg["proxy-providers"]["remote"];
    assert_eq!(remote["path"], "resources/sub.yaml");
    assert_eq!(remote["size-limit"], 8 * 1024 * 1024);
    let ads = &cfg["rule-providers"]["ads"];
    assert!(ads["path"].as_str().unwrap().starts_with("resources/"));
    assert_eq!(ads["size-limit"], 4096);
}

#[test]
fn distinguish_node_resources_from_transport_paths_and_anchor_definitions() {
    let raw = br#"
defaults: &defaults
  external-controller: '0.0.0.0:9090'
  allow-lan: true
<<: *defaults
proxies:
  - name: edge
    type: trojan
    server: edge.example.org
    port: 443
    network: ws
    ws-opts: {path: /proxy}
    certificate: ./resources/client.pem
    private-key: resources/client.key
proxy-providers:
  embedded:
    type: inline
    payload: [{name: another, type: ssh, server: ssh.example.org, port: 22, private-key: resources/client.key}]
"#;
    let result = prepare(raw, None).unwrap();
    assert_eq!(
        result.resources,
        ["resources/client.key", "resources/client.pem"]
    );
    let cfg = decode(&result.yaml);
    assert!(cfg.get("defaults").is_none());
    assert!(cfg.get("external-controller").is_none());
    assert_eq!(cfg["proxies"][0]["ws-opts"]["path"], "/proxy");
    assert_eq!(cfg["proxies"][0]["certificate"], "resources/client.pem");
}

#[test]
fn geo_rules_and_implicit_dns_fallback_require_confirmation() {
    let raw = b"rules: ['AND,((GEOIP,US),(GEOSITE,example)),DIRECT', 'SRC-IP-ASN,64500,DIRECT']\ngeox-url: {mmdb: 'https://mm.example.org/file?secret', geosite: 'https://site.example.org/path'}";
    assert_eq!(
        prepare(raw, None).unwrap().domains,
        ["github.com", "mm.example.org", "site.example.org"]
    );
    assert_eq!(
        direct("dns: {fallback: [192.0.2.1]}").unwrap().domains,
        ["github.com"]
    );
    assert!(
        direct("dns: {fallback: [192.0.2.1], fallback-filter: {geoip: false}}")
            .unwrap()
            .domains
            .is_empty()
    );
    assert_eq!(
        direct("dns: {nameserver-policy: {'geosite:cn': '192.0.2.1'}}")
            .unwrap()
            .domains,
        ["github.com"]
    );
    assert_eq!(direct("geodata-mode: true\ngeox-url: {geoip: 'https://geo.example.org/geoip.dat'}\nsub-rules: {inner: ['GEOIP,US,DIRECT']}").unwrap().domains, ["geo.example.org"]);
    assert!(prepare(b"rules: ['GEOIP,LAN,DIRECT']", None)
        .unwrap()
        .domains
        .is_empty());
}

#[test]
fn rejects_unsafe_options_paths_overwrites_and_url_confusion() {
    for field in ["script: {code: 'test'}", "proxies: [{name: x, type: ss, plugin: /bin/test}]", "<<: {<<: {script: test}}",
        "proxies: [{name: x, type: ssh, private-key: /private/key}]", "proxies: [{name: x, type: easytier}]",
        "proxy-providers: {a: {type: http, Path: ../x, url: 'https://example.org/sub'}}",
        "proxy-providers: {a: {type: http, path: resources/x, url: 'https://example.org/sub'}, b: {type: file, path: resources/x}}",
        "rule-providers: {a: {type: http, url: 'https://example.org/sub', path-in-bundle: '../bad'}}",
        "geox-url: {mmdb: 'file:///bad'}"] {
        assert!(direct(field).is_err(), "{field}");
    }
    for path in [
        "",
        "..",
        "resources",
        "./other",
        "../bad",
        "/resources/a",
        "resources/../../bad",
        "resources/.//x",
        "resources\\..\\bad",
        "resources/",
        "resources//x",
    ] {
        let field = format!("proxy-providers: {{a: {{type: file, path: '{path}'}}}}");
        assert!(direct(&field).is_err(), "{path}");
    }
    for url in [
        "file:///bad",
        "ssh://example.org",
        "https://one.example.org\\@two.example.org",
        "http://127.1/a",
        "https:///missing-host",
        "https://h ost/",
    ] {
        let field = format!("proxy-providers: {{a: {{type: http, url: '{url}'}}}}");
        assert!(direct(&field).is_err(), "{url}");
    }
}
