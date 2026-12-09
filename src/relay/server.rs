use super::protocol::*;
use std::{
    collections::HashMap,
    io::{self, Read, Write},
    net::{Shutdown, TcpListener, TcpStream},
    sync::{
        Arc, Mutex,
        atomic::{AtomicUsize, Ordering},
        mpsc,
    },
    thread,
    time::{Duration, Instant},
};

const MAX_WORKERS: usize = 64;
const IDLE: Duration = Duration::from_secs(20);

struct Waiting {
    id: usize,
    viewer: mpsc::Sender<TcpStream>,
}

type Rooms = Mutex<HashMap<Room, Waiting>>;

pub(super) fn run(listener: TcpListener, stop: impl Fn() -> bool) -> io::Result<()> {
    listener.set_nonblocking(true)?;
    let rooms = Arc::new(Rooms::default());
    let workers = Arc::new(AtomicUsize::new(0));
    let mut id = 0;
    while !stop() {
        match listener.accept() {
            Ok((stream, _)) if workers.load(Ordering::Relaxed) < MAX_WORKERS => {
                id += 1;
                workers.fetch_add(1, Ordering::Relaxed);
                let workers = workers.clone();
                let rooms = rooms.clone();
                let current_id = id;
                thread::spawn(move || {
                    let _ = serve(stream, &rooms, current_id);
                    workers.fetch_sub(1, Ordering::Relaxed);
                });
            }
            Ok(_) => {}
            Err(err) if err.kind() == io::ErrorKind::WouldBlock => {
                thread::sleep(Duration::from_millis(20));
            }
            Err(err) => return Err(err),
        }
    }
    Ok(())
}

fn serve(mut socket: TcpStream, rooms: &Rooms, id: usize) -> io::Result<()> {
    socket.set_nonblocking(false)?;
    socket.set_nodelay(true)?;
    socket.set_read_timeout(Some(Duration::from_secs(4)))?;
    socket.set_write_timeout(Some(Duration::from_secs(4)))?;
    let mut header = [0; 21];
    socket.read_exact(&mut header)?;
    if header[..4] != MAGIC {
        return Ok(());
    }
    let room = header[5..].try_into().unwrap();
    match header[4] {
        HOST => {
            let (viewer, match_rx) = mpsc::channel();
            {
                let mut rooms = rooms.lock().unwrap();
                if rooms.contains_key(&room) {
                    drop(rooms);
                    return socket.write_all(&[UNAVAILABLE]);
                }
                rooms.insert(room, Waiting { id, viewer });
            }
            let matched = wait_for_viewer(&mut socket, match_rx);
            let mut rooms = rooms.lock().unwrap();
            if rooms.get(&room).is_some_and(|waiting| waiting.id == id) {
                rooms.remove(&room);
            }
            drop(rooms);
            if let Some(viewer) = matched? {
                forward(socket, viewer)?;
            }
        }
        JOIN => {
            let host = rooms.lock().unwrap().remove(&room);
            match host {
                Some(host) => {
                    if let Err(mut err) = host.viewer.send(socket) {
                        err.0.write_all(&[UNAVAILABLE])?;
                    }
                }
                None => socket.write_all(&[UNAVAILABLE])?,
            }
        }
        _ => {}
    }
    Ok(())
}

fn wait_for_viewer(
    host: &mut TcpStream,
    viewer: mpsc::Receiver<TcpStream>,
) -> io::Result<Option<TcpStream>> {
    host.write_all(&[WAITING])?;
    host.set_read_timeout(Some(Duration::from_millis(250)))?;
    let start = Instant::now();
    while start.elapsed() < Duration::from_secs(90) {
        if let Ok(viewer) = viewer.try_recv() {
            return Ok(Some(viewer));
        }
        match host.peek(&mut [0]) {
            Err(err) if timed_out(&err) => {}
            Err(err) => return Err(err),
            Ok(_) => return Ok(None),
        }
    }
    Ok(None)
}

fn forward(mut host: TcpStream, mut viewer: TcpStream) -> io::Result<()> {
    for socket in [&mut host, &mut viewer] {
        socket.set_read_timeout(Some(Duration::from_secs(1)))?;
        socket.write_all(&[MATCHED])?;
    }
    let activity = Mutex::new(Instant::now());
    thread::scope(|scope| {
        let reverse = scope.spawn(|| pipe(&viewer, &host, &activity));
        pipe(&host, &viewer, &activity);
        let _ = reverse.join();
    });
    Ok(())
}

fn pipe(mut from: &TcpStream, mut to: &TcpStream, activity: &Mutex<Instant>) {
    let mut buffer = [0; 16 * 1024];
    loop {
        match from.read(&mut buffer) {
            Ok(0) => break,
            Ok(n) => {
                if to.write_all(&buffer[..n]).is_err() {
                    break;
                }
                *activity.lock().unwrap() = Instant::now();
            }
            Err(err) if timed_out(&err) && activity.lock().unwrap().elapsed() < IDLE => {}
            Err(_) => break,
        }
    }
    let _ = to.shutdown(Shutdown::Write);
}

fn timed_out(err: &io::Error) -> bool {
    matches!(
        err.kind(),
        io::ErrorKind::WouldBlock | io::ErrorKind::TimedOut
    )
}
