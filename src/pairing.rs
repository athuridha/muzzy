use crate::{
    Result,
    monitor::secure,
    network::discovery::Advertiser,
    relay::{Endpoint, Incoming, Stream},
};
use std::{
    fmt::Write,
    io,
    net::{Ipv4Addr, SocketAddr, TcpListener, TcpStream},
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, Ordering},
    },
    thread,
    time::{Duration, Instant},
};

const PORT: u16 = 9864;
const PIN_LIFETIME: Duration = Duration::from_secs(120);
const MAX_ATTEMPTS: u8 = 5;

#[derive(Clone)]
pub(crate) struct Peer {
    pub(crate) ip: Option<Ipv4Addr>,
    pub(crate) key: [u8; 32],
    pub(crate) relay: Option<Endpoint>,
    pub(crate) via_relay: bool,
}

impl Peer {
    pub(crate) fn label(&self) -> String {
        match (self.via_relay, self.ip) {
            (true, _) | (_, None) => "host via relay".into(),
            (false, Some(ip)) => ip.to_string(),
        }
    }
}

struct Invite {
    pin: String,
    started: Instant,
    attempts: u8,
    relay: Option<([u8; 16], Incoming)>,
}

impl Invite {
    fn new(endpoint: Option<Endpoint>) -> Result<Self> {
        loop {
            let mut bytes = [0u8; 4];
            getrandom::fill(&mut bytes).map_err(|err| err.to_string())?;
            let value = u32::from_le_bytes(bytes);
            if value < u32::MAX / 1_000_000 * 1_000_000 {
                let relay = if let Some(endpoint) = endpoint {
                    let mut room = [0; 16];
                    getrandom::fill(&mut room).map_err(|err| err.to_string())?;
                    Some((room, Incoming::start(endpoint, room)))
                } else {
                    None
                };
                return Ok(Self {
                    pin: format!("{:06}", value % 1_000_000),
                    started: Instant::now(),
                    attempts: 0,
                    relay,
                });
            }
        }
    }

    fn available(&self) -> bool {
        !self.pin.is_empty()
            && self.started.elapsed() < PIN_LIFETIME
            && self.attempts < MAX_ATTEMPTS
    }
}

pub(crate) struct Host {
    invite: Arc<Mutex<Invite>>,
    endpoint: Option<Endpoint>,
    pub(crate) discovery: bool,
}

impl Host {
    pub(crate) fn start(
        key: [u8; 32],
        stop: Arc<AtomicBool>,
        endpoint: Option<Endpoint>,
    ) -> Result<Self> {
        let listener = TcpListener::bind((Ipv4Addr::UNSPECIFIED, PORT))
            .map_err(|err| format!("Could not start device pairing on TCP {PORT}: {err}"))?;
        Self::start_listener(listener, Advertiser::new().ok(), key, stop, endpoint)
    }

    fn start_listener(
        listener: TcpListener,
        advertiser: Option<Advertiser>,
        key: [u8; 32],
        stop: Arc<AtomicBool>,
        endpoint: Option<Endpoint>,
    ) -> Result<Self> {
        listener.set_nonblocking(true)?;
        let invite = Arc::new(Mutex::new(Invite::new(endpoint.clone())?));
        let pending = invite.clone();
        let discovery = advertiser.is_some();
        thread::spawn(move || {
            serve(listener, advertiser.as_ref(), &pending, &key, &stop);
        });
        Ok(Self {
            invite,
            endpoint,
            discovery,
        })
    }

    pub(crate) fn new_pin(&self) -> Result<()> {
        *self.invite.lock().unwrap() = Invite::new(self.endpoint.clone())?;
        Ok(())
    }

    pub(crate) fn pin(&self) -> Option<(String, u64)> {
        let invite = self.invite.lock().unwrap();
        invite.available().then(|| {
            (
                invite.pin.clone(),
                PIN_LIFETIME
                    .saturating_sub(invite.started.elapsed())
                    .as_secs(),
            )
        })
    }

    pub(crate) fn relay_invite(&self, ip: Option<Ipv4Addr>) -> Option<(String, bool)> {
        let invite = self.invite.lock().unwrap();
        let (room, incoming) = invite.relay.as_ref()?;
        if !invite.available() {
            return None;
        }
        let address = ip.map_or_else(|| "-".into(), |ip| ip.to_string());
        let mut code = format!("muzzy/{address}/");
        for byte in room {
            write!(code, "{byte:02x}").unwrap();
        }
        write!(code, "/{}", invite.pin).unwrap();
        Some((code, incoming.waiting()))
    }
}

fn serve(
    listener: TcpListener,
    advertiser: Option<&Advertiser>,
    invite: &Mutex<Invite>,
    key: &[u8; 32],
    stop: &AtomicBool,
) {
    while !stop.load(Ordering::Relaxed) {
        let relayed = {
            let mut invite = invite.lock().unwrap();
            if !invite.available() {
                invite.relay = None;
            }
            invite
                .relay
                .as_ref()
                .and_then(|(_, incoming)| incoming.accept().map(|stream| (stream, invite.started)))
        };
        if let Some(advertiser) = advertiser {
            advertiser.poll(invite.lock().unwrap().available());
        }
        if let Some((mut stream, started)) = relayed {
            accept_pair(&mut stream, Some(started), invite, key, stop);
        }
        match listener.accept() {
            Ok((mut stream, _)) => {
                if configure(&stream).is_ok() {
                    accept_pair(&mut stream, None, invite, key, stop);
                }
            }
            Err(err) if err.kind() == io::ErrorKind::WouldBlock => {
                thread::sleep(Duration::from_millis(30))
            }
            Err(_) => break,
        }
    }
    invite.lock().unwrap().relay = None;
}

fn accept_pair(
    stream: &mut (impl io::Read + io::Write),
    relay_invite: Option<Instant>,
    invite: &Mutex<Invite>,
    key: &[u8; 32],
    stop: &AtomicBool,
) {
    if !matches!(secure::request(stream), Ok(secure::Request::Pair)) {
        return;
    }
    let (pin, started) = {
        let mut invite = invite.lock().unwrap();
        if !invite.available() || relay_invite.is_some_and(|started| started != invite.started) {
            return;
        }
        invite.attempts += 1;
        (invite.pin.clone(), invite.started)
    };
    let Ok((mut channel, _)) = secure::pair(stream, &pin, true) else {
        return;
    };
    let mut invite = invite.lock().unwrap();
    if !stop.load(Ordering::Relaxed)
        && invite.started == started
        && invite.started.elapsed() < PIN_LIFETIME
    {
        invite.pin.clear();
        invite.relay = None;
        drop(invite);
        let mut ticket = *key;
        let _ = channel.send(stream, &mut ticket);
    }
}

struct JoinCode<'a> {
    ip: Option<Ipv4Addr>,
    room: Option<[u8; 16]>,
    pin: &'a str,
}

fn parse_code(code: &str) -> Result<JoinCode<'_>> {
    let code = code.trim();
    let mut join = JoinCode {
        ip: None,
        room: None,
        pin: code,
    };
    if let Some(rest) = code.strip_prefix("muzzy/") {
        let invalid = "Paste the complete invitation copied from the host.";
        let (address, rest) = rest.split_once('/').ok_or(invalid)?;
        let (room, pin) = rest.split_once('/').ok_or(invalid)?;
        if address != "-" {
            let ip: Ipv4Addr = address.parse().map_err(|_| invalid)?;
            if ip.is_unspecified() || ip.is_broadcast() || ip.is_multicast() {
                return Err(invalid.into());
            }
            join.ip = Some(ip);
        }
        if room.len() != 32 || !room.bytes().all(|b| b.is_ascii_hexdigit()) {
            return Err(invalid.into());
        }
        let mut token = [0; 16];
        for (i, byte) in token.iter_mut().enumerate() {
            *byte = u8::from_str_radix(&room[i * 2..][..2], 16).map_err(|_| invalid)?;
        }
        join.room = Some(token);
        join.pin = pin;
    }
    if join.pin.len() != 6 || !join.pin.bytes().all(|byte| byte.is_ascii_digit()) {
        return Err("Enter the host's six-digit PIN or paste its invitation.".into());
    }
    Ok(join)
}

pub(crate) fn connect(ip: Option<Ipv4Addr>, code: &str, relay: Option<Endpoint>) -> Result<Peer> {
    let code = parse_code(code)?;
    let ip = if code.room.is_some() { code.ip } else { ip };
    connect_at(ip.map(|ip| SocketAddr::from((ip, PORT))), code, relay)
}

fn connect_at(
    target: Option<SocketAddr>,
    code: JoinCode<'_>,
    relay: Option<Endpoint>,
) -> Result<Peer> {
    let has_fallback = code.room.is_some() && relay.is_some();
    let ip = target.and_then(|address| match address.ip() {
        std::net::IpAddr::V4(ip) => Some(ip),
        _ => None,
    });
    let mut direct_error = None;
    let mut direct: Option<Box<dyn Stream>> = None;
    if let Some(target) = target {
        let timeout = Duration::from_secs(if has_fallback { 2 } else { 5 });
        match TcpStream::connect_timeout(&target, timeout) {
            Ok(stream) => {
                configure(&stream)?;
                direct = Some(Box::new(stream));
            }
            Err(err) => {
                direct_error = Some(format!(
                    "Could not reach {target}. Check that pairing is active and both PCs can reach each other. ({err})"
                ))
            }
        }
    }
    let (mut stream, via_relay) = match (direct, code.room, &relay) {
        (Some(stream), _, _) => (stream, false),
        (None, Some(room), Some(endpoint)) => (endpoint.join(room)?, true),
        (None, Some(_), None) => {
            return Err(
                "The LAN connection is unavailable. Set MUZZY_RELAY to the relay used by the host."
                    .into(),
            );
        }
        _ => {
            return Err(direct_error
                .unwrap_or_else(|| "Select a host or enter its IPv4 address.".into())
                .into());
        }
    };
    secure::begin(&mut stream, secure::Request::Pair)?;
    let key = (|| -> Result<[u8; 32]> {
        let (mut channel, _) = secure::pair(&mut stream, code.pin, false)?;
        Ok(channel
            .read(&mut stream)?
            .try_into()
            .map_err(|_| "Invalid session key")?)
    })()
    .map_err(|_| "Pairing failed. Check the current PIN and whether the host is ready.")?;
    Ok(Peer {
        ip,
        key,
        relay,
        via_relay,
    })
}

fn configure(stream: &TcpStream) -> io::Result<()> {
    stream.set_nonblocking(false)?;
    stream.set_nodelay(true)?;
    stream.set_read_timeout(Some(Duration::from_secs(2)))?;
    stream.set_write_timeout(Some(Duration::from_secs(2)))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::relay::{TestRelay, preview_room};

    #[test]
    fn tries_lan_then_pairs_through_relay_when_lan_is_blocked() -> Result<()> {
        let relay = TestRelay::start()?;
        let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0))?;
        let target = listener.local_addr()?;
        let blocked = SocketAddr::from((Ipv4Addr::LOCALHOST, 0));
        let stop = Arc::new(AtomicBool::new(false));
        let key = [51; 32];
        let endpoint = Some(relay.endpoint.clone());
        let host = Host::start_listener(listener, None, key, stop.clone(), endpoint.clone())?;
        let result = (|| -> Result<()> {
            let invite = wait_for_invite(&host)?;
            let lan = connect_at(Some(target), parse_code(&invite)?, endpoint.clone())?;
            assert!(!lan.via_relay);
            assert_eq!(lan.key, key);
            assert!(host.pin().is_none());

            host.new_pin()?;
            let invite = wait_for_invite(&host)?;
            let mut wrong = parse_code(&invite)?;
            wrong.pin = if wrong.pin == "111111" {
                "222222"
            } else {
                "111111"
            };
            let result = connect_at(Some(blocked), wrong, endpoint.clone());
            assert!(matches!(result, Err(err) if err.to_string().contains("Pairing failed")));

            let peer = connect_at(Some(blocked), parse_code(&invite)?, endpoint.clone())?;
            assert!(peer.via_relay);
            assert_eq!(peer.key, key);
            assert!(host.pin().is_none());
            assert!(connect_at(Some(blocked), parse_code(&invite)?, endpoint).is_err());
            assert!(relay.endpoint.join(preview_room(&key)).is_err());
            Ok(())
        })();
        stop.store(true, Ordering::Relaxed);
        result
    }

    fn wait_for_invite(host: &Host) -> Result<String> {
        let start = Instant::now();
        while start.elapsed() < Duration::from_secs(3) {
            if let Some((code, true)) = host.relay_invite(Some(Ipv4Addr::LOCALHOST)) {
                return Ok(code);
            }
            thread::sleep(Duration::from_millis(20));
        }
        Err("Relay invitation did not become available.".into())
    }
}
