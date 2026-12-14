//! Files owned by one Gizlet profile. Uploads are never used as live configurations.
use crate::{config, Error, Manual, Preview, Result, State, ID};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::{
    collections::BTreeMap,
    env,
    ffi::CString,
    fs::{self, File, OpenOptions},
    io::{self, Read, Write},
    os::unix::{
        ffi::OsStrExt,
        fs::{DirBuilderExt, MetadataExt, OpenOptionsExt, PermissionsExt},
        io::{AsRawFd, FromRawFd},
    },
    path::{Component, Path, PathBuf},
    sync::atomic::{AtomicU64, Ordering},
    time::{SystemTime, UNIX_EPOCH},
};

pub const MAX_UPLOAD: usize = 8 * 1024 * 1024;
const MAX_RESOURCE: usize = 64 * 1024 * 1024;
const UPLOAD: &str = "config.yaml";
static NEXT: AtomicU64 = AtomicU64::new(0);

#[derive(Clone)]
pub struct Paths {
    pub state: PathBuf,
    pub run: PathBuf,
    pub core: PathBuf,
    pub dev: bool,
}

fn env_path(key: &str) -> Result<PathBuf> {
    env::var_os(key)
        .map(PathBuf::from)
        .filter(|p| p.is_absolute())
        .ok_or(Error::Unavailable)
}

pub fn private_dir(dir: &Path) -> Result<()> {
    match fs::DirBuilder::new().mode(0o700).create(dir) {
        Err(e) if e.kind() != io::ErrorKind::AlreadyExists => return Err(e.into()),
        _ => {}
    }
    let stat = dir.symlink_metadata()?;
    if !stat.is_dir() || stat.uid() != unsafe { libc::geteuid() } || stat.mode() & 0o077 != 0 {
        return Err(Error::Permissions);
    }
    Ok(())
}

impl Paths {
    pub fn from_env() -> Result<Self> {
        let paths = if env::var_os("GIZLET_SERVICE_ID").is_some() {
            if env::var("GIZLET_SERVICE_ID").as_deref() != Ok(ID) {
                return Err(Error::Permissions);
            }
            Self {
                state: env_path("GIZLET_STATE_DIR")?,
                run: env_path("GIZLET_RUNTIME_DIR")?,
                core: env_path("GIZLET_SERVICE_DIR")?.join("bin/mihomo"),
                dev: false,
            }
        } else {
            let dir = env_path("CLASH_DEV_DIR")?;
            private_dir(&dir)?;
            let run = dir.join("run");
            private_dir(&run)?;
            Self {
                state: dir.join("state"),
                run,
                core: env_path("CLASH_CORE")?,
                dev: true,
            }
        };
        private_dir(&paths.state)?;
        private_dir(&paths.state.join("versions"))?;
        private_dir(&paths.state.join("resources"))?;
        paths.ensure_upload()?;
        Ok(paths)
    }
    pub fn api(&self) -> PathBuf {
        self.run.join("m.sock")
    }
    pub fn socket(&self) -> PathBuf {
        self.run.join("s.sock")
    }
    pub fn version(&self, id: &str) -> Result<PathBuf> {
        if id.len() != 32 || !id.bytes().all(|c| c.is_ascii_hexdigit()) {
            return Err(Error::Invalid);
        }
        Ok(self.state.join("versions").join(id))
    }
    fn ensure_upload(&self) -> Result<()> {
        match new_file(&self.state.join(UPLOAD)) {
            Ok(file) => {
                file.sync_all()?;
                Ok(())
            }
            Err(e) if e.kind() == io::ErrorKind::AlreadyExists => Ok(()),
            Err(e) => Err(e.into()),
        }
    }
    pub fn rebuild(&self) -> Result<()> {
        atomic(&self.state.join(UPLOAD), &[])
    }
    pub fn upload(&self) -> Result<Vec<u8>> {
        let mut file = open_under(&self.state, Path::new(UPLOAD))?;
        let before = file.metadata()?;
        if before.mode() & 0o7777 != 0o600 {
            return Err(Error::Permissions);
        }
        if before.len() == 0 {
            return Err(Error::Missing);
        }
        if before.len() > MAX_UPLOAD as u64 {
            return Err(Error::TooLarge);
        }
        // SFTP opens the destination in place. On the handheld's ext4 partition a
        // read lease also refuses a writer stalled halfway through an upload.
        #[cfg(target_os = "linux")]
        let _lease = ReadLease::acquire(&file)?;
        let mut data = Vec::with_capacity(before.len() as usize);
        (&mut file)
            .take(MAX_UPLOAD as u64 + 1)
            .read_to_end(&mut data)?;
        let after = self
            .state
            .join(UPLOAD)
            .symlink_metadata()
            .map_err(|_| Error::Changed)?;
        if data.len() as u64 != before.len() || !same_file(&before, &after) {
            return Err(Error::Changed);
        }
        Ok(data)
    }
    pub fn history(&self) -> Result<History> {
        let path = self.state.join("current.json");
        match read_json(&path) {
            Err(_) if !path.try_exists()? => Ok(History::default()),
            result => result,
        }
    }
    pub fn commit(&self, h: &History) -> Result<()> {
        write_json(&self.state.join("current.json"), h)
    }
    pub fn meta(&self, id: &str) -> Result<Meta> {
        read_json(&self.version(id)?.join("metadata.json"))
    }
    pub fn saved_manual(&self, h: &History) -> Result<Option<Manual>> {
        for slot in [&h.current, &h.previous].into_iter().flatten() {
            let p = self.version(&slot.id)?.join("manual.json");
            if p.try_exists()? {
                return read_json(&p).map(Some);
            }
        }
        Ok(None)
    }
    pub fn clear(&self) -> Result<()> {
        self.commit(&History::default())?;
        for name in ["versions", "resources"] {
            let dir = self.state.join(name);
            fs::remove_dir_all(&dir)?;
            private_dir(&dir)?;
        }
        self.rebuild()
    }
    pub fn prune(&self, h: &History) -> Result<()> {
        for entry in fs::read_dir(self.state.join("versions"))? {
            let e = entry?;
            let Some(id) = e.file_name().to_str().map(String::from) else {
                continue;
            };
            if h.contains(&id) || self.version(&id).is_err() || !e.file_type()?.is_dir() {
                continue;
            }
            if let Ok(_guard) = lock(&e.path().join("lock")) {
                let _ = fs::remove_dir_all(e.path());
            }
        }
        Ok(())
    }
}

#[cfg(target_os = "linux")]
struct ReadLease(i32);
#[cfg(target_os = "linux")]
impl ReadLease {
    fn acquire(file: &File) -> Result<Option<Self>> {
        let fd = file.as_raw_fd();
        unsafe {
            // Ignore SIGIO lease-break notifications; the descriptor is released
            // immediately after reading. Never delay a writer for validation.
            libc::signal(libc::SIGIO, libc::SIG_IGN);
            if libc::fcntl(fd, libc::F_SETLEASE, libc::F_RDLCK) == 0 {
                return Ok(Some(Self(fd)));
            }
        }
        match io::Error::last_os_error().raw_os_error() {
            Some(libc::EAGAIN) => Err(Error::Busy),
            Some(libc::EINVAL | libc::EOPNOTSUPP | libc::EPERM | libc::ENOSYS | libc::EACCES) => {
                Ok(None)
            }
            _ => Err(Error::Storage),
        }
    }
}
#[cfg(target_os = "linux")]
impl Drop for ReadLease {
    fn drop(&mut self) {
        unsafe {
            libc::fcntl(self.0, libc::F_SETLEASE, libc::F_UNLCK);
        }
    }
}

fn same_file(a: &fs::Metadata, b: &fs::Metadata) -> bool {
    (
        a.dev(),
        a.ino(),
        a.len(),
        a.mtime(),
        a.mtime_nsec(),
        a.ctime(),
        a.ctime_nsec(),
    ) == (
        b.dev(),
        b.ino(),
        b.len(),
        b.mtime(),
        b.mtime_nsec(),
        b.ctime(),
        b.ctime_nsec(),
    )
}

/// Walk each component with openat, never opening a link, device or pipe for blocking I/O.
fn open_under(base: &Path, relative: &Path) -> Result<File> {
    let mut current = OpenOptions::new()
        .read(true)
        .custom_flags(libc::O_DIRECTORY | libc::O_NOFOLLOW)
        .open(base)?;
    let mut parts = relative.components().peekable();
    while let Some(part) = parts.next() {
        let Component::Normal(name) = part else {
            return Err(Error::Unsafe);
        };
        let name = CString::new(name.as_bytes()).map_err(|_| Error::Unsafe)?;
        let mut flags = libc::O_NOFOLLOW | libc::O_RDONLY | libc::O_CLOEXEC | libc::O_NONBLOCK;
        if parts.peek().is_some() {
            flags |= libc::O_DIRECTORY;
        }
        let fd = unsafe { libc::openat(current.as_raw_fd(), name.as_ptr(), flags) };
        if fd < 0 {
            return Err(match io::Error::last_os_error().kind() {
                io::ErrorKind::NotFound => Error::Missing,
                _ => Error::Permissions,
            });
        }
        current = unsafe { File::from_raw_fd(fd) };
    }
    let stat = current.metadata()?;
    if !stat.is_file() || stat.nlink() != 1 || stat.uid() != unsafe { libc::geteuid() } {
        return Err(Error::Permissions);
    }
    Ok(current)
}

pub fn digest(data: &[u8]) -> String {
    format!("{:x}", Sha256::digest(data))
}
fn unique() -> String {
    let stamp = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_nanos() as u64;
    format!(
        "{:016x}{:08x}{:08x}",
        stamp,
        std::process::id(),
        NEXT.fetch_add(1, Ordering::Relaxed) as u32
    )
}
fn new_file(path: &Path) -> io::Result<File> {
    OpenOptions::new()
        .create_new(true)
        .write(true)
        .mode(0o600)
        .open(path)
}
pub fn lock(path: &Path) -> Result<File> {
    let file = OpenOptions::new()
        .create(true)
        .truncate(false)
        .read(true)
        .write(true)
        .mode(0o600)
        .custom_flags(libc::O_NOFOLLOW)
        .open(path)?;
    if unsafe { libc::flock(file.as_raw_fd(), libc::LOCK_EX | libc::LOCK_NB) } != 0 {
        return Err(Error::Busy);
    }
    Ok(file)
}
fn atomic(path: &Path, bytes: &[u8]) -> Result<()> {
    let parent = path.parent().ok_or(Error::Storage)?;
    let tmp = parent.join(format!(".tmp-{}", unique()));
    let mut file = new_file(&tmp)?;
    let result = (|| -> Result<()> {
        file.write_all(bytes)?;
        file.sync_all()?;
        fs::rename(&tmp, path)?;
        File::open(parent)?.sync_all()?;
        Ok(())
    })();
    if result.is_err() {
        let _ = fs::remove_file(&tmp);
    }
    result
}
fn write_json(path: &Path, v: &impl Serialize) -> Result<()> {
    atomic(path, &serde_json::to_vec(v).map_err(|_| Error::Storage)?)
}
fn read_json<T: serde::de::DeserializeOwned>(path: &Path) -> Result<T> {
    let f = OpenOptions::new()
        .read(true)
        .custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK)
        .open(path)?;
    if !f.metadata()?.is_file() {
        return Err(Error::Permissions);
    }
    serde_json::from_reader(f.take(MAX_UPLOAD as u64)).map_err(|_| Error::Storage)
}

#[derive(Clone, Default, Serialize, Deserialize)]
pub struct History {
    /// A profile preference, independent of uploaded YAML and rollback versions.
    #[serde(default)]
    pub tun: bool,
    pub current: Option<Slot>,
    pub previous: Option<Slot>,
}
impl History {
    pub fn contains(&self, id: &str) -> bool {
        [&self.current, &self.previous]
            .into_iter()
            .flatten()
            .any(|s| s.id == id)
    }
    pub fn state(&self, paths: &Paths) -> Result<State> {
        let Some(slot) = &self.current else {
            return Ok(State::default());
        };
        let meta = paths.meta(&slot.id)?;
        Ok(State {
            saved: true,
            manual: meta.manual,
            previous: self.previous.is_some(),
            port: meta.ports.first().copied().ok_or(Error::Storage)?,
            mode: slot.mode.clone(),
            digest: meta.digest,
            groups: slot.groups.clone(),
            ..State::default()
        })
    }
}
#[derive(Clone, Serialize, Deserialize)]
pub struct Slot {
    pub id: String,
    pub mode: String,
    pub selected: BTreeMap<String, String>,
    pub groups: Vec<crate::Group>,
}
#[derive(Serialize, Deserialize)]
pub struct Meta {
    pub manual: bool,
    pub digest: String,
    pub runtime_digest: String,
    pub mode: String,
    pub ports: Vec<u16>,
}

pub struct Candidate {
    pub id: String,
    pub dir: PathBuf,
    pub preview: Preview,
    pub manual: Option<Manual>,
    _lock: File,
}
impl Candidate {
    pub fn stage(paths: &Paths, manual: Option<Manual>, port: Option<u16>) -> Result<Self> {
        let raw = match &manual {
            Some(m) => config::manual(m)?,
            None => paths.upload()?,
        };
        let prepared = config::prepare(&raw, port)?;
        let id = unique();
        let dir = paths.version(&id)?;
        private_dir(&dir)?;
        let guard = lock(&dir.join("lock"))?;
        let meta = Meta {
            manual: manual.is_some(),
            digest: digest(&raw),
            runtime_digest: digest(&prepared.yaml),
            mode: prepared.mode,
            ports: prepared.ports,
        };
        let preview = Preview {
            digest: meta.digest.clone(),
            port: *meta.ports.first().ok_or(Error::Invalid)?,
            domains: prepared.domains,
            adjustments: prepared.adjustments,
            validated: false,
        };
        let candidate = Self {
            id,
            dir,
            preview,
            manual,
            _lock: guard,
        };
        let save = (|| -> Result<()> {
            atomic(&candidate.dir.join("original.yaml"), &raw)?;
            atomic(&candidate.dir.join("runtime.yaml"), &prepared.yaml)?;
            write_json(&candidate.dir.join("metadata.json"), &meta)?;
            if let Some(m) = &candidate.manual {
                write_json(&candidate.dir.join("manual.json"), m)?;
            }
            private_dir(&candidate.dir.join("resources"))?;
            for name in prepared.resources {
                let relative = Path::new(&name);
                if !relative.starts_with("resources")
                    || relative
                        .components()
                        .any(|c| !matches!(c, Component::Normal(_)))
                {
                    return Err(Error::Unsafe);
                }
                let mut source = open_under(&paths.state, relative).map_err(|e| {
                    if e == Error::Missing {
                        Error::MissingResource
                    } else {
                        e
                    }
                })?;
                let dest = candidate.dir.join(relative);
                fs::DirBuilder::new()
                    .recursive(true)
                    .mode(0o700)
                    .create(dest.parent().ok_or(Error::Unsafe)?)?;
                let mut file = new_file(&dest)?;
                let count = io::copy(&mut (&mut source).take(MAX_RESOURCE as u64 + 1), &mut file)?;
                if count > MAX_RESOURCE as u64 {
                    return Err(Error::TooLarge);
                }
                file.set_permissions(fs::Permissions::from_mode(0o600))?;
                file.sync_all()?;
            }
            File::open(&candidate.dir)?.sync_all()?;
            File::open(paths.state.join("versions"))?.sync_all()?;
            Ok(())
        })();
        if let Err(e) = save {
            let _ = fs::remove_dir_all(&candidate.dir);
            return Err(e);
        }
        Ok(candidate)
    }
    pub fn check_source(&self, paths: &Paths) -> Result<()> {
        if self.manual.is_none() && digest(&paths.upload()?) != self.preview.digest {
            return Err(Error::Changed);
        }
        Ok(())
    }
}
