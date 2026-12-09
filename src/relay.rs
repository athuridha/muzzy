mod protocol;
#[cfg(test)]
mod server;

use crate::{Result, monitor::secure::Secret};
use native_tls::{TlsConnector, TlsStream};
use protocol::*;
use sha2::{Digest, Sha256};
use std::{
    io::{self, Read, Write},
    net::{TcpStream, ToSocketAddrs},
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
        mpsc,
    },
    thread,
    time::Duration,
};

const CONNECT_TIMEOUT: Duration = Duration::from_secs(3);
const SESSION_TIMEOUT: Duration = Duration::from_secs(2);

#[derive(Clone)]
pub(crate) enum Endpoint {
    Tls {
        host: String,
        port: u16,
    },
    #[cfg(test)]
    Local(std::net::SocketAddr),
}

impl Endpoint {
    pub(crate) fn configured() -> Result<Option<Self>> {
        let Ok(setting) = std::env::var("MUZZY_RELAY") else {
            return Ok(None);
        };
        let setting = setting.trim();
        if setting.is_empty() {
            return Ok(None);
        }
        let (host, port) = match setting.rsplit_once(':') {
            Some((host, port)) => (host, port.parse().ok().filter(|port| *port != 0)),
            None => (setting, Some(443)),
        };
        if host.is_empty()
            || !host
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'-'))
            || port.is_none()
        {
            return Err("Set MUZZY_RELAY to a relay hostname and optional port.".into());
        }
        Ok(Some(Self::Tls {
            host: host.into(),
            port: port.unwrap(),
        }))
    }

    fn dial(&self) -> Result<Box<dyn Stream>> {
        match self {
            Self::Tls { host, port } => {
                let mut last_error = None;
                for address in (host.as_str(), *port).to_socket_addrs()?.take(4) {
                    match TcpStream::connect_timeout(&address, CONNECT_TIMEOUT) {
                        Ok(socket) => {
                            configure(&socket)?;
                            let connector = TlsConnector::new()?;
                            let stream = connector.connect(host, socket)?;
                            return Ok(Box::new(stream));
                        }
                        Err(err) => last_error = Some(err),
                    }
                }
                Err(last_error
                    .unwrap_or_else(|| io::Error::other("Relay has no address."))
                    .into())
            }
            #[cfg(test)]
            Self::Local(address) => {
                let stream = TcpStream::connect_timeout(address, CONNECT_TIMEOUT)?;
                configure(&stream)?;
                Ok(Box::new(stream))
            }
        }
    }

    pub(crate) fn join(&self, room: Room) -> Result<Box<dyn Stream>> {
        for retry in 0..4 {
            let mut stream = self
                .dial()
                .map_err(|err| format!("Could not reach the relay. ({err})"))?;
            announce(&mut *stream, JOIN, room)?;
            match response(&mut *stream)? {
                MATCHED => return Ok(stream),
                UNAVAILABLE if retry < 3 => thread::sleep(Duration::from_millis(300)),
                UNAVAILABLE => return Err("The relay is online, but the host is unavailable. Check the invitation or ask the host to allow screen sharing.".into()),
                _ => return Err("The relay returned an unsupported response.".into()),
            }
        }
        unreachable!()
    }
}

pub(crate) trait Stream: Read + Write + Send {
    fn socket(&self) -> &TcpStream;
}

impl Stream for TcpStream {
    fn socket(&self) -> &TcpStream {
        self
    }
}

impl Stream for TlsStream<TcpStream> {
    fn socket(&self) -> &TcpStream {
        self.get_ref()
    }
}

fn configure(stream: &TcpStream) -> io::Result<()> {
    stream.set_nodelay(true)?;
    stream.set_read_timeout(Some(SESSION_TIMEOUT))?;
    stream.set_write_timeout(Some(SESSION_TIMEOUT))
}

fn announce(stream: &mut dyn Stream, role: u8, room: Room) -> io::Result<()> {
    let mut request = [0; 21];
    request[..4].copy_from_slice(&MAGIC);
    request[4] = role;
    request[5..].copy_from_slice(&room);
    stream.write_all(&request)?;
    stream.flush()
}

fn response(stream: &mut dyn Stream) -> io::Result<u8> {
    let mut reply = [0];
    stream.read_exact(&mut reply)?;
    Ok(reply[0])
}

pub(crate) struct Incoming {
    stop: Arc<AtomicBool>,
    waiting: Arc<AtomicBool>,
    receiver: mpsc::Receiver<Box<dyn Stream>>,
}

impl Incoming {
    pub(crate) fn start(endpoint: Endpoint, room: Room) -> Self {
        let stop = Arc::new(AtomicBool::new(false));
        let waiting = Arc::new(AtomicBool::new(false));
        let (sender, receiver) = mpsc::sync_channel(0);
        let worker_stop = stop.clone();
        let worker_waiting = waiting.clone();
        thread::spawn(move || {
            while !worker_stop.load(Ordering::Relaxed) {
                let connection = wait(&endpoint, room, &worker_stop, &worker_waiting);
                worker_waiting.store(false, Ordering::Relaxed);
                match connection {
                    Ok(Some(stream)) if !worker_stop.load(Ordering::Relaxed) => {
                        if sender.send(stream).is_err() {
                            break;
                        }
                    }
                    Ok(_) => {}
                    Err(_) => thread::sleep(Duration::from_millis(850)),
                }
            }
        });
        Self {
            stop,
            waiting,
            receiver,
        }
    }

    pub(crate) fn waiting(&self) -> bool {
        self.waiting.load(Ordering::Relaxed)
    }

    pub(crate) fn accept(&self) -> Option<Box<dyn Stream>> {
        self.receiver.try_recv().ok()
    }
}

impl Drop for Incoming {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
    }
}

fn wait(
    endpoint: &Endpoint,
    room: Room,
    stop: &AtomicBool,
    waiting: &AtomicBool,
) -> Result<Option<Box<dyn Stream>>> {
    let mut stream = endpoint.dial()?;
    announce(&mut *stream, HOST, room)?;
    if response(&mut *stream)? != WAITING {
        return Err("The relay could not register the host.".into());
    }
    waiting.store(true, Ordering::Relaxed);
    stream
        .socket()
        .set_read_timeout(Some(Duration::from_millis(350)))?;
    while !stop.load(Ordering::Relaxed) {
        match response(&mut *stream) {
            Ok(MATCHED) => {
                stream.socket().set_read_timeout(Some(SESSION_TIMEOUT))?;
                return Ok(Some(stream));
            }
            Ok(_) => return Err("The relay returned an unsupported response.".into()),
            Err(err)
                if matches!(
                    err.kind(),
                    io::ErrorKind::WouldBlock | io::ErrorKind::TimedOut
                ) => {}
            Err(err) => return Err(err.into()),
        }
    }
    Ok(None)
}

pub(crate) fn preview_room(key: &Secret) -> Room {
    let mut digest = Sha256::new();
    digest.update(b"Muzzy relay preview room v1");
    digest.update(key);
    digest.finalize()[..16].try_into().unwrap()
}

#[cfg(test)]
pub(crate) struct TestRelay {
    pub(crate) endpoint: Endpoint,
    stop: Arc<AtomicBool>,
    worker: Option<thread::JoinHandle<io::Result<()>>>,
}

#[cfg(test)]
impl TestRelay {
    pub(crate) fn start() -> io::Result<Self> {
        let listener = std::net::TcpListener::bind((std::net::Ipv4Addr::LOCALHOST, 0))?;
        let endpoint = Endpoint::Local(listener.local_addr()?);
        let stop = Arc::new(AtomicBool::new(false));
        let signal = stop.clone();
        let worker =
            thread::spawn(move || server::run(listener, || signal.load(Ordering::Relaxed)));
        Ok(Self {
            endpoint,
            stop,
            worker: Some(worker),
        })
    }
}

#[cfg(test)]
impl Drop for TestRelay {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
        self.worker.take().unwrap().join().unwrap().unwrap();
    }
}
