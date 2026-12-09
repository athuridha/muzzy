use crate::{Result, monitor::secure, network::discovery::Advertiser};
use std::{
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

#[derive(Clone, Copy)]
pub(crate) struct Peer {
    pub(crate) ip: Ipv4Addr,
    pub(crate) key: [u8; 32],
}

struct Invite {
    pin: String,
    started: Instant,
    attempts: u8,
}

impl Invite {
    fn new() -> Result<Self> {
        loop {
            let mut bytes = [0u8; 4];
            getrandom::fill(&mut bytes).map_err(|err| err.to_string())?;
            let value = u32::from_le_bytes(bytes);
            if value < u32::MAX / 1_000_000 * 1_000_000 {
                return Ok(Self {
                    pin: format!("{:06}", value % 1_000_000),
                    started: Instant::now(),
                    attempts: 0,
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
    pub(crate) discovery: bool,
}

impl Host {
    pub(crate) fn start(key: [u8; 32], stop: Arc<AtomicBool>) -> Result<Self> {
        let listener = TcpListener::bind((Ipv4Addr::UNSPECIFIED, PORT))
            .map_err(|err| format!("Could not start device pairing on TCP {PORT}: {err}"))?;
        listener.set_nonblocking(true)?;
        let invite = Arc::new(Mutex::new(Invite::new()?));
        let pending = invite.clone();
        let advertiser = Advertiser::new().ok();
        let discovery = advertiser.is_some();
        thread::spawn(move || {
            serve(listener, advertiser.as_ref(), &pending, &key, &stop);
        });
        Ok(Self { invite, discovery })
    }

    pub(crate) fn new_pin(&self) -> Result<()> {
        *self.invite.lock().unwrap() = Invite::new()?;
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
}

fn serve(
    listener: TcpListener,
    advertiser: Option<&Advertiser>,
    invite: &Mutex<Invite>,
    key: &[u8; 32],
    stop: &AtomicBool,
) {
    while !stop.load(Ordering::Relaxed) {
        if let Some(advertiser) = advertiser {
            advertiser.poll(invite.lock().unwrap().available());
        }
        match listener.accept() {
            Ok((mut stream, _)) => {
                if configure(&stream).is_err()
                    || !matches!(secure::request(&mut stream), Ok(secure::Request::Pair))
                {
                    continue;
                }
                let (pin, started) = {
                    let mut invite = invite.lock().unwrap();
                    if !invite.available() {
                        continue;
                    }
                    invite.attempts += 1;
                    (invite.pin.clone(), invite.started)
                };
                let Ok((mut channel, _)) = secure::pair(&mut stream, &pin, true) else {
                    continue;
                };
                let mut invite = invite.lock().unwrap();
                if !stop.load(Ordering::Relaxed)
                    && invite.started == started
                    && invite.started.elapsed() < PIN_LIFETIME
                {
                    invite.pin.clear();
                    drop(invite);
                    let mut ticket = *key;
                    let _ = channel.send(&mut stream, &mut ticket);
                }
            }
            Err(err) if err.kind() == io::ErrorKind::WouldBlock => {
                thread::sleep(Duration::from_millis(30))
            }
            Err(_) => break,
        }
    }
}

pub(crate) fn connect(ip: Ipv4Addr, pin: &str) -> Result<Peer> {
    let target = SocketAddr::from((ip, PORT));
    let mut stream = TcpStream::connect_timeout(&target, Duration::from_secs(5))
        .map_err(|err| format!("Could not reach {target}. Check the host IP, Start pairing and the local network. ({err})"))?;
    configure(&stream)?;
    secure::begin(&mut stream, secure::Request::Pair)?;
    let key = (|| -> Result<[u8; 32]> {
        let (mut channel, _) = secure::pair(&mut stream, pin, false)?;
        Ok(channel
            .read(&mut stream)?
            .try_into()
            .map_err(|_| "Invalid session key")?)
    })()
    .map_err(|_| "Pairing failed. Check the current PIN and whether the host is ready.")?;
    Ok(Peer { ip, key })
}

fn configure(stream: &TcpStream) -> io::Result<()> {
    stream.set_nonblocking(false)?;
    stream.set_nodelay(true)?;
    stream.set_read_timeout(Some(Duration::from_secs(2)))?;
    stream.set_write_timeout(Some(Duration::from_secs(2)))
}
