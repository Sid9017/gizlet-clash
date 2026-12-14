use clash::{
    core::Core,
    ipc::{self, Request},
    storage::{self, History, Paths, Slot},
    Error, Result, State,
};
use std::{
    fs, io,
    os::unix::{fs::PermissionsExt, net::UnixListener},
    sync::atomic::{AtomicBool, Ordering},
    thread,
    time::{Duration, Instant},
};

static STOPPING: AtomicBool = AtomicBool::new(false);
extern "C" fn stop(_: libc::c_int) {
    STOPPING.store(true, Ordering::Relaxed);
}

struct Supervisor {
    paths: Paths,
    history: History,
    core: Option<Core>,
    fault: Option<Error>,
    exit: bool,
}
impl Supervisor {
    fn state(&mut self) -> Result<State> {
        if let (Some(core), Some(slot)) = (&self.core, &mut self.history.current) {
            core.refresh(slot)?;
        }
        let mut state = self.history.state(&self.paths)?;
        state.running = self.core.is_some();
        state.tun = self.core.as_ref().is_some_and(Core::tun_enabled);
        state.tun_available = state.tun || (state.running && clash::tun::available());
        state.fault = self.fault;
        Ok(state)
    }
    fn start(&mut self) -> Result<()> {
        if self.core.is_none() {
            let slot = self.history.current.as_mut().ok_or(Error::Missing)?;
            match Core::start(&self.paths, slot, self.history.tun) {
                Ok(core) => self.core = Some(core),
                Err(_) if self.history.tun => return self.local_fallback(),
                Err(err) => return Err(err),
            }
        }
        self.fault = None;
        Ok(())
    }
    fn local_fallback(&mut self) -> Result<()> {
        self.core.take();
        self.history.tun = false;
        self.fault = Some(Error::Network);
        let slot = self.history.current.as_mut().ok_or(Error::Missing)?;
        self.core = Some(Core::start(&self.paths, slot, false)?);
        self.paths.commit(&self.history)
    }
    fn set_tun(&mut self, enable: bool) -> Result<()> {
        let core = self.core.as_ref().ok_or(Error::Stopped)?;
        if core.tun_enabled() == enable {
            return Ok(());
        }
        if enable && !clash::tun::available() {
            return Err(Error::Unavailable);
        }
        let mut next = self.history.clone();
        next.tun = enable;
        self.switch(next)
    }
    fn switch(&mut self, mut next: History) -> Result<()> {
        let restart = self.core.take().is_some();
        let result = (|| {
            let core = Core::start(
                &self.paths,
                next.current.as_mut().ok_or(Error::Missing)?,
                next.tun,
            )?;
            self.paths.commit(&next)?;
            self.history = next;
            self.core = Some(core);
            self.fault = None;
            Ok(())
        })();
        if let Err(problem) = result {
            if restart && self.start().is_err() {
                self.fault = Some(Error::Core);
                return Err(Error::Core);
            }
            return Err(problem);
        }
        let _ = self.paths.prune(&self.history);
        Ok(())
    }
    fn apply(&mut self, id: String) -> Result<()> {
        if self.history.contains(&id) {
            return Err(Error::Invalid);
        }
        let meta = self.paths.meta(&id)?;
        if !meta.manual && storage::digest(&self.paths.upload()?) != meta.digest {
            return Err(Error::Changed);
        }
        // Reopening the active upload must not reset the chosen mode, pins or rollback slot.
        if let Some(active) = &self.history.current {
            let saved = self.paths.meta(&active.id)?;
            if saved.manual == meta.manual
                && saved.digest == meta.digest
                && saved.runtime_digest == meta.runtime_digest
            {
                return self.start();
            }
        }
        let next = Slot {
            id,
            mode: meta.mode,
            selected: Default::default(),
            groups: Vec::new(),
        };
        self.switch(History {
            tun: self.history.tun,
            current: Some(next),
            previous: self.history.current.clone(),
        })
    }
    fn change(&mut self, req: Request) -> Result<()> {
        let core = self.core.as_ref().ok_or(Error::Stopped)?;
        let mut next = self.history.clone();
        let slot = next.current.as_mut().ok_or(Error::Missing)?;
        match req {
            Request::Mode(mode) => core.set_mode(&mode)?,
            Request::Select { group, node } => {
                core.select(&group, &node)?;
                slot.selected.insert(group, node);
            }
            _ => return Err(Error::Invalid),
        }
        if let Err(e) = core.refresh(slot).and_then(|()| self.paths.commit(&next)) {
            self.core.take();
            if self.start().is_err() {
                self.fault = Some(Error::Core);
            }
            return Err(e);
        }
        self.history = next;
        Ok(())
    }
    fn handle(&mut self, req: Request) -> Result<State> {
        match req {
            Request::Status => {}
            Request::Start => self.start()?,
            Request::Tun(enable) => self.set_tun(enable)?,
            Request::Stop => {
                self.core.take();
                self.exit = true;
            }
            Request::Apply(id) => self.apply(id)?,
            Request::Restore => {
                if self.history.previous.is_none() {
                    return Err(Error::Missing);
                }
                self.switch(History {
                    tun: self.history.tun,
                    current: self.history.previous.clone(),
                    previous: self.history.current.clone(),
                })?;
            }
            Request::Clear => {
                self.core.take();
                self.paths.clear()?;
                self.history = History::default();
                self.fault = None;
            }
            other => self.change(other)?,
        }
        self.state()
    }
}

fn serve() -> Result<()> {
    unsafe {
        libc::umask(0o077);
        libc::signal(libc::SIGTERM, stop as *const () as libc::sighandler_t);
        libc::signal(libc::SIGINT, stop as *const () as libc::sighandler_t);
    }
    let paths = Paths::from_env()?;
    storage::private_dir(&paths.run)?;
    let _lock = storage::lock(&paths.run.join("service.lock"))?;
    let sock = paths.socket();
    let _ = fs::remove_file(&sock);
    let listener = UnixListener::bind(&sock)?;
    fs::set_permissions(&sock, fs::Permissions::from_mode(0o600))?;
    listener.set_nonblocking(true)?;
    let history = paths.history()?;
    let _ = paths.prune(&history);
    let mut supervisor = Supervisor {
        paths,
        history,
        core: None,
        fault: None,
        exit: false,
    };
    if supervisor.history.current.is_some() {
        if let Err(e) = supervisor.start() {
            supervisor.fault = Some(e);
        }
    }
    let mut last_restart = None;
    let mut last_network_check = Instant::now();
    while !STOPPING.load(Ordering::Relaxed) && !supervisor.exit {
        if let Some(core) = supervisor.core.as_mut() {
            if core.exited()? {
                if core.tun_enabled() {
                    if let Err(err) = supervisor.local_fallback() {
                        supervisor.fault = Some(err);
                    }
                    continue;
                }
                supervisor.core.take();
                supervisor.fault = Some(Error::Core);
                if last_restart.is_none_or(|t: Instant| t.elapsed() > Duration::from_secs(30)) {
                    last_restart = Some(Instant::now());
                    let _ = supervisor.start();
                }
            } else if core.tun_enabled() && last_network_check.elapsed() >= Duration::from_secs(3) {
                last_network_check = Instant::now();
                if !core.routes_healthy() {
                    if let Err(err) = supervisor.local_fallback() {
                        supervisor.fault = Some(err);
                    }
                }
            }
        }
        match listener.accept() {
            Ok((mut conn, _)) => {
                let reply =
                    ipc::receive(&mut conn, 65536, 2).and_then(|req| supervisor.handle(req));
                let _ = ipc::send(&mut conn, &reply);
            }
            Err(e) if e.kind() == io::ErrorKind::WouldBlock => {
                thread::sleep(Duration::from_millis(50))
            }
            Err(e) if e.kind() == io::ErrorKind::Interrupted => {}
            Err(e) => return Err(e.into()),
        }
    }
    drop(supervisor);
    let _ = fs::remove_file(sock);
    Ok(())
}
fn main() {
    if let Err(e) = serve() {
        eprintln!("Clash service: {e:?}");
        std::process::exit(1);
    }
}
