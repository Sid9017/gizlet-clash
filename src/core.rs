//! Own exactly one foreground Mihomo process. Keep its REST API on a private Unix socket.
use crate::{
    storage::{digest, Paths, Slot},
    Error, Group, Result,
};
use serde_json::{json, Value};
#[cfg(target_os = "linux")]
use std::os::unix::process::CommandExt;
use std::{
    fs,
    io::{Read, Write},
    net::{Ipv4Addr, TcpStream},
    os::unix::net::UnixStream,
    path::{Path, PathBuf},
    process::{Child, Command, Stdio},
    thread,
    time::{Duration, Instant},
};

fn command(paths: &Paths, dir: &Path, test: bool) -> Command {
    let mut cmd = Command::new(&paths.core);
    cmd.env_clear()
        .current_dir(dir)
        .env("HOME", dir)
        .env("GOMEMLIMIT", "128MiB")
        .env("GOMAXPROCS", "2")
        .args(["-d"])
        .arg(dir)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null());
    if test {
        cmd.arg("-t").arg("-f").arg(dir.join("runtime.yaml"));
    } else {
        cmd.arg("-ext-ctl-unix").arg(paths.api());
    }
    // Only async-signal-safe calls between fork and exec. A large virtual mapping
    // is required by Go on 64-bit targets, well above its physical heap budget.
    #[cfg(target_os = "linux")]
    unsafe {
        let parent = libc::getpid();
        cmd.pre_exec(move || {
            if libc::prctl(libc::PR_SET_PDEATHSIG, libc::SIGKILL) < 0 || libc::getppid() != parent {
                return Err(std::io::Error::last_os_error());
            }
            if libc::prctl(
                libc::PR_CAP_AMBIENT,
                libc::PR_CAP_AMBIENT_CLEAR_ALL,
                0,
                0,
                0,
            ) < 0
            {
                return Err(std::io::Error::last_os_error());
            }
            let cap = libc::rlimit {
                rlim_cur: 1536 * 1024 * 1024,
                rlim_max: 1536 * 1024 * 1024,
            };
            if test && libc::setrlimit(libc::RLIMIT_AS, &cap) != 0 {
                return Err(std::io::Error::last_os_error());
            }
            Ok(())
        });
    }
    cmd
}

pub fn validate(paths: &Paths, dir: &Path) -> Result<()> {
    let mut child = command(paths, dir, true).spawn().map_err(|_| Error::Core)?;
    let until = Instant::now() + Duration::from_secs(20);
    loop {
        if let Some(exit) = child.try_wait()? {
            return if exit.success() {
                Ok(())
            } else {
                Err(Error::Invalid)
            };
        }
        if Instant::now() >= until {
            let _ = child.kill();
            let _ = child.wait();
            return Err(Error::Timeout);
        }
        thread::sleep(Duration::from_millis(30));
    }
}

fn api(socket: &Path, method: &str, path: &str, data: Option<Value>) -> Result<Value> {
    let mut s = UnixStream::connect(socket).map_err(|_| Error::Core)?;
    s.set_read_timeout(Some(Duration::from_secs(2)))?;
    s.set_write_timeout(Some(Duration::from_secs(2)))?;
    let body = data.map(|v| v.to_string()).unwrap_or_default();
    write!(s,"{method} {path} HTTP/1.0\r\nHost: localhost\r\nConnection: close\r\nContent-Type: application/json\r\nContent-Length: {}\r\n\r\n{body}",body.len()).map_err(|_|Error::Core)?;
    let mut bytes = Vec::new();
    s.take(16 * 1024 * 1024)
        .read_to_end(&mut bytes)
        .map_err(|_| Error::Core)?;
    let split = bytes
        .windows(4)
        .position(|w| w == b"\r\n\r\n")
        .ok_or(Error::Core)?;
    let status = std::str::from_utf8(&bytes[..split])
        .ok()
        .and_then(|h| h.split_whitespace().nth(1))
        .ok_or(Error::Core)?;
    if !matches!(status, "200" | "204") {
        return Err(Error::Core);
    }
    let bytes = &bytes[split + 4..];
    if bytes.is_empty() {
        return Ok(Value::Null);
    }
    serde_json::from_slice(bytes).map_err(|_| Error::Core)
}

fn group_list(raw: &Value, mode: &str) -> Result<Vec<Group>> {
    let proxies = raw["proxies"].as_object().ok_or(Error::Core)?;
    Ok(proxies
        .iter()
        .filter_map(|(name, v)| {
            if name == "GLOBAL" && mode != "global" {
                return None;
            }
            let all = v["all"].as_array()?;
            Some(Group {
                name: name.clone(),
                selected: v["now"].as_str().unwrap_or_default().into(),
                choices: all
                    .iter()
                    .filter_map(Value::as_str)
                    .map(String::from)
                    .collect(),
                selectable: v["type"]
                    .as_str()
                    .is_some_and(|ty| ty.eq_ignore_ascii_case("Selector")),
            })
        })
        .collect())
}

fn encode_group(name: &str) -> String {
    name.bytes().fold(String::new(), |mut p, c| {
        if c.is_ascii_alphanumeric() || b"_-~.".contains(&c) {
            p.push(c as char);
        } else {
            use std::fmt::Write;
            let _ = write!(p, "%{c:02X}");
        }
        p
    })
}

pub struct Core {
    child: Child,
    socket: PathBuf,
    #[cfg(target_os = "linux")]
    routes: Option<crate::tun::Routes>,
}
impl Core {
    pub fn start(paths: &Paths, slot: &mut Slot, tun: bool) -> Result<Self> {
        let dir = paths.version(&slot.id)?;
        let meta = paths.meta(&slot.id)?;
        let bytes = fs::read(dir.join("runtime.yaml"))?;
        if digest(&bytes) != meta.runtime_digest {
            return Err(Error::Changed);
        }
        let socket = paths.api();
        let _ = fs::remove_file(&socket);
        let mut cmd = command(paths, &dir, false);
        #[cfg(not(target_os = "linux"))]
        if tun {
            return Err(Error::Unavailable);
        }
        #[cfg(target_os = "linux")]
        let (link, bytes, ipv6, dns) = if tun {
            let cfg: serde_yaml::Value =
                serde_yaml::from_slice(&bytes).map_err(|_| Error::Invalid)?;
            let ipv6 = cfg.get("ipv6").and_then(|v| v.as_bool()).unwrap_or(true);
            let dns = crate::tun::Dns::plan(&cfg, &meta.ports)?;
            let device = crate::tun::Device::create(ipv6)?;
            device.inherit(&mut cmd);
            let bytes = crate::tun::overlay(cfg, device.fd(), ipv6, dns)?;
            (Some(device), bytes, ipv6, dns)
        } else {
            (None, bytes, false, crate::tun::Dns::Off)
        };
        // Bind the exact checked bytes to this process. Never persist an fd or
        // alternate TUN configuration in a profile snapshot.
        let child = cmd
            .args(["-f", "-"])
            .stdin(Stdio::piped())
            .spawn()
            .map_err(|_| Error::Core)?;
        #[cfg(target_os = "linux")]
        drop(link);
        let mut core = Self {
            child,
            socket,
            #[cfg(target_os = "linux")]
            routes: None,
        };
        core.child
            .stdin
            .take()
            .ok_or(Error::Core)?
            .write_all(&bytes)
            .map_err(|_| Error::Core)?;
        let until = Instant::now() + Duration::from_secs(9);
        while !core.exited()? {
            if core.socket.exists() && core.health(&meta.ports).is_ok() {
                core.set_mode(&slot.mode)?;
                for (name, node) in &slot.selected {
                    core.select(name, node)?;
                }
                core.refresh(slot)?;
                #[cfg(target_os = "linux")]
                if tun {
                    let cfg = core.get("/configs")?;
                    if cfg["tun"]["enable"] != true || cfg["tun"]["device"] != crate::tun::DEVICE {
                        return Err(Error::Network);
                    }
                    core.routes = Some(crate::tun::Routes::install(ipv6, dns)?);
                }
                return Ok(core);
            }
            if Instant::now() >= until {
                break;
            }
            thread::sleep(Duration::from_millis(60));
        }
        if meta.ports.iter().any(|p| {
            TcpStream::connect_timeout(
                &(Ipv4Addr::LOCALHOST, *p).into(),
                Duration::from_millis(100),
            )
            .is_ok()
        }) {
            Err(Error::Conflict)
        } else {
            Err(Error::Core)
        }
    }
    fn get(&self, path: &str) -> Result<Value> {
        api(&self.socket, "GET", path, None)
    }
    fn health(&self, ports: &[u16]) -> Result<()> {
        if !self.get("/version")?["version"].is_string() {
            return Err(Error::Core);
        }
        let settings = self.get("/configs")?;
        if settings["allow-lan"] != false || !settings["mode"].is_string() {
            return Err(Error::Core);
        }
        for port in ports {
            if !["port", "mixed-port", "socks-port"]
                .iter()
                .any(|key| settings[*key].as_u64() == Some(*port as u64))
            {
                return Err(Error::Conflict);
            }
            TcpStream::connect_timeout(
                &(Ipv4Addr::LOCALHOST, *port).into(),
                Duration::from_millis(200),
            )
            .map_err(|_| Error::Conflict)?;
        }
        Ok(())
    }
    pub fn refresh(&self, slot: &mut Slot) -> Result<()> {
        let settings = self.get("/configs")?;
        let mode = settings["mode"].as_str().ok_or(Error::Core)?.to_lowercase();
        let groups = group_list(&self.get("/proxies")?, &mode)?;
        slot.mode = mode;
        slot.groups = groups;
        Ok(())
    }
    pub fn set_mode(&self, mode: &str) -> Result<()> {
        if !matches!(mode, "global" | "direct" | "rule") {
            return Err(Error::Invalid);
        }
        api(
            &self.socket,
            "PATCH",
            "/configs",
            Some(json!({"mode":mode})),
        )?;
        if self.get("/configs")?["mode"] != mode {
            return Err(Error::Core);
        }
        Ok(())
    }
    pub fn select(&self, group: &str, node: &str) -> Result<()> {
        let route = format!("/proxies/{}", encode_group(group));
        let actual = self.get(&route)?;
        if actual["type"] != "Selector"
            || !actual["all"]
                .as_array()
                .is_some_and(|a| a.iter().any(|n| n == node))
        {
            return Err(Error::Invalid);
        }
        api(&self.socket, "PUT", &route, Some(json!({"name":node})))?;
        if self.get(&route)?["now"] != node {
            return Err(Error::Core);
        }
        Ok(())
    }
    pub fn tun_enabled(&self) -> bool {
        #[cfg(target_os = "linux")]
        {
            self.routes.is_some()
        }
        #[cfg(not(target_os = "linux"))]
        {
            false
        }
    }
    pub fn routes_healthy(&mut self) -> bool {
        #[cfg(target_os = "linux")]
        if let Some(routes) = &mut self.routes {
            return routes.healthy();
        }
        true
    }
    pub fn exited(&mut self) -> Result<bool> {
        Ok(self.child.try_wait()?.is_some())
    }
}
impl Drop for Core {
    fn drop(&mut self) {
        #[cfg(target_os = "linux")]
        self.routes.take();
        if !matches!(self.child.try_wait(), Ok(Some(_))) {
            unsafe {
                libc::kill(self.child.id() as i32, libc::SIGTERM);
            }
            let until = Instant::now() + Duration::from_secs(3);
            while Instant::now() < until && matches!(self.child.try_wait(), Ok(None)) {
                thread::sleep(Duration::from_millis(30));
            }
            let _ = self.child.kill();
            let _ = self.child.wait();
        }
        let _ = fs::remove_file(&self.socket);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn groups_are_not_synthesized() {
        let raw = json!({"proxies":{"节点 1":{"type":"Selector","now":"edge","all":["edge"]},"GLOBAL":{"type":"Selector","all":["DIRECT"]},"edge":{"type":"Vless"}}});
        let g = group_list(&raw, "rule").unwrap();
        assert_eq!(g.len(), 1);
        assert_eq!(g[0].choices, ["edge"]);
        assert_eq!(encode_group("组 1/a"), "%E7%BB%84%201%2Fa");
        assert_eq!(group_list(&raw, "global").unwrap().len(), 2);
    }
}
