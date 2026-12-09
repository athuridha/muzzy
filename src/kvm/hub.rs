use super::*;
use crate::layout::{CAPACITY, Layout, Shared};
use std::collections::HashMap;
type Sender = mpsc::SyncSender<Packet>;
type Links = HashMap<i32, Sender>;

#[derive(Default)]
struct Router {
    active: Option<(i32, i32)>,
}

impl Router {
    fn reset(&mut self, links: &Links) {
        if let Some((source, target)) = self.active.take() {
            deliver(links, target, Packet(RELEASE, 0, 0, 0));
            deliver(links, source, Packet(RETURN, 5000, 0, 0));
        }
    }
    fn route(&mut self, from: i32, p: Packet, layout: &Layout, links: &Links) {
        match p.0 {
            ENTER | CROSS => {
                let crossing = p.0 == CROSS;
                if crossing && self.active.is_none_or(|(_, t)| t != from) {
                    return;
                }
                if !crossing && self.active.is_some() {
                    deliver(links, from, Packet(RETURN, p.1, p.2 ^ 1, 0));
                    return;
                }
                let Some(next) = layout.neighbor(from, p.2, |n| links.contains_key(&n)) else {
                    if !crossing {
                        deliver(links, from, Packet(RETURN, p.1, p.2 ^ 1, 0));
                    }
                    return;
                };
                let source = if crossing {
                    self.active.unwrap().0
                } else {
                    from
                };
                if crossing {
                    deliver(links, from, Packet(RELEASE, 0, 0, 0));
                }
                if next == source {
                    self.active = None;
                    deliver(links, source, Packet(RETURN, p.1, p.2, 0));
                } else {
                    self.active = Some((source, next));
                    deliver(links, next, Packet(ENTER, p.1, p.2, 0));
                }
            }
            MOVE | MOUSE | KEY => {
                if let Some((source, target)) = self.active
                    && source == from
                {
                    deliver(links, target, p);
                }
            }
            RELEASE | RETURN if self.active.is_some_and(|(s, t)| s == from || t == from) => {
                self.reset(links)
            }
            _ => {}
        }
    }
}
fn deliver(links: &Links, id: i32, p: Packet) {
    if let Some(tx) = links.get(&id) {
        // Bounded backpressure preserves key-up ordering.
        let _ = tx.send(p);
    }
}
struct Join {
    id: i32,
    stream: TcpStream,
    tx: Cipher,
    rx: Cipher,
}
enum Input {
    Data(i32, u64, Packet),
    Lost(i32, u64),
}

fn attach(join: Join, generation: u64, network: mpsc::SyncSender<Input>) -> Result<Sender> {
    let Join {
        id,
        mut stream,
        mut tx,
        mut rx,
    } = join;
    let mut reader = stream.try_clone()?;
    let (send, recv) = mpsc::sync_channel(256);
    thread::spawn(move || {
        while let Ok(p) = rx.read(&mut reader) {
            if p.0 != PING && network.send(Input::Data(id, generation, p)).is_err() {
                break;
            }
        }
        let _ = reader.shutdown(Shutdown::Both);
        let _ = network.send(Input::Lost(id, generation));
    });
    thread::spawn(move || {
        loop {
            let p = match recv.recv_timeout(INTERVAL) {
                Ok(p) => p,
                Err(mpsc::RecvTimeoutError::Timeout) => Packet(PING, 0, 0, 0),
                Err(_) => break,
            };
            if tx.send(&mut stream, p).is_err() {
                break;
            }
        }
        let _ = stream.shutdown(Shutdown::Both);
    });
    Ok(send)
}

pub(super) fn host(
    key: [u8; 32],
    layout: Shared,
    stop: Arc<AtomicBool>,
    edges: Arc<AtomicBool>,
    events: mpsc::Sender<Event>,
) -> Result<()> {
    let listener = TcpListener::bind((Ipv4Addr::UNSPECIFIED, PORT))?;
    serve(listener, key, layout, stop, edges, events)
}
fn serve(
    listener: TcpListener,
    key: [u8; 32],
    layout: Shared,
    stop: Arc<AtomicBool>,
    edges: Arc<AtomicBool>,
    events: mpsc::Sender<Event>,
) -> Result<()> {
    listener.set_nonblocking(true)?;
    let (new_link, joins) = mpsc::sync_channel(8);
    let finished = Arc::new(AtomicBool::new(false));
    let accept_stop = finished.clone();
    let accept = thread::spawn(move || {
        while !accept_stop.load(Ordering::Relaxed) {
            match listener.accept() {
                Ok((mut stream, _)) => {
                    if let Ok((tx, mut rx, _)) = handshake(&mut stream, &key, true, false)
                        && let Ok(Packet(CLAIM, id, _, _)) = rx.read(&mut stream)
                        && (2..=CAPACITY as i32).contains(&id)
                    {
                        let _ = new_link.try_send(Join { id, stream, tx, rx });
                    }
                }
                Err(err) if err.kind() == std::io::ErrorKind::WouldBlock => {
                    thread::sleep(Duration::from_millis(20))
                }
                Err(_) => break,
            }
        }
    });
    let (local_tx, local_rx) = mpsc::sync_channel(256);
    let (out, input) = mpsc::sync_channel(256);
    let hub_stop = finished.clone();
    let router = thread::spawn(move || {
        let (net, network) = mpsc::sync_channel(512);
        let mut links = Links::from([(1, out)]);
        let mut generations = HashMap::new();
        let mut serial = 0;
        let mut router = Router::default();
        let mut last = None;
        let _ = events.send(Event::Status("Session active".into()));
        while !hub_stop.load(Ordering::Relaxed) {
            let grid = layout.lock().unwrap().clone();
            for join in joins.try_iter() {
                let id = join.id;
                if !grid.cells.contains(&id) || links.contains_key(&id) {
                    continue;
                }
                serial += 1;
                if let Ok(tx) = attach(join, serial, net.clone()) {
                    last = None;
                    links.insert(id, tx);
                    generations.insert(id, serial);
                }
            }
            for msg in network.try_iter().take(512) {
                match msg {
                    Input::Data(id, g, p) if generations.get(&id) == Some(&g) => {
                        router.route(id, p, &grid, &links)
                    }
                    Input::Lost(id, g) if generations.get(&id) == Some(&g) => {
                        links.remove(&id);
                        generations.remove(&id);
                        if router.active.is_some_and(|(s, t)| s == id || t == id) {
                            router.reset(&links);
                        }
                    }
                    _ => {}
                }
            }
            let mut ids = links.keys().copied().collect::<Vec<_>>();
            ids.sort_unstable();
            if last.as_ref() != Some(&(grid.clone(), ids.clone())) {
                for &id in &ids {
                    let mask = (0..4)
                        .filter(|&d| grid.neighbor(id, d, |n| links.contains_key(&n)).is_some())
                        .fold(0, |m, d| m | (1 << d));
                    deliver(&links, id, Packet(MASK, mask, 0, 0));
                }
                let _ = events.send(Event::Online(ids.clone()));
                last = Some((grid.clone(), ids));
            }
            for p in local_rx.try_iter().take(256) {
                router.route(1, p, &grid, &links);
            }
            thread::sleep(Duration::from_millis(1));
        }
    });
    let result = pump(local_tx, input, &stop, edges, &finished, true, 0);
    finished.store(true, Ordering::Relaxed);
    let _ = router.join();
    let _ = accept.join();
    result
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn two_authenticated_guests_exchange_input_through_host() {
        let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).unwrap();
        let addr = listener.local_addr().unwrap();
        let stop = Arc::new(AtomicBool::new(false));
        let done = stop.clone();
        let mut layout = Layout::default();
        layout.add();
        let grid = Arc::new(std::sync::Mutex::new(layout));
        let (events, _updates) = mpsc::channel();
        let host = thread::spawn(move || {
            serve(
                listener,
                [78; 32],
                grid,
                done,
                Arc::new(AtomicBool::new(false)),
                events,
            )
            .map_err(|e| e.to_string())
        });
        let connect = |id| {
            let mut stream = TcpStream::connect(addr).unwrap();
            let (mut tx, mut rx, _) = handshake(&mut stream, &[78; 32], false, false).unwrap();
            tx.send(&mut stream, Packet(CLAIM, id, 0, 0)).unwrap();
            assert_eq!(rx.read(&mut stream).unwrap().0, MASK);
            (stream, tx, rx)
        };
        let (mut a, mut at, mut ar) = connect(2);
        let (mut b, _, mut br) = connect(3);
        while ar.read(&mut a).unwrap().1 & (1 << 1) == 0 {}
        at.send(&mut a, Packet(ENTER, 1234, 1, 0)).unwrap();
        assert_eq!(br.read(&mut b).unwrap().0, ENTER);
        at.send(&mut a, Packet(MOVE, 30, -4, 0)).unwrap();
        assert_eq!(
            br.read(&mut b).unwrap().bytes(),
            Packet(MOVE, 30, -4, 0).bytes()
        );
        stop.store(true, Ordering::Relaxed);
        host.join().unwrap().unwrap();
    }
    #[test]
    fn crossing_three_screens_routes_to_new_target_and_back() {
        let mut grid = Layout::default();
        grid.add();
        grid.place(3, 5);
        let (a, ar) = mpsc::sync_channel(16);
        let (b, br) = mpsc::sync_channel(16);
        let (c, cr) = mpsc::sync_channel(16);
        let links = Links::from([(1, a), (2, b), (3, c)]);
        let mut router = Router::default();
        router.route(1, Packet(ENTER, 4500, 1, 0), &grid, &links);
        assert_eq!(br.recv().unwrap().0, ENTER);
        router.route(2, Packet(CROSS, 8000, 3, 0), &grid, &links);
        assert_eq!(cr.recv().unwrap().0, ENTER);
        router.route(1, Packet(KEY, 65, 0, 0), &grid, &links);
        assert_eq!(cr.recv().unwrap().0, KEY);
        router.route(3, Packet(CROSS, 8000, 2, 0), &grid, &links);
        router.route(2, Packet(CROSS, 4500, 0, 0), &grid, &links);
        assert_eq!(ar.recv().unwrap().0, RETURN);
        assert!(router.active.is_none());
    }
}
