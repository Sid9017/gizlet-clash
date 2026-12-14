//! Shared types for the service and its controller. No raw config is sent over IPC.
use serde::{Deserialize, Serialize};

pub mod client;
pub mod config;
pub mod core;
pub mod ipc;
pub mod storage;
pub mod tun;
pub const ID: &str = "io.github.sid9017.gizlet-clash";

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize)]
pub enum Error {
    Missing,
    Permissions,
    Changed,
    TooLarge,
    Invalid,
    Unsafe,
    MissingResource,
    Download,
    Timeout,
    Conflict,
    Storage,
    Core,
    Stopped,
    Busy,
    Unavailable,
    Network,
}
pub type Result<T> = std::result::Result<T, Error>;
impl From<std::io::Error> for Error {
    fn from(_: std::io::Error) -> Self {
        Self::Storage
    }
}

#[derive(Clone, Copy, Default, Eq, PartialEq, Debug, Serialize, Deserialize)]
pub enum Protocol {
    #[default]
    Socks5,
    Http,
    Shadowsocks,
    Vless,
}

// Deliberately no Debug for structures carrying credentials.
#[derive(Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Manual {
    pub protocol: Protocol,
    pub name: String,
    pub server: String,
    pub port: u16,
    pub username: String,
    pub password: String,
    pub cipher: String,
    pub uuid: String,
    pub servername: String,
    pub fingerprint: String,
    pub public_key: String,
    pub short_id: String,
    pub mlkem: bool,
    pub udp: bool,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq)]
pub struct Group {
    pub name: String,
    pub selected: String,
    pub choices: Vec<String>,
    pub selectable: bool,
}
#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq)]
pub struct State {
    pub running: bool,
    pub saved: bool,
    pub manual: bool,
    pub previous: bool,
    pub port: u16,
    pub mode: String,
    pub groups: Vec<Group>,
    pub tun: bool,
    pub tun_available: bool,
    pub digest: String,
    pub fault: Option<Error>,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Preview {
    pub digest: String,
    pub domains: Vec<String>,
    pub adjustments: Vec<String>,
    pub port: u16,
    pub validated: bool,
}

/// Commands from the settings UI. The client executes these off the rendering thread.
#[derive(Clone)]
pub enum Action {
    Status,
    Read,
    Rebuild,
    ValidateManual(Manual),
    ConfirmDependencies,
    Port(u16),
    Apply,
    Start,
    Stop,
    Restore,
    Clear,
    Mode(String),
    Select { group: String, node: String },
    Tun(bool),
    Discard,
}

pub struct Reply {
    pub state: State,
    pub preview: Option<Preview>,
    pub manual: Option<Manual>,
    pub error: Option<Error>,
}
