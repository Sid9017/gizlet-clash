//! One bounded JSON message per local connection, with no secrets in replies.
use crate::{Error, Result, State};
use serde::{de::DeserializeOwned, Deserialize, Serialize};
use std::{
    io::{Read, Write},
    os::unix::net::UnixStream,
    time::Duration,
};

#[derive(Serialize, Deserialize)]
pub enum Request {
    Status,
    Apply(String),
    Restore,
    Clear,
    Start,
    Stop,
    Tun(bool),
    Mode(String),
    Select { group: String, node: String },
}

pub type Response = Result<State>;

pub fn send<T: Serialize>(s: &mut UnixStream, data: &T) -> Result<()> {
    s.set_write_timeout(Some(Duration::from_secs(3)))?;
    let buf = serde_json::to_vec(data).map_err(|_| Error::Invalid)?;
    s.write_all(&(buf.len() as u32).to_be_bytes())?;
    s.write_all(&buf)?;
    Ok(())
}

pub fn receive<T: DeserializeOwned>(s: &mut UnixStream, limit: usize, seconds: u64) -> Result<T> {
    s.set_read_timeout(Some(Duration::from_secs(seconds)))?;
    let mut header = [0; 4];
    s.read_exact(&mut header).map_err(|_| Error::Timeout)?;
    let len = u32::from_be_bytes(header) as usize;
    if len > limit {
        return Err(Error::TooLarge);
    }
    let mut buf = vec![0; len];
    s.read_exact(&mut buf).map_err(|_| Error::Timeout)?;
    serde_json::from_slice(&buf).map_err(|_| Error::Invalid)
}
