//! End-to-end tests with the pinned Mihomo binary. All listeners use loopback.
//! Set CLASH_TEST_CORE and run `cargo test --test service -- --ignored`.
use clash::{client::Client, storage::Paths, Action, Error, State};
use std::{
    env, fs,
    io::{Read, Write},
    net::{TcpListener, TcpStream},
    os::unix::fs::{symlink, MetadataExt, PermissionsExt},
    path::PathBuf,
    process::{Child, Command, Stdio},
    thread,
    time::{Duration, Instant},
};

fn bind() -> TcpListener {
    TcpListener::bind(("127.0.0.1", 0)).unwrap()
}
fn free_port() -> u16 {
    bind().local_addr().unwrap().port()
}

struct Service(Child);
impl Drop for Service {
    fn drop(&mut self) {
        if self.0.try_wait().unwrap().is_none() {
            unsafe {
                libc::kill(self.0.id() as i32, libc::SIGTERM);
            }
        }
        self.0.wait().unwrap();
    }
}
fn launch(paths: &Paths) -> Service {
    let mut service = Service(
        Command::new(env!("CARGO_BIN_EXE_clash-service"))
            .stdin(Stdio::null())
            .spawn()
            .unwrap(),
    );
    let timeout = Instant::now() + Duration::from_secs(12);
    while !paths.socket().exists() {
        assert!(
            Instant::now() < timeout && service.0.try_wait().unwrap().is_none(),
            "service did not start"
        );
        thread::sleep(Duration::from_millis(20));
    }
    service
}
fn config(port: u16) -> String {
    format!("mixed-port: {port}\nallow-lan: true\nmode: rule\nproxy-groups:\n- name: 节点 1\n  type: select\n  proxies: [DIRECT, REJECT]\nrules: [\"MATCH,节点 1\"]\n")
}
fn ok(client: &mut Client, action: Action) -> State {
    let result = client.execute(action);
    assert_eq!(result.error, None);
    result.state
}
fn connect(port: u16) -> TcpStream {
    let s = TcpStream::connect(("127.0.0.1", port)).unwrap();
    s.set_read_timeout(Some(Duration::from_secs(4))).unwrap();
    s
}
fn forward(port: u16, socks: bool) {
    let origin = bind();
    let dest = origin.local_addr().unwrap().port();
    let server = thread::spawn(move || {
        let (mut s, _) = origin.accept().unwrap();
        s.set_read_timeout(Some(Duration::from_secs(4))).unwrap();
        let mut req = Vec::new();
        while !req.ends_with(b"\r\n\r\n") && req.len() < 8192 {
            let mut b = [0];
            s.read_exact(&mut b).unwrap();
            req.push(b[0]);
        }
        assert!(req.starts_with(b"GET /probe HTTP/1."));
        s.write_all(b"HTTP/1.1 200 OK\r\nContent-Length: 7\r\nConnection: close\r\n\r\nclashok")
            .unwrap();
    });
    let mut s = connect(port);
    let prefix = if socks {
        s.write_all(&[5, 1, 0]).unwrap();
        let mut ack = [0; 2];
        s.read_exact(&mut ack).unwrap();
        assert_eq!(ack, [5, 0]);
        s.write_all(&[5, 1, 0, 1, 127, 0, 0, 1, (dest >> 8) as u8, dest as u8])
            .unwrap();
        let mut ack = [0; 10];
        s.read_exact(&mut ack).unwrap();
        assert_eq!(&ack[..2], &[5, 0]);
        String::new()
    } else {
        format!("http://127.0.0.1:{dest}")
    };
    write!(
        s,
        "GET {prefix}/probe HTTP/1.1\r\nHost: 127.0.0.1:{dest}\r\nConnection: close\r\n\r\n"
    )
    .unwrap();
    let mut response = String::new();
    s.read_to_string(&mut response).unwrap();
    assert!(response.contains("clashok"));
    server.join().unwrap();
}

#[test]
#[ignore = "requires a local Mihomo binary, never downloads one"]
fn lifecycle() {
    let root = tempfile::Builder::new()
        .prefix("c")
        .rand_bytes(4)
        .permissions(fs::Permissions::from_mode(0o700))
        .tempdir()
        .unwrap();
    let core = PathBuf::from(env::var_os("CLASH_TEST_CORE").unwrap())
        .canonicalize()
        .unwrap();
    env::remove_var("GIZLET_SERVICE_ID");
    env::set_var("CLASH_DEV_DIR", root.path());
    env::set_var("CLASH_CORE", core);
    let paths = Paths::from_env().unwrap();
    let upload = paths.state.join("config.yaml");
    assert_eq!(upload.metadata().unwrap().mode() & 0o777, 0o600);
    let mut client = Client::new().unwrap();
    let service = launch(&paths);
    assert!(!ok(&mut client, Action::Status).running);
    assert_eq!(client.execute(Action::Read).error, Some(Error::Missing));
    let first = free_port();
    fs::write(&upload, config(first)).unwrap();
    let read = client.execute(Action::Read);
    assert_eq!(read.error, None);
    assert!(read.preview.unwrap().validated);
    fs::write(&upload, "rules: [broken").unwrap();
    assert_eq!(client.execute(Action::Apply).error, Some(Error::Changed));
    assert_eq!(client.execute(Action::Read).error, Some(Error::Invalid));
    fs::write(&upload, config(first)).unwrap();
    ok(&mut client, Action::Read);
    let active = ok(&mut client, Action::Apply);
    assert!(active.running && active.saved && !active.previous && !active.tun_available);
    assert_eq!(active.port, first);
    forward(first, false);
    forward(first, true);
    let selected = ok(
        &mut client,
        Action::Select {
            group: "节点 1".into(),
            node: "REJECT".into(),
        },
    );
    assert_eq!(
        selected
            .groups
            .iter()
            .find(|g| g.name == "节点 1")
            .unwrap()
            .selected,
        "REJECT"
    );
    let mode = ok(&mut client, Action::Mode("direct".into()));
    assert_eq!(mode.mode, "direct");
    let conflict = bind();
    let taken = conflict.local_addr().unwrap().port();
    fs::write(&upload, config(taken)).unwrap();
    ok(&mut client, Action::Read);
    let failed = client.execute(Action::Apply);
    assert_eq!(failed.error, Some(Error::Conflict));
    assert!(failed.state.running);
    assert_eq!(failed.state.port, first);
    forward(first, false);
    let second = free_port();
    ok(&mut client, Action::Port(second));
    let next = ok(&mut client, Action::Apply);
    assert_eq!(next.port, second);
    assert!(next.previous);
    let restored = ok(&mut client, Action::Restore);
    assert_eq!(restored.port, first);
    assert_eq!(restored.mode, "direct");
    let prior = paths.history().unwrap();
    fs::write(&upload, config(first)).unwrap();
    ok(&mut client, Action::Read);
    let reapplied = ok(&mut client, Action::Apply);
    assert_eq!(reapplied.mode, "direct");
    assert_eq!(reapplied.groups, restored.groups);
    let after = paths.history().unwrap();
    assert_eq!(after.current.unwrap().id, prior.current.unwrap().id);
    assert_eq!(after.previous.unwrap().id, prior.previous.unwrap().id);
    assert_eq!(
        fs::read_dir(paths.state.join("versions")).unwrap().count(),
        2
    );
    ok(&mut client, Action::Stop);
    drop(service);
    assert!(TcpStream::connect(("127.0.0.1", first)).is_err());
    let service = launch(&paths);
    let again = ok(&mut client, Action::Status);
    assert!(again.running);
    assert_eq!(
        again
            .groups
            .iter()
            .find(|g| g.name == "节点 1")
            .unwrap()
            .selected,
        "REJECT"
    );
    ok(&mut client, Action::Clear);
    drop(service);
    assert!(!ok(&mut client, Action::Status).saved);
    assert_eq!(upload.metadata().unwrap().len(), 0);
}

#[test]
fn refuses_unsafe_uploads_and_preserves_link_targets() {
    let base = tempfile::tempdir().unwrap();
    let paths = Paths {
        state: base.path().to_owned(),
        run: base.path().join("run"),
        core: PathBuf::new(),
        dev: true,
    };
    let target = base.path().join("target");
    let upload = base.path().join("config.yaml");
    fs::write(&target, b"private").unwrap();
    fs::set_permissions(&target, fs::Permissions::from_mode(0o600)).unwrap();
    symlink(&target, &upload).unwrap();
    assert_eq!(paths.upload().unwrap_err(), Error::Permissions);
    paths.rebuild().unwrap();
    assert_eq!(fs::read(&target).unwrap(), b"private");
    fs::remove_file(&upload).unwrap();
    fs::hard_link(&target, &upload).unwrap();
    assert_eq!(paths.upload().unwrap_err(), Error::Permissions);
    paths.rebuild().unwrap();
    fs::set_permissions(&upload, fs::Permissions::from_mode(0o644)).unwrap();
    assert_eq!(paths.upload().unwrap_err(), Error::Permissions);
    paths.rebuild().unwrap();
    fs::File::create(&upload)
        .unwrap()
        .set_len(8 * 1024 * 1024 + 1)
        .unwrap();
    assert_eq!(paths.upload().unwrap_err(), Error::TooLarge);
}
