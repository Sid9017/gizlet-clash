//! Called by the settings worker, never on the frame loop.
use crate::{
    core,
    ipc::{self, Request},
    storage::{Candidate, Paths},
    Action, Error, Manual, Reply, Result, State, ID,
};
use std::{
    fs,
    net::{IpAddr, Ipv4Addr, Ipv6Addr},
    os::unix::net::UnixStream,
    process::{Command, Stdio},
    thread,
    time::{Duration, Instant},
};

pub struct Client {
    paths: Paths,
    candidate: Option<Candidate>,
}

impl Client {
    pub fn new() -> Result<Self> {
        Ok(Self {
            paths: Paths::from_env()?,
            candidate: None,
        })
    }
    fn request(&self, r: Request) -> Result<State> {
        let mut stream = UnixStream::connect(self.paths.socket()).map_err(|_| Error::Stopped)?;
        ipc::send(&mut stream, &r)?;
        let response: ipc::Response = ipc::receive(
            &mut stream,
            16 * 1024 * 1024,
            if matches!(r, Request::Status) { 6 } else { 35 },
        )?;
        response
    }
    fn state(&self) -> Result<State> {
        match self.request(Request::Status) {
            Err(Error::Stopped) => self.paths.history()?.state(&self.paths),
            result => result,
        }
    }
    fn gizlet(&self, op: &str) -> Result<()> {
        let status = Command::new("gizlet")
            .args(["service", op, ID])
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status()
            .map_err(|_| Error::Unavailable)?;
        if status.success() {
            Ok(())
        } else {
            Err(Error::Unavailable)
        }
    }
    fn ensure_service(&self) -> Result<()> {
        if self.request(Request::Status).is_ok() {
            return Ok(());
        }
        if self.paths.dev {
            let exe = std::env::current_exe()?.with_file_name("clash-service");
            let mut child = Command::new(exe)
                .stdin(Stdio::null())
                .stdout(Stdio::null())
                .stderr(Stdio::null())
                .spawn()
                .map_err(|_| Error::Unavailable)?;
            thread::spawn(move || {
                let _ = child.wait();
            });
        } else {
            self.gizlet("start")?;
        }
        let deadline = Instant::now() + Duration::from_secs(15);
        while Instant::now() < deadline {
            if self.request(Request::Status).is_ok() {
                return Ok(());
            }
            thread::sleep(Duration::from_millis(80));
        }
        Err(Error::Timeout)
    }
    fn stop(&self) -> Result<()> {
        if self.paths.dev {
            match self.request(Request::Stop) {
                Ok(_) | Err(Error::Stopped) => {}
                Err(e) => return Err(e),
            }
        } else {
            self.gizlet("stop")?;
        }
        let deadline = Instant::now() + Duration::from_secs(4);
        while UnixStream::connect(self.paths.socket()).is_ok() {
            if Instant::now() >= deadline {
                return Err(Error::Timeout);
            }
            thread::sleep(Duration::from_millis(40));
        }
        Ok(())
    }
    fn discard(&mut self) {
        if let Some(c) = self.candidate.take() {
            if self.paths.history().is_ok_and(|h| !h.contains(&c.id)) {
                let _ = fs::remove_dir_all(&c.dir);
            }
        }
    }
    fn validate(&mut self) -> Result<()> {
        let c = self.candidate.as_mut().ok_or(Error::Missing)?;
        c.check_source(&self.paths)?;
        core::validate(&self.paths, &c.dir)?;
        c.preview.validated = true;
        Ok(())
    }
    fn stage(&mut self, m: Option<Manual>, port: Option<u16>) -> Result<()> {
        self.discard();
        let c = Candidate::stage(&self.paths, m, port)?;
        let offline = c.preview.domains.is_empty();
        self.candidate = Some(c);
        if offline {
            self.validate()?;
        }
        Ok(())
    }
    fn handle(&mut self, action: Action) -> Result<()> {
        match action {
            Action::Status => {}
            Action::Read => self.stage(None, None)?,
            Action::Rebuild => {
                self.discard();
                self.paths.rebuild()?;
            }
            Action::ValidateManual(m) => self.stage(Some(m), None)?,
            Action::ConfirmDependencies => self.validate()?,
            Action::Port(port) => {
                let c = self.candidate.as_ref().ok_or(Error::Missing)?;
                c.check_source(&self.paths)?;
                self.stage(c.manual.clone(), Some(port))?;
            }
            Action::Apply => {
                let c = self.candidate.as_ref().ok_or(Error::Missing)?;
                if !c.preview.validated {
                    return Err(Error::Invalid);
                }
                c.check_source(&self.paths)?;
                self.ensure_service()?;
                self.request(Request::Apply(c.id.clone()))?;
                self.discard();
            }
            Action::Start => {
                self.ensure_service()?;
                self.request(Request::Start)?;
            }
            Action::Stop => self.stop()?,
            Action::Restore => {
                self.discard();
                let mut h = self.paths.history()?;
                if h.previous.is_none() {
                    return Err(Error::Missing);
                }
                if self.state()?.running {
                    self.request(Request::Restore)?;
                } else {
                    if self.request(Request::Status).is_ok() {
                        self.stop()?;
                    }
                    std::mem::swap(&mut h.current, &mut h.previous);
                    self.paths.commit(&h)?;
                }
            }
            Action::Clear => {
                self.discard();
                if self.request(Request::Status).is_ok() {
                    self.stop()?;
                }
                self.paths.clear()?;
            }
            Action::Mode(mode) => {
                self.request(Request::Mode(mode))?;
            }
            Action::Select { group, node } => {
                self.request(Request::Select { group, node })?;
            }
            Action::Tun(enable) => {
                self.request(Request::Tun(enable))?;
            }
            Action::Discard => self.discard(),
        }
        Ok(())
    }
    pub fn execute(&mut self, action: Action) -> Reply {
        let mut error = self.handle(action).err();
        let state = self.state().unwrap_or_else(|e| {
            error.get_or_insert(e);
            State::default()
        });
        let manual = self
            .paths
            .history()
            .and_then(|h| self.paths.saved_manual(&h))
            .unwrap_or_default();
        Reply {
            state,
            preview: self.candidate.as_ref().map(|c| c.preview.clone()),
            manual,
            error,
        }
    }
}
impl Drop for Client {
    fn drop(&mut self) {
        self.discard();
    }
}

/// Use only a local physical-network address, never an external discovery endpoint.
pub fn lan_ip() -> Option<IpAddr> {
    let mut list = std::ptr::null_mut();
    if unsafe { libc::getifaddrs(&mut list) } != 0 {
        return None;
    }
    let mut item = list;
    let mut ip6 = None;
    let mut ip4 = None;
    while !item.is_null() {
        let iface = unsafe { &*item };
        item = iface.ifa_next;
        if iface.ifa_addr.is_null()
            || iface.ifa_name.is_null()
            || iface.ifa_flags & libc::IFF_UP as u32 == 0
            || iface.ifa_flags & ((libc::IFF_LOOPBACK | libc::IFF_POINTOPOINT) as u32) != 0
        {
            continue;
        }
        let name = unsafe { std::ffi::CStr::from_ptr(iface.ifa_name) }.to_bytes();
        if !["en", "eth", "wl", "usb", "rndis"]
            .iter()
            .any(|n| name.starts_with(n.as_bytes()))
        {
            continue;
        }
        match unsafe { (*iface.ifa_addr).sa_family } as i32 {
            libc::AF_INET => {
                let bytes = unsafe {
                    (*(iface.ifa_addr as *const libc::sockaddr_in))
                        .sin_addr
                        .s_addr
                        .to_ne_bytes()
                };
                let addr = Ipv4Addr::from(bytes);
                if !addr.is_loopback() && !addr.is_unspecified() && !addr.is_link_local() {
                    ip4 = Some(IpAddr::V4(addr));
                    break;
                }
            }
            libc::AF_INET6 => {
                let bytes = unsafe {
                    (*(iface.ifa_addr as *const libc::sockaddr_in6))
                        .sin6_addr
                        .s6_addr
                };
                let addr = Ipv6Addr::from(bytes);
                if !addr.is_loopback() && !addr.is_unspecified() && !addr.is_unicast_link_local() {
                    ip6 = Some(IpAddr::V6(addr));
                }
            }
            _ => {}
        }
    }
    unsafe { libc::freeifaddrs(list) };
    ip4.or(ip6)
}
