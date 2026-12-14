//! Linux TUN setup for the Gizlet service. The main route table, existing
//! interfaces, resolver configuration and firewall are never modified.
use super::{stub::Stub, Dns, DEVICE, V6};
use crate::{Error, Result};
use serde_json::Value;
use std::{
    fs::{self, File, OpenOptions},
    io::Write,
    os::unix::{fs::OpenOptionsExt, io::AsRawFd, process::CommandExt},
    path::Path,
    process::{Child, Command, Stdio},
};

const TABLE: &str = "20361";
pub(super) const PROTO: &str = "221";
// The R36S image may not resolve protocol names. iproute2 accepts the numeric IP protocol everywhere.
const TCP: &str = "6";
const PREF: u64 = 31000;
const V4: &str = "198.18.0.1/30";
const IP_PATHS: [&str; 4] = ["/usr/sbin/ip", "/sbin/ip", "/usr/bin/ip", "/bin/ip"];
const BYPASS4: &[&str] = &[
    "0.0.0.0/8",
    "10.0.0.0/8",
    "100.64.0.0/10",
    "127.0.0.0/8",
    "169.254.0.0/16",
    "172.16.0.0/12",
    "192.168.0.0/16",
    "224.0.0.0/4",
    "240.0.0.0/4",
];
const BYPASS6: &[&str] = &["::1/128", "fc00::/7", "fe80::/10", "ff00::/8"];

fn ip_path() -> Result<&'static str> {
    IP_PATHS
        .into_iter()
        .find(|s| Path::new(s).is_file())
        .ok_or(Error::Unavailable)
}

pub fn available() -> bool {
    let caps = fs::read_to_string("/proc/self/status").unwrap_or_default();
    let net_admin = caps
        .lines()
        .find_map(|l| l.strip_prefix("CapEff:"))
        .and_then(|v| u64::from_str_radix(v.trim(), 16).ok())
        .is_some_and(|mask| mask & (1 << 12) != 0);
    net_admin
        && ip_path().is_ok()
        && OpenOptions::new()
            .read(true)
            .write(true)
            .open("/dev/net/tun")
            .is_ok()
}

pub(super) fn ip(args: &[&str]) -> Result<Vec<u8>> {
    let result = Command::new(ip_path()?)
        .env_clear()
        .args(args)
        .stdin(Stdio::null())
        .output()
        .map_err(|_| Error::Network)?;
    if !result.status.success() {
        return Err(Error::Network);
    }
    Ok(result.stdout)
}
pub(super) fn rows(args: &[&str]) -> Result<Vec<Value>> {
    serde_json::from_slice(&ip(args)?).map_err(|_| Error::Network)
}
fn families(v6: bool) -> &'static [&'static str] {
    if v6 {
        &["-4", "-6"]
    } else {
        &["-4"]
    }
}
fn iface_exists() -> bool {
    Path::new("/sys/class/net").join(DEVICE).exists()
}

fn preflight(family: &str) -> Result<()> {
    let all = rows(&[family, "-j", "rule", "show"])?;
    if !all
        .iter()
        .any(|r| r["priority"] == 32766 && r["table"] == "main")
        || all.iter().any(|r| {
            r["priority"]
                .as_u64()
                .is_some_and(|p| (PREF..PREF + 32).contains(&p))
                || r["table"] == TABLE
        })
    {
        return Err(Error::Network);
    }
    let routes = rows(&[family, "-j", "route", "show", "table", "all"])?;
    if routes.iter().any(|r| {
        r["table"] == TABLE
            || matches!(
                r["dst"].as_str(),
                Some(
                    "0.0.0.0/1"
                        | "128.0.0.0/1"
                        | "::/1"
                        | "8000::/1"
                        | "198.18.0.0/30"
                        | "fdfe:dcba:9876::/126"
                )
            )
    }) {
        return Err(Error::Network);
    }
    Ok(())
}

/// The kernel destroys the interface and its routes when the last fd closes.
pub struct Device(File);
impl Device {
    pub fn create(ipv6: bool) -> Result<Self> {
        if !available() {
            return Err(Error::Unavailable);
        }
        if iface_exists() {
            return Err(Error::Network);
        }
        for family in families(ipv6) {
            preflight(family)?;
        }
        if rows(&["-4", "-j", "route", "show", "default"])?.is_empty()
            && (!ipv6 || rows(&["-6", "-j", "route", "show", "default"])?.is_empty())
        {
            return Err(Error::Network);
        }
        let f = open_tun(DEVICE)?;
        ip(&["link", "set", "dev", DEVICE, "mtu", "1500", "up"])?;
        ip(&["-4", "address", "add", V4, "dev", DEVICE, "noprefixroute"])?;
        if ipv6 {
            ip(&[
                "-6",
                "address",
                "add",
                V6,
                "dev",
                DEVICE,
                "nodad",
                "noprefixroute",
            ])?;
        }
        Ok(Self(f))
    }
    pub fn fd(&self) -> i32 {
        self.0.as_raw_fd()
    }
    pub fn inherit(&self, cmd: &mut Command) {
        let fd = self.fd();
        // Only the core inherits this descriptor. Keep CLOEXEC on the parent's copy.
        unsafe {
            cmd.pre_exec(move || {
                if libc::fcntl(fd, libc::F_SETFD, 0) < 0 {
                    return Err(std::io::Error::last_os_error());
                }
                Ok(())
            });
        }
    }
}

pub(super) fn open_tun(name: &str) -> Result<File> {
    let f = OpenOptions::new()
        .read(true)
        .write(true)
        .custom_flags(libc::O_NONBLOCK)
        .open("/dev/net/tun")
        .map_err(|_| Error::Unavailable)?;
    // The ifreq union is initialized before the only ioctl. TUN_EXCL prevents
    // ever attaching to somebody else's pre-existing persistent interface.
    let mut req: libc::ifreq = unsafe { std::mem::zeroed() };
    for (dst, b) in req.ifr_name.iter_mut().zip(name.bytes()) {
        *dst = b as libc::c_char;
    }
    req.ifr_ifru.ifru_flags =
        (libc::IFF_TUN | libc::IFF_NO_PI | libc::IFF_TUN_EXCL) as libc::c_short;
    if unsafe { libc::ioctl(f.as_raw_fd(), libc::TUNSETIFF as _, &mut req) } < 0 {
        return Err(Error::Network);
    }
    Ok(f)
}

fn resolved_uid() -> Option<u32> {
    let passwd = fs::read_to_string("/etc/passwd").ok()?;
    let entry = passwd.lines().find(|l| l.starts_with("systemd-resolve:"))?;
    entry.split(':').nth(2)?.parse().ok()
}

fn policy(family: &str, uid: u32, dns: Dns, resolver: Option<u32>) -> Vec<String> {
    let mut rules = vec![
        format!("uidrange {uid}-{uid} goto 32766"),
        format!("ipproto {TCP} sport 22 goto 32766"),
        format!("ipproto {TCP} dport 22 goto 32766"),
    ];
    // Catch locally originated plain DNS before the LAN and connected-route
    // exceptions. The engine and resolved must still reach their upstreams.
    for proto in [TCP, "17"] {
        let selector = format!("iif lo ipproto {proto} dport 53");
        if dns == Dns::Off {
            rules.push(format!("{selector} goto 32766"));
        } else {
            if let Some(r) = resolver {
                rules.push(format!("{selector} uidrange {r}-{r} goto 32766"));
            }
            rules.push(format!("{selector} lookup {TABLE}"));
        }
    }
    for prefix in if family == "-4" { BYPASS4 } else { BYPASS6 } {
        rules.push(format!("to {prefix} goto 32766"));
    }
    // Preserve more-specific routes, including LANs added after switching Wi-Fi.
    rules.push("lookup main suppress_prefixlength 0".into());
    rules.push(format!("iif lo lookup {TABLE}"));
    rules
        .into_iter()
        .enumerate()
        .map(|(i, r)| format!("pref {} {r} protocol {PROTO}", PREF + i as u64))
        .collect()
}
fn batch(family: &str, rules: &str) -> Result<()> {
    let mut child = Command::new(ip_path()?)
        .env_clear()
        .args([family, "-force", "-batch", "-"])
        .stdin(Stdio::piped())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .map_err(|_| Error::Network)?;
    let write = child
        .stdin
        .take()
        .ok_or(Error::Network)?
        .write_all(rules.as_bytes());
    let ok = child.wait()?.success();
    if ok && write.is_ok() {
        Ok(())
    } else {
        Err(Error::Network)
    }
}

// A separate process owns the deletion list. Closing the pipe, including when
// the supervisor dies, removes only our tagged rules in reverse order. Neither
// user configuration nor interface names supplied by YAML are shell input.
const CLEANUP: &str = r#"
trap '' HUP TERM INT
printf 'ready\n'
read -r line || :
failed=0
printf '%s' "$2" | "$1" -4 -force -batch - >/dev/null 2>&1 || failed=1
if [ -n "$3" ]; then printf '%s' "$3" | "$1" -6 -force -batch - >/dev/null 2>&1 || failed=1; fi
exit "$failed"
"#;

pub struct Routes {
    guard: Child,
    cleanup: Vec<String>,
    ipv6: bool,
    dns: Dns,
    stub: Option<Stub>,
}
impl Routes {
    pub(crate) fn install(ipv6: bool, dns: Dns) -> Result<Self> {
        use std::io::Read;
        let uid = unsafe { libc::geteuid() };
        let resolver = resolved_uid();
        let plans: Vec<_> = families(ipv6)
            .iter()
            .map(|family| policy(family, uid, dns, resolver))
            .collect();
        let cleanup: Vec<String> = plans
            .iter()
            .map(|rules| {
                rules
                    .iter()
                    .rev()
                    .map(|r| format!("rule del {r}\n"))
                    .collect()
            })
            .collect();
        let child = Command::new("/bin/sh")
            .env_clear()
            .args(["-c", CLEANUP, "clash-cleanup", ip_path()?])
            .arg(&cleanup[0])
            .arg(cleanup.get(1).map(String::as_str).unwrap_or_default())
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()
            .map_err(|_| Error::Network)?;
        let mut routes = Self {
            guard: child,
            ipv6,
            dns,
            stub: None,
            cleanup,
        };
        let mut ready = [0; 6];
        routes
            .guard
            .stdout
            .take()
            .ok_or(Error::Network)?
            .read_exact(&mut ready)?;
        if &ready != b"ready\n" {
            return Err(Error::Network);
        }
        for (family, rules) in families(ipv6).iter().zip(&plans) {
            ip(&[
                family, "route", "add", "table", TABLE, "default", "dev", DEVICE, "proto", PROTO,
            ])?;
            batch(
                family,
                &rules
                    .iter()
                    .map(|r| format!("rule add {r}\n"))
                    .collect::<String>(),
            )?;
        }
        if !routes.healthy() {
            return Err(Error::Network);
        }
        if let Dns::Stub(port) = dns {
            routes.stub = Some(Stub::install(port)?);
        }
        Ok(routes)
    }
    pub fn healthy(&mut self) -> bool {
        if !iface_exists()
            || !matches!(self.guard.try_wait(), Ok(None))
            || self.stub.as_ref().is_some_and(|stub| !stub.healthy())
        {
            return false;
        }
        let uid = unsafe { libc::geteuid() };
        let other = if uid == 0 { "20002" } else { "0" };
        let mut uplink = false;
        for family in families(self.ipv6) {
            let dst = if *family == "-4" {
                "203.0.113.123"
            } else {
                "2001:db8:dead::123"
            };
            let route = |addr: &str, args: &[&str]| -> Option<String> {
                let mut query = vec![*family, "-j", "route", "get", addr];
                query.extend_from_slice(args);
                rows(&query).ok()?.first()?["dev"]
                    .as_str()
                    .map(str::to_owned)
            };
            if self.dns != Dns::Off {
                let lan = if *family == "-4" {
                    "192.168.255.53"
                } else {
                    "fd00::53"
                };
                for proto in [TCP, "17"] {
                    if route(lan, &["uid", other, "ipproto", proto, "dport", "53"]).as_deref()
                        != Some(DEVICE)
                    {
                        return false;
                    }
                }
            }
            let dev = |args: &[&str]| route(dst, args);
            if dev(&["uid", other]).as_deref() != Some(DEVICE) {
                return false;
            }
            let upstream = dev(&["uid", &uid.to_string()]);
            if upstream.as_deref() == Some(DEVICE) {
                return false;
            }
            for port in ["sport", "dport"] {
                let ssh = dev(&["uid", other, "ipproto", TCP, port, "22"]);
                if ssh.as_deref() == Some(DEVICE) || (upstream.is_some() && ssh.is_none()) {
                    return false;
                }
            }
            uplink |= upstream.is_some();
        }
        uplink
    }
}
impl Drop for Routes {
    fn drop(&mut self) {
        self.stub.take();
        self.guard.stdin.take();
        // If the guard itself died first, the parent still owns the exact
        // selectors. Never flush an entire rule list or another owner's table.
        if !self.guard.wait().is_ok_and(|status| status.success()) {
            for (family, delete) in families(self.ipv6).iter().zip(&self.cleanup) {
                let _ = batch(family, delete);
            }
        }
    }
}
