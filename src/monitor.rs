mod capture;
pub(crate) mod secure;

use crate::{
    Result,
    pairing::Peer,
    relay::{self, Endpoint, Incoming, Stream},
};
use capture::Capture;
use secure::{Channel, Secret};
use std::{
    io::{self, Cursor},
    net::{IpAddr, Ipv4Addr, SocketAddr, TcpListener, TcpStream},
    sync::{
        Mutex,
        atomic::{AtomicBool, Ordering},
        mpsc::Sender,
    },
    thread,
    time::{Duration, Instant},
};

pub(crate) const PORT: u16 = 9863;
const IO_TIMEOUT: Duration = Duration::from_secs(2);
const FRAME_INTERVAL: Duration = Duration::from_micros(33_333);
const END_PREVIEW: [u8; 4] = *b"stop";

pub(crate) enum Status {
    Ready,
    Watching(Option<IpAddr>),
    WaitingForViewer,
    Connected { relayed: bool },
    Reconnecting,
    Finished(Option<String>),
}

pub(crate) struct Frame {
    pub(crate) size: [usize; 2],
    pub(crate) rgba: Vec<u8>,
}

pub(crate) fn share(
    key: &Secret,
    endpoint: Option<Endpoint>,
    stop: &AtomicBool,
    status: &Sender<Status>,
) -> Result<()> {
    let listener = TcpListener::bind((Ipv4Addr::UNSPECIFIED, PORT))
        .map_err(|err| format!("Could not share the screen on TCP {PORT}: {err}"))?;
    listener.set_nonblocking(true)?;
    let incoming = endpoint.map(|endpoint| Incoming::start(endpoint, relay::preview_room(key)));
    let _ = status.send(Status::Ready);
    while !stop.load(Ordering::Relaxed) {
        match listener.accept() {
            Ok((mut stream, from)) => {
                if configure(&stream).is_ok() {
                    serve_preview(&mut stream, Some(from.ip()), key, stop, status)?;
                }
            }
            Err(err) if err.kind() == io::ErrorKind::WouldBlock => {
                if let Some(mut stream) = incoming.as_ref().and_then(Incoming::accept) {
                    serve_preview(&mut stream, None, key, stop, status)?;
                } else {
                    thread::sleep(Duration::from_millis(35));
                }
            }
            Err(err) => return Err(err.into()),
        }
    }
    Ok(())
}

fn serve_preview(
    stream: &mut (impl io::Read + io::Write),
    from: Option<IpAddr>,
    key: &Secret,
    stop: &AtomicBool,
    status: &Sender<Status>,
) -> Result<()> {
    if stop.load(Ordering::Relaxed)
        || !matches!(secure::request(stream), Ok(secure::Request::Resume))
    {
        return Ok(());
    }
    let Ok(mut channel) = secure::resume(stream, key, true) else {
        return Ok(());
    };
    if stop.load(Ordering::Relaxed) {
        return Ok(());
    }
    let mut capture = Capture::new()?;
    let mut encoded = Vec::new();
    let _ = status.send(Status::Watching(from));
    while !stop.load(Ordering::Relaxed) {
        let frame_start = Instant::now();
        capture.frame(&mut encoded)?;
        if stop.load(Ordering::Relaxed) || channel.send(stream, &mut encoded).is_err() {
            break;
        }
        thread::sleep(FRAME_INTERVAL.saturating_sub(frame_start.elapsed()));
    }
    if !stop.load(Ordering::Relaxed) {
        let _ = status.send(Status::WaitingForViewer);
    } else {
        let mut end = END_PREVIEW;
        let _ = channel.send(stream, &mut end);
    }
    Ok(())
}

pub(crate) fn watch(
    peer: Peer,
    stop: &AtomicBool,
    status: &Sender<Status>,
    frame: &Mutex<Option<Frame>>,
) -> Result<()> {
    let (mut stream, mut channel, mut relayed) =
        open_preview(&peer, peer.via_relay).map_err(|err| {
            format!("Could not open a preview. Ask the host to allow screen sharing. ({err})")
        })?;
    let _ = status.send(Status::Connected { relayed });
    while !stop.load(Ordering::Relaxed) {
        match channel.read(&mut stream) {
            Ok(data) if data.as_slice() == END_PREVIEW.as_slice() => break,
            Ok(data) => {
                let mut reader =
                    image::ImageReader::with_format(Cursor::new(data), image::ImageFormat::Jpeg);
                let mut limits = image::Limits::default();
                limits.max_image_width = Some(1280);
                limits.max_image_height = Some(720);
                limits.max_alloc = Some(16 * 1024 * 1024);
                reader.limits(limits);
                let image = reader.decode()?.into_rgba8();
                let size = [image.width() as usize, image.height() as usize];
                *frame.lock().unwrap() = Some(Frame {
                    size,
                    rgba: image.into_raw(),
                });
            }
            Err(_) if stop.load(Ordering::Relaxed) => break,
            Err(_) => {
                *frame.lock().unwrap() = None;
                let _ = status.send(Status::Reconnecting);
                let connection = reconnect(&peer, relayed, stop);
                if stop.load(Ordering::Relaxed) {
                    break;
                }
                (stream, channel, relayed) = connection?;
                let _ = status.send(Status::Connected { relayed });
            }
        }
    }
    Ok(())
}

type Preview = (Box<dyn Stream>, Channel, bool);

fn reconnect(peer: &Peer, prefer_relay: bool, stop: &AtomicBool) -> Result<Preview> {
    let start = Instant::now();
    while start.elapsed() < Duration::from_secs(10) && !stop.load(Ordering::Relaxed) {
        if let Ok(connection) = open_preview(peer, prefer_relay) {
            return Ok(connection);
        }
        thread::sleep(Duration::from_millis(350));
    }
    Err("The preview ended. Check that the host is still sharing its screen.".into())
}

fn open_preview(peer: &Peer, prefer_relay: bool) -> Result<Preview> {
    let (mut stream, relayed): (Box<dyn Stream>, bool) = match (peer.ip, peer.relay.as_ref()) {
        (Some(ip), Some(endpoint)) if prefer_relay => {
            match endpoint.join(relay::preview_room(&peer.key)) {
                Ok(stream) => (stream, true),
                Err(relay_error) => (Box::new(connect(ip).map_err(|_| relay_error)?), false),
            }
        }
        (Some(ip), Some(endpoint)) => match connect(ip) {
            Ok(stream) => (Box::new(stream), false),
            Err(_) => (endpoint.join(relay::preview_room(&peer.key))?, true),
        },
        (Some(ip), None) => (Box::new(connect(ip)?), false),
        (None, Some(endpoint)) => (endpoint.join(relay::preview_room(&peer.key))?, true),
        (None, None) => return Err("No route to the paired host.".into()),
    };
    secure::begin(&mut stream, secure::Request::Resume)?;
    let channel = secure::resume(&mut stream, &peer.key, false)?;
    Ok((stream, channel, relayed))
}

fn connect(ip: Ipv4Addr) -> Result<TcpStream> {
    let target = SocketAddr::from((ip, PORT));
    let stream = TcpStream::connect_timeout(&target, IO_TIMEOUT)
        .map_err(|err| format!("Could not reach {target}. Check the host IP, Share Screen and the local network. ({err})"))?;
    configure(&stream)?;
    Ok(stream)
}

fn configure(stream: &TcpStream) -> io::Result<()> {
    stream.set_nonblocking(false)?;
    stream.set_nodelay(true)?;
    stream.set_read_timeout(Some(IO_TIMEOUT))?;
    stream.set_write_timeout(Some(IO_TIMEOUT))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    #[ignore = "requires an unlocked Windows desktop"]
    fn discovers_pairs_and_streams_the_primary_display() -> Result<()> {
        exercise_primary_display(None)
    }

    #[test]
    #[ignore = "requires an unlocked Windows desktop"]
    fn pairs_and_streams_the_primary_display_through_relay() -> Result<()> {
        let relay = crate::relay::TestRelay::start()?;
        exercise_primary_display(Some(relay.endpoint.clone()))
    }

    fn exercise_primary_display(endpoint: Option<Endpoint>) -> Result<()> {
        let stop = std::sync::Arc::new(AtomicBool::new(false));
        let key = [33; 32];
        let host = crate::pairing::Host::start(key, stop.clone(), endpoint.clone())?;
        let (events, status) = std::sync::mpsc::channel();
        thread::scope(|scope| {
            let server = scope.spawn(|| {
                share(&key, endpoint.clone(), &stop, &events).map_err(|err| err.to_string())
            });
            let result = (|| -> Result<()> {
                if !matches!(status.recv_timeout(IO_TIMEOUT)?, Status::Ready) {
                    return Err("The host did not start sharing.".into());
                }
                let relayed = endpoint.is_some();
                let peer = if relayed {
                    let (invitation, _) = host.relay_invite(None).ok_or("No relay invitation")?;
                    crate::pairing::connect(None, &invitation, endpoint.clone())?
                } else {
                    crate::network::discovery::probe()?;
                    let (pin, _) = host.pin().ok_or("No pairing PIN")?;
                    let wrong_pin = if pin == "111111" { "222222" } else { "111111" };
                    if crate::pairing::connect(Some(Ipv4Addr::LOCALHOST), wrong_pin, None).is_ok() {
                        return Err("A viewer with the wrong PIN paired.".into());
                    }
                    crate::pairing::connect(Some(Ipv4Addr::LOCALHOST), &pin, None)?
                };
                if peer.key != key || host.pin().is_some() {
                    return Err(
                        "Device pairing did not exchange the key and consume the PIN.".into(),
                    );
                }
                let mut unpaired = peer.clone();
                unpaired.key = [45; 32];
                if open_preview(&unpaired, false).is_ok() {
                    return Err("An unpaired viewer entered the preview.".into());
                }
                let (mut viewer, mut channel, actual_relay) = open_preview(&peer, relayed)?;
                assert_eq!(actual_relay, relayed);
                let data = channel.read(&mut viewer)?;
                let frame = image::load_from_memory_with_format(&data, image::ImageFormat::Jpeg)?;
                if !(1..=1280).contains(&frame.width()) || !(1..=720).contains(&frame.height()) {
                    return Err("The captured frame is outside preview limits.".into());
                }
                drop(viewer);
                let (mut resumed, mut channel, actual_relay) = reconnect(&peer, relayed, &stop)?;
                assert_eq!(actual_relay, relayed);
                channel.read(&mut resumed)?;
                stop.store(true, Ordering::Relaxed);
                while channel.read(&mut resumed)? != END_PREVIEW {}
                Ok(())
            })();
            stop.store(true, Ordering::Relaxed);
            let host_result = server.join().expect("Live Monitor host panicked");
            match (result, host_result) {
                (Err(viewer), Err(host)) => Err(format!("{viewer}. Host reported: {host}").into()),
                (result, host) => result.and(host.map_err(Into::into)),
            }
        })
    }
}
