use super::addresses;
use std::{
    collections::BTreeMap,
    io,
    net::{IpAddr, Ipv4Addr, UdpSocket},
    time::{Duration, Instant},
};

const INTERVAL: Duration = Duration::from_secs(2);

const PORT: u16 = 9864;
const QUERY: &[u8] = b"muzzy-pairing/1 discover";
const PREFIX: &[u8] = b"muzzy-pairing/1 host ";

pub(crate) struct Advertiser {
    socket: UdpSocket,
    announcement: Vec<u8>,
}

impl Advertiser {
    pub(crate) fn new() -> io::Result<Self> {
        let socket = UdpSocket::bind((Ipv4Addr::UNSPECIFIED, PORT))?;
        socket.set_nonblocking(true)?;
        let name: String = std::env::var("COMPUTERNAME")
            .unwrap_or_else(|_| "Muzzy PC".into())
            .chars()
            .filter(|ch| !ch.is_control())
            .take(48)
            .collect();
        let announcement = [PREFIX, name.as_bytes()].concat();
        Ok(Self {
            socket,
            announcement,
        })
    }

    pub(crate) fn poll(&self, available: bool) {
        let mut packet = [0; 256];
        for _ in 0..16 {
            let Ok((len, from)) = self.socket.recv_from(&mut packet) else {
                break;
            };
            if available && packet[..len] == *QUERY {
                let _ = self.socket.send_to(&self.announcement, from);
            }
        }
    }
}

pub(crate) struct Peer {
    pub(crate) name: String,
    seen: Instant,
}

pub(crate) struct Scanner {
    socket: UdpSocket,
    last_probe: Option<Instant>,
    local_ips: Vec<Ipv4Addr>,
    pub(crate) peers: BTreeMap<Ipv4Addr, Peer>,
}

impl Scanner {
    pub(crate) fn new() -> io::Result<Self> {
        let socket = UdpSocket::bind((Ipv4Addr::UNSPECIFIED, 0))?;
        socket.set_nonblocking(true)?;
        socket.set_broadcast(true)?;
        Ok(Self {
            socket,
            last_probe: None,
            local_ips: Vec::new(),
            peers: BTreeMap::new(),
        })
    }

    pub(crate) fn poll(&mut self) {
        let now = Instant::now();
        if self
            .last_probe
            .is_none_or(|time| now.duration_since(time) >= INTERVAL)
        {
            let addresses = addresses();
            self.local_ips = addresses.iter().map(|address| address.ip).collect();
            let mut targets = addresses
                .iter()
                .filter_map(super::Address::broadcast)
                .collect::<Vec<_>>();
            targets.push(Ipv4Addr::BROADCAST);
            targets.sort_unstable();
            targets.dedup();
            for target in targets {
                let _ = self.socket.send_to(QUERY, (target, PORT));
            }
            self.last_probe = Some(now);
        }
        let mut packet = [0; 256];
        for _ in 0..32 {
            let Ok((len, from)) = self.socket.recv_from(&mut packet) else {
                break;
            };
            let IpAddr::V4(ip) = from.ip() else {
                continue;
            };
            if from.port() == PORT
                && !self.local_ips.contains(&ip)
                && let Some(name) = packet[..len].strip_prefix(PREFIX)
                && let Ok(name) = std::str::from_utf8(name)
                && !name.is_empty()
                && name.chars().count() <= 48
                && !name.chars().any(char::is_control)
            {
                self.peers.insert(
                    ip,
                    Peer {
                        name: name.to_owned(),
                        seen: now,
                    },
                );
            }
        }
        self.peers
            .retain(|_, peer| now.duration_since(peer.seen) < 2 * INTERVAL);
    }
}

#[cfg(test)]
pub(crate) fn probe() -> io::Result<()> {
    let socket = UdpSocket::bind((Ipv4Addr::LOCALHOST, 0))?;
    socket.set_read_timeout(Some(Duration::from_secs(2)))?;
    socket.send_to(QUERY, (Ipv4Addr::LOCALHOST, PORT))?;
    let mut response = [0; 256];
    let (len, from) = socket.recv_from(&mut response)?;
    if from.port() != PORT || !response[..len].starts_with(PREFIX) {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "Wrong discovery service",
        ));
    }
    Ok(())
}
