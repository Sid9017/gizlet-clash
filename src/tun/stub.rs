//! Gizlet uses nss-dns and 127.0.0.53. resolved binds outbound sockets to
//! Wi-Fi, so intercepting gateway-bound traffic alone misses those queries.
//! A private nonpersistent TUN owns just the stub's /32. Its peer is the
//! local kernel, which handles TCP and UDP for both clients and Mihomo.
use super::linux::{ip, open_tun, rows, PROTO};
use crate::{Error, Result};
use std::{
    fs::{self, File},
    io::{self, Read, Write},
    net::{Ipv4Addr, SocketAddrV4, TcpStream, UdpSocket},
    os::unix::{io::AsRawFd, net::UnixStream},
    thread::{self, JoinHandle},
    time::{Duration, Instant},
};

const DEVICE: &str = "gzldns0";
const STUB: Ipv4Addr = Ipv4Addr::new(127, 0, 0, 53);
const LOCALNET: &str = "/proc/sys/net/ipv4/conf/gzldns0/route_localnet";

pub(super) struct Stub {
    stop: UnixStream,
    worker: Option<JoinHandle<()>>,
}

impl Stub {
    pub(super) fn install(port: u16) -> Result<Self> {
        // Never replace another host route or take over a non-local resolver.
        if !routes_to("lo") {
            return Err(Error::Network);
        }
        let addr = SocketAddrV4::new(Ipv4Addr::LOCALHOST, port);
        let until = Instant::now() + Duration::from_secs(2);
        while !listening(port) || probe(addr).is_err() {
            if Instant::now() >= until {
                return Err(Error::Network);
            }
            thread::sleep(Duration::from_millis(30));
        }
        let tun = open_tun(DEVICE)?;
        // Only the new, process-owned link may carry the loopback pair. Never
        // enable route_localnet on a physical interface or for all interfaces.
        if fs::read_to_string(LOCALNET)?.trim() != "1" {
            fs::write(LOCALNET, "1\n").map_err(|_| Error::Network)?;
        }
        ip(&["link", "set", "dev", DEVICE, "mtu", "65535", "up"])?;
        let (stop, cancel) = UnixStream::pair()?;
        let worker = thread::Builder::new()
            .name("clash-dns".into())
            .spawn(move || {
                relay(tun, cancel, port);
            })?;
        let bridge = Self {
            stop,
            worker: Some(worker),
        };
        // Last step: the kernel removes this route when the last fd closes,
        // even on SIGKILL. Do not edit the existing local 127/8 route.
        ip(&[
            "-4",
            "route",
            "add",
            "table",
            "local",
            "127.0.0.53/32",
            "dev",
            DEVICE,
            "src",
            "127.0.0.1",
            "proto",
            PROTO,
        ])?;
        if !bridge.healthy() {
            return Err(Error::Network);
        }
        Ok(bridge)
    }

    pub(super) fn healthy(&self) -> bool {
        self.worker.as_ref().is_some_and(|w| !w.is_finished())
            && routes_to(DEVICE)
            && probe(SocketAddrV4::new(STUB, 53)).is_ok()
    }
}

impl Drop for Stub {
    fn drop(&mut self) {
        let _ = self.stop.shutdown(std::net::Shutdown::Both);
        if let Some(worker) = self.worker.take() {
            let _ = worker.join();
        }
    }
}

fn routes_to(device: &str) -> bool {
    rows(&["-4", "-j", "route", "get", "127.0.0.53"])
        .is_ok_and(|rs| rs.first().is_some_and(|r| r["dev"] == device))
}

// Both sockets must belong to the service UID. Mihomo starts them
// asynchronously and can otherwise report ready even after a bind error.
fn listening(port: u16) -> bool {
    let addr = format!("0100007F:{port:04X}");
    let uid = unsafe { libc::geteuid() }.to_string();
    [("/proc/net/udp", "07"), ("/proc/net/tcp", "0A")]
        .iter()
        .all(|(path, state)| {
            fs::read_to_string(path).is_ok_and(|data| {
                data.lines().any(|line| {
                    let mut fields = line.split_whitespace();
                    fields.nth(1) == Some(addr.as_str())
                        && fields.nth(1) == Some(*state)
                        && fields.nth(3) == Some(uid.as_str())
                })
            })
        })
}

// A DNS message with zero questions is rejected locally (FORMERR or SERVFAIL).
// It exercises each transport without contacting or logging any upstream.
fn probe(addr: SocketAddrV4) -> io::Result<()> {
    const QUERY: [u8; 12] = [0x43, 0x4c, 1, 0, 0, 0, 0, 0, 0, 0, 0, 0];
    const WAIT: Duration = Duration::from_millis(350);
    let check = |data: &[u8]| {
        if data.len() >= 12 && data[..2] == QUERY[..2] && data[2] & 128 != 0 {
            Ok(())
        } else {
            Err(io::ErrorKind::InvalidData.into())
        }
    };
    let udp = UdpSocket::bind((Ipv4Addr::UNSPECIFIED, 0))?;
    udp.set_read_timeout(Some(WAIT))?;
    udp.connect(addr)?;
    udp.send(&QUERY)?;
    let mut buf = [0; 64];
    let len = udp.recv(&mut buf)?;
    check(&buf[..len])?;
    let mut tcp = TcpStream::connect_timeout(&addr.into(), WAIT)?;
    tcp.set_read_timeout(Some(WAIT))?;
    tcp.set_write_timeout(Some(WAIT))?;
    tcp.write_all(&[0, QUERY.len() as u8])?;
    tcp.write_all(&QUERY)?;
    tcp.read_exact(&mut buf[..14])?;
    check(&buf[2..14])
}

fn relay(mut tun: File, cancel: UnixStream, port: u16) {
    let mut fds = [tun.as_raw_fd(), cancel.as_raw_fd()].map(|fd| libc::pollfd {
        fd,
        events: libc::POLLIN,
        revents: 0,
    });
    let mut packet = vec![0; 65535];
    loop {
        // Both fds outlive poll. A wakeup on cancel always wins over traffic.
        if unsafe { libc::poll(fds.as_mut_ptr(), 2, -1) } < 0 {
            if io::Error::last_os_error().kind() == io::ErrorKind::Interrupted {
                continue;
            }
            return;
        }
        if fds[1].revents != 0 || fds[0].revents != libc::POLLIN {
            return;
        }
        let n = match tun.read(&mut packet) {
            Ok(0) => return,
            Ok(n) => n,
            Err(e)
                if matches!(
                    e.kind(),
                    io::ErrorKind::WouldBlock | io::ErrorKind::Interrupted
                ) =>
            {
                continue
            }
            Err(_) => return,
        };
        if translate(&mut packet[..n], port) && tun.write(&packet[..n]).is_err() {
            return;
        }
    }
}

// Swap only the two fixed loopback addresses. The IP checksum is unchanged.
// The kernel emits complete, unfragmented datagrams on this 65535-MTU link.
// TCP sequence numbers, DNS payloads and client ports stay unchanged.
fn translate(ip: &mut [u8], port: u16) -> bool {
    if ip.len() < 28
        || ip[0] != 0x45
        || ip[6] & 0x3f != 0
        || ip[7] != 0
        || usize::from(u16::from_be_bytes([ip[2], ip[3]])) != ip.len()
        || ip[12..16] != Ipv4Addr::LOCALHOST.octets()
        || ip[16..20] != STUB.octets()
    {
        return false;
    }
    let checksum = match ip[9] {
        6 if ip.len() >= 40 && ip[32] >> 4 >= 5 && (ip[32] >> 4) as usize * 4 + 20 <= ip.len() => {
            36
        }
        17 if usize::from(u16::from_be_bytes([ip[24], ip[25]])) == ip.len() - 20 => 26,
        _ => return false,
    };
    let src = u16::from_be_bytes([ip[20], ip[21]]);
    let dst = u16::from_be_bytes([ip[22], ip[23]]);
    if dst == 53 && src != port {
        ip[22..24].copy_from_slice(&port.to_be_bytes());
    } else if src == port && dst != 53 {
        ip[20..22].copy_from_slice(&53u16.to_be_bytes());
    } else {
        return false;
    }
    ip.swap(15, 19);
    ip[checksum..checksum + 2].fill(0);
    let mut sum = u32::from(ip[9]) + (ip.len() - 20) as u32;
    for bytes in ip[12..].chunks(2) {
        sum += u32::from(bytes[0]) * 256 + u32::from(*bytes.get(1).unwrap_or(&0));
    }
    while sum > 65535 {
        sum = (sum >> 16) + (sum & 65535);
    }
    let result = !(sum as u16);
    let result = if result == 0 && ip[9] == 17 {
        65535
    } else {
        result
    };
    ip[checksum..checksum + 2].copy_from_slice(&result.to_be_bytes());
    true
}
