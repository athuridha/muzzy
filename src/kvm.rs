mod hub;
use crate::{
    Result,
    layout::{DOWN, LEFT, RIGHT, Shared, UP},
};
use chacha20poly1305::{ChaCha20Poly1305, KeyInit, aead::AeadInPlace};
use hkdf::Hkdf;
use sha2::Sha256;
use std::{
    cell::RefCell,
    collections::HashSet,
    io::{Read, Write},
    net::{Ipv4Addr, Shutdown, SocketAddr, TcpListener, TcpStream},
    ptr::null_mut,
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
        mpsc,
    },
    thread,
    time::Duration,
};
use windows_sys::Win32::{
    Foundation::*,
    System::{LibraryLoader::GetModuleHandleW, Threading::GetCurrentThreadId},
    UI::{Input::KeyboardAndMouse::*, WindowsAndMessaging::*},
};

pub const PORT: u16 = 9861;
const INTERVAL: Duration = Duration::from_millis(350);
const TIMEOUT: Duration = Duration::from_secs(2);
const ENTER: u8 = 1;
const MOVE: u8 = 2;
const MOUSE: u8 = 3;
const KEY: u8 = 4;
const RETURN: u8 = 5;
const RELEASE: u8 = 6;
const PING: u8 = 7;
const HELLO: u8 = 8;
const CLAIM: u8 = 9;
const MASK: u8 = 10;
const CROSS: u8 = 11;

pub enum Event {
    Online(Vec<i32>),
    Status(String),
    Done(Option<String>),
}

#[derive(Clone, Copy)]
pub enum Role {
    Host,
    Join(Ipv4Addr, i32),
}

#[derive(Clone, Copy)]
struct Packet(u8, i32, i32, i32);

impl Packet {
    fn bytes(self) -> [u8; 13] {
        let mut bytes = [0; 13];
        bytes[0] = self.0;
        let (words, _) = bytes[1..].as_chunks_mut::<4>();
        for (destination, value) in words.iter_mut().zip([self.1, self.2, self.3]) {
            *destination = value.to_le_bytes();
        }
        bytes
    }

    fn decode(bytes: &[u8; 13]) -> Self {
        let word = |start| i32::from_le_bytes(bytes[start..start + 4].try_into().unwrap());
        Self(bytes[0], word(1), word(5), word(9))
    }
}

pub fn new_key() -> Result<String> {
    let mut bytes = [0u8; 32];
    getrandom::fill(&mut bytes).map_err(|err| err.to_string())?;
    use std::fmt::Write;
    let mut key = String::with_capacity(64);
    for byte in bytes {
        write!(&mut key, "{byte:02x}")?;
    }
    Ok(key)
}

pub fn parse_key(value: &str) -> Result<[u8; 32]> {
    let value = value.trim();
    if value.len() != 64 || !value.bytes().all(|b| b.is_ascii_hexdigit()) {
        return Err("Enter the 64-character pairing code from the host.".into());
    }
    let mut key = [0; 32];
    for (index, byte) in key.iter_mut().enumerate() {
        *byte = u8::from_str_radix(&value[index * 2..index * 2 + 2], 16)?;
    }
    Ok(key)
}

struct Cipher {
    cipher: ChaCha20Poly1305,
    sequence: u64,
}

impl Cipher {
    fn next(&mut self) -> Result<[u8; 12]> {
        let mut nonce = [0; 12];
        nonce[4..].copy_from_slice(&self.sequence.to_le_bytes());
        self.sequence = self
            .sequence
            .checked_add(1)
            .ok_or("The control session ended.")?;
        Ok(nonce)
    }

    fn send(&mut self, stream: &mut TcpStream, packet: Packet) -> Result<()> {
        let mut payload = packet.bytes();
        let nonce = self.next()?;
        let tag = self
            .cipher
            .encrypt_in_place_detached((&nonce).into(), b"", &mut payload)
            .map_err(|_| "Could not encrypt the control message.")?;
        let mut frame = [0u8; 29];
        frame[..13].copy_from_slice(&payload);
        frame[13..].copy_from_slice(&tag);
        stream.write_all(&frame)?;
        Ok(())
    }

    fn read(&mut self, stream: &mut TcpStream) -> Result<Packet> {
        let mut frame = [0u8; 29];
        stream.read_exact(&mut frame)?;
        let nonce = self.next()?;
        let (payload, tag) = frame.split_at_mut(13);
        self.cipher
            .decrypt_in_place_detached((&nonce).into(), b"", payload, (&*tag).into())
            .map_err(|_| "The pairing code is incorrect or the control session is invalid.")?;
        Ok(Packet::decode((&*payload).try_into()?))
    }
}

fn handshake(
    stream: &mut TcpStream,
    key: &[u8; 32],
    host: bool,
    a_left: bool,
) -> Result<(Cipher, Cipher, bool)> {
    stream.set_nonblocking(false)?;
    stream.set_nodelay(true)?;
    stream.set_read_timeout(Some(TIMEOUT))?;
    stream.set_write_timeout(Some(TIMEOUT))?;
    let mut local = [0u8; 32];
    let mut remote = [0u8; 32];
    getrandom::fill(&mut local).map_err(|err| err.to_string())?;
    stream.write_all(&local)?;
    stream.read_exact(&mut remote)?;
    let salt = if host {
        [local, remote]
    } else {
        [remote, local]
    }
    .concat();
    let hkdf = Hkdf::<Sha256>::new(Some(&salt), key);
    let build = |direction: &[u8]| -> Result<Cipher> {
        let mut key = [0; 32];
        hkdf.expand(direction, &mut key)
            .map_err(|_| "Could not generate the session key.")?;
        Ok(Cipher {
            cipher: ChaCha20Poly1305::new((&key).into()),
            sequence: 0,
        })
    };
    let a_to_b = build(b"muzzy KVM v2 A to B")?;
    let b_to_a = build(b"muzzy KVM v2 B to A")?;
    let (mut tx, mut rx) = if host {
        (a_to_b, b_to_a)
    } else {
        (b_to_a, a_to_b)
    };
    tx.send(stream, Packet(HELLO, i32::from(a_left), 0, 0))?;
    let hello = rx.read(stream)?;
    if hello.0 != HELLO {
        return Err("The devices use incompatible control protocols.".into());
    }
    Ok((tx, rx, if host { a_left } else { hello.1 == 1 }))
}

pub fn run(
    role: Role,
    key: [u8; 32],
    layout: Shared,
    stop: Arc<AtomicBool>,
    edges: Arc<AtomicBool>,
    events: mpsc::Sender<Event>,
) -> Result<()> {
    match role {
        Role::Host => hub::host(key, layout, stop, edges, events),
        Role::Join(ip, id) => {
            let target = SocketAddr::from((ip, PORT));
            let mut stream = TcpStream::connect_timeout(&target, Duration::from_secs(5))
                .map_err(|err| format!("Could not reach {target}. Check the current host IP, Start pairing, and the shared local network. ({err})"))?;
            let (mut tx, mut rx, _) = handshake(&mut stream, &key, false, false)
                .map_err(|err| format!("Reached {target}, but pairing failed. Copy the current pairing code from the host. ({err})"))?;
            tx.send(&mut stream, Packet(CLAIM, id, 0, 0))?;
            let first = rx
                .read(&mut stream)
                .map_err(|_| "The slot is unavailable, already in use, or the session ended.")?;
            if first.0 != MASK {
                return Err("The host returned an invalid session response.".into());
            }
            let _ = events.send(Event::Status(format!("Connected as Screen {id}")));
            session(&mut stream, tx, rx, stop, edges, false, first.1)
        }
    }
}
fn session(
    stream: &mut TcpStream,
    mut tx: Cipher,
    mut rx: Cipher,
    stop: Arc<AtomicBool>,
    edges: Arc<AtomicBool>,
    host: bool,
    mask: i32,
) -> Result<()> {
    let thread_id = unsafe {
        PeekMessageW(&mut MSG::default(), null_mut(), 0, 0, PM_NOREMOVE);
        GetCurrentThreadId()
    };
    let mut reader = stream.try_clone()?;
    let mut writer = stream.try_clone()?;
    let network_lost = Arc::new(AtomicBool::new(false));
    let (out, outbound) = mpsc::sync_channel(256);
    let (incoming, input) = mpsc::sync_channel(256);
    let lost = Arc::clone(&network_lost);
    let read = thread::spawn(move || {
        while let Ok(packet) = rx.read(&mut reader) {
            if packet.0 != PING {
                if incoming.try_send(packet).is_err() {
                    break;
                }
                unsafe {
                    PostThreadMessageW(thread_id, WM_APP, 0, 0);
                }
            }
        }
        lost.store(true, Ordering::Relaxed);
        let _ = reader.shutdown(Shutdown::Both);
    });
    let lost = Arc::clone(&network_lost);
    let write = thread::spawn(move || {
        loop {
            let packet = match outbound.recv_timeout(INTERVAL) {
                Ok(packet) => packet,
                Err(mpsc::RecvTimeoutError::Timeout) => Packet(PING, 0, 0, 0),
                Err(mpsc::RecvTimeoutError::Disconnected) => break,
            };
            if tx.send(&mut writer, packet).is_err() {
                break;
            }
        }
        lost.store(true, Ordering::Relaxed);
        let _ = writer.shutdown(Shutdown::Both);
    });
    let result = pump(out, input, &stop, edges, &network_lost, host, mask);
    let _ = stream.shutdown(Shutdown::Both);
    let _ = read.join();
    let _ = write.join();
    result?;
    if stop.load(Ordering::Relaxed) {
        Ok(())
    } else {
        Err("Control disconnected. Pair again to reconnect.".into())
    }
}

#[derive(PartialEq, Eq)]
enum Mode {
    Local,
    Sending,
    Receiving,
}

struct Hook {
    mode: Mode,
    host: bool,
    mask: i32,
    stop: Arc<AtomicBool>,
    edges: Arc<AtomicBool>,
    to_peer: mpsc::SyncSender<Packet>,
    warp: Option<POINT>,
    held_keys: HashSet<(i32, i32, i32)>,
    held_buttons: HashSet<(u32, u32)>,
    release: bool,
}

thread_local! { static HOOK: RefCell<Option<Hook>> = const { RefCell::new(None) }; }

impl Hook {
    fn send(&self, packet: Packet) {
        if self.to_peer.try_send(packet).is_err() {
            self.stop.store(true, Ordering::Relaxed);
        }
    }

    fn stop_remote(&mut self) {
        if self.mode == Mode::Receiving {
            self.send(Packet(RETURN, relative_y(cursor().y, screen().1), 0, 0));
            self.release = true;
            self.mode = Mode::Local;
        }
    }

    fn inject(&mut self, Packet(kind, a, b, c): Packet) {
        let (width, height) = screen();
        match kind {
            MASK => self.mask = a,
            ENTER if self.mode != Mode::Sending || !self.host => {
                self.mode = Mode::Receiving;
                self.warp = None;
                self.release_all();
                land(b, a, width, height);
            }
            RETURN if self.mode == Mode::Sending => {
                self.mode = Mode::Local;
                self.warp = None;
                land(b, a, width, height);
            }
            RELEASE if self.mode == Mode::Receiving => {
                self.mode = Mode::Local;
                self.release_all();
            }
            MOVE if self.mode == Mode::Receiving => {
                let current = cursor();
                let x = current.x.saturating_add(a.clamp(-2048, 2048));
                let y = current.y.saturating_add(b.clamp(-2048, 2048));
                if self.held_buttons.is_empty()
                    && self.held_keys.is_empty()
                    && let Some((dir, part)) = boundary(x, y, a, b, width, height, self.mask)
                {
                    self.send(Packet(CROSS, part, dir, 0));
                } else {
                    position(x, y, width, height);
                }
            }
            KEY if self.mode == Mode::Receiving
                && (1..=254).contains(&a)
                && (0..=255).contains(&b)
                && c & !3 == 0 =>
            {
                let identity = (a, b, c & 1);
                if c & 2 == 0 {
                    self.held_keys.insert(identity);
                } else {
                    self.held_keys.remove(&identity);
                }
                key(a, b, c);
            }
            MOUSE if self.mode == Mode::Receiving => {
                if let Some((flags, data, key)) = mouse_action(a as u32, b) {
                    if let Some(button) = key {
                        if flags == button.0 {
                            self.held_buttons.insert(button);
                        } else {
                            self.held_buttons.remove(&button);
                        }
                    }
                    mouse(flags, data, 0, 0);
                }
            }
            _ => {}
        }
    }

    fn release_all(&mut self) {
        self.release = false;
        for (vk, scan, flags) in self.held_keys.drain() {
            key(vk, scan, flags | 2);
        }
        for (down, data) in self.held_buttons.drain() {
            mouse(down << 1, data, 0, 0);
        }
    }
}

fn pump(
    out: mpsc::SyncSender<Packet>,
    input: mpsc::Receiver<Packet>,
    stop: &Arc<AtomicBool>,
    edges: Arc<AtomicBool>,
    lost: &AtomicBool,
    host: bool,
    mask: i32,
) -> Result<()> {
    HOOK.with(|state| {
        *state.borrow_mut() = Some(Hook {
            mode: Mode::Local,
            host,
            mask,
            stop: Arc::clone(stop),
            edges,
            to_peer: out,
            warp: None,
            held_keys: HashSet::new(),
            held_buttons: HashSet::new(),
            release: false,
        })
    });
    unsafe {
        let instance = GetModuleHandleW(std::ptr::null());
        let mouse_hook = SetWindowsHookExW(WH_MOUSE_LL, Some(mouse_hook), instance, 0);
        let keyboard = SetWindowsHookExW(WH_KEYBOARD_LL, Some(keyboard_hook), instance, 0);
        let ready = !mouse_hook.is_null() && !keyboard.is_null();
        let mut msg = MSG::default();
        while ready && !stop.load(Ordering::Relaxed) && !lost.load(Ordering::Relaxed) {
            for _ in 0..64 {
                if PeekMessageW(&mut msg, null_mut(), 0, 0, PM_REMOVE) == 0 {
                    break;
                }
                TranslateMessage(&msg);
                DispatchMessageW(&msg);
            }
            HOOK.with(|state| {
                let mut state = state.borrow_mut();
                let state = state.as_mut().unwrap();
                for packet in input.try_iter().take(64) {
                    state.inject(packet);
                }
                if state.release {
                    state.release_all();
                }
                if let Some(point) = state.warp.take() {
                    let (width, height) = screen();
                    position(point.x, point.y, width, height);
                }
            });
            MsgWaitForMultipleObjectsEx(0, std::ptr::null(), 15, QS_ALLINPUT, MWMO_INPUTAVAILABLE);
        }
        if !mouse_hook.is_null() {
            UnhookWindowsHookEx(mouse_hook);
        }
        if !keyboard.is_null() {
            UnhookWindowsHookEx(keyboard);
        }
        HOOK.with(|state| {
            if let Some(mut state) = state.take() {
                state.release_all();
            }
        });
        if !ready {
            return Err("Windows could not enable mouse and keyboard sharing.".into());
        }
    }
    Ok(())
}

unsafe extern "system" fn mouse_hook(code: i32, w: WPARAM, l: LPARAM) -> LRESULT {
    unsafe {
        if code >= 0 {
            let event = &*(l as *const MSLLHOOKSTRUCT);
            if event.flags & LLMHF_INJECTED == 0
                && HOOK.with(|state| {
                    let Ok(mut state) = state.try_borrow_mut() else {
                        return false;
                    };
                    let Some(state) = state.as_mut() else {
                        return false;
                    };
                    let msg = w as u32;
                    if state.mode == Mode::Receiving {
                        state.stop_remote();
                    }
                    if state.mode == Mode::Sending {
                        if msg == WM_MOUSEMOVE {
                            if state.warp.is_none() {
                                let now = cursor();
                                let dx = event.pt.x - now.x;
                                let dy = event.pt.y - now.y;
                                if dx != 0 || dy != 0 {
                                    state.send(Packet(MOVE, dx, dy, 0));
                                }
                            }
                        } else {
                            state.send(Packet(
                                MOUSE,
                                msg as i32,
                                (event.mouseData >> 16) as i16 as i32,
                                0,
                            ));
                        }
                        return true;
                    }
                    if msg == WM_MOUSEMOVE && state.edges.load(Ordering::Relaxed) {
                        let now = cursor();
                        let (width, height) = screen();
                        if let Some((dir, part)) = boundary(
                            event.pt.x,
                            event.pt.y,
                            event.pt.x - now.x,
                            event.pt.y - now.y,
                            width,
                            height,
                            state.mask,
                        ) && !(1..=254).any(|key| GetAsyncKeyState(key) < 0)
                        {
                            state.send(Packet(ENTER, part, dir, 0));
                            state.mode = Mode::Sending;
                            state.warp = Some(POINT {
                                x: width / 2,
                                y: height / 2,
                            });
                            return true;
                        }
                    }
                    false
                })
            {
                return 1;
            }
        }
        CallNextHookEx(null_mut(), code, w, l)
    }
}

unsafe extern "system" fn keyboard_hook(code: i32, w: WPARAM, l: LPARAM) -> LRESULT {
    unsafe {
        if code >= 0 {
            let event = &*(l as *const KBDLLHOOKSTRUCT);
            if event.flags & LLKHF_INJECTED == 0
                && HOOK.with(|state| {
                    let Ok(mut state) = state.try_borrow_mut() else {
                        return false;
                    };
                    let Some(state) = state.as_mut() else {
                        return false;
                    };
                    if event.vkCode == VK_F12 as u32
                        && GetAsyncKeyState(VK_CONTROL as i32) < 0
                        && GetAsyncKeyState(VK_MENU as i32) < 0
                    {
                        state.send(Packet(RELEASE, 0, 0, 0));
                        state.stop.store(true, Ordering::Relaxed);
                        return true;
                    }
                    if state.mode == Mode::Receiving {
                        state.stop_remote();
                    }
                    if state.mode != Mode::Sending {
                        return false;
                    }
                    let mut flags = i32::from(event.flags & LLKHF_EXTENDED != 0);
                    if event.flags & LLKHF_UP != 0 {
                        flags |= 2;
                    }
                    state.send(Packet(
                        KEY,
                        event.vkCode as i32,
                        event.scanCode as i32,
                        flags,
                    ));
                    true
                })
            {
                return 1;
            }
        }
        CallNextHookEx(null_mut(), code, w, l)
    }
}

fn screen() -> (i32, i32) {
    unsafe {
        (
            GetSystemMetrics(SM_CXSCREEN).max(10),
            GetSystemMetrics(SM_CYSCREEN).max(10),
        )
    }
}

fn boundary(x: i32, y: i32, dx: i32, dy: i32, w: i32, h: i32, mask: i32) -> Option<(i32, i32)> {
    [
        (LEFT, x <= 0 && dx < 0, y, h),
        (RIGHT, x >= w - 1 && dx > 0, y, h),
        (UP, y <= 0 && dy < 0, x, w),
        (DOWN, y >= h - 1 && dy > 0, x, w),
    ]
    .into_iter()
    .find(|(d, cross, ..)| *cross && mask & (1 << d) != 0)
    .map(|(dir, _, coord, size)| (dir, relative_y(coord, size)))
}
fn land(direction: i32, part: i32, w: i32, h: i32) {
    let (x, y) = match direction {
        LEFT => (w - 5, absolute_y(part, h)),
        RIGHT => (4, absolute_y(part, h)),
        UP => (absolute_y(part, w), h - 5),
        DOWN => (absolute_y(part, w), 4),
        _ => return,
    };
    position(x, y, w, h);
}
fn relative_y(y: i32, height: i32) -> i32 {
    (i64::from(y.clamp(0, height - 1)) * 10_000 / i64::from(height - 1)) as i32
}

fn absolute_y(part: i32, height: i32) -> i32 {
    (i64::from(part.clamp(0, 10_000)) * i64::from(height - 1) / 10_000) as i32
}
fn cursor() -> POINT {
    let mut point = POINT::default();
    unsafe {
        GetCursorPos(&mut point);
    }
    point
}

fn position(x: i32, y: i32, width: i32, height: i32) {
    let normalize = |value: i32, size: i32| {
        ((i64::from(value.clamp(0, size - 1)) * 65536 + 32768) / i64::from(size)) as i32
    };
    mouse(
        MOUSEEVENTF_MOVE | MOUSEEVENTF_ABSOLUTE,
        0,
        normalize(x, width),
        normalize(y, height),
    );
}

fn key(vk: i32, scan: i32, flags: i32) {
    let mut native = if flags & 1 != 0 {
        KEYEVENTF_EXTENDEDKEY
    } else {
        0
    };
    if flags & 2 != 0 {
        native |= KEYEVENTF_KEYUP;
    }
    if scan != 0 {
        native |= KEYEVENTF_SCANCODE;
    }
    let input = INPUT {
        r#type: INPUT_KEYBOARD,
        Anonymous: INPUT_0 {
            ki: KEYBDINPUT {
                wVk: if scan == 0 { vk as u16 } else { 0 },
                wScan: scan as u16,
                dwFlags: native,
                ..Default::default()
            },
        },
    };
    unsafe {
        SendInput(1, &input, std::mem::size_of::<INPUT>() as i32);
    }
}

fn mouse(flags: u32, data: u32, x: i32, y: i32) {
    let input = INPUT {
        r#type: INPUT_MOUSE,
        Anonymous: INPUT_0 {
            mi: MOUSEINPUT {
                dx: x,
                dy: y,
                mouseData: data,
                dwFlags: flags,
                ..Default::default()
            },
        },
    };
    unsafe {
        SendInput(1, &input, std::mem::size_of::<INPUT>() as i32);
    }
}

type MouseAction = (u32, u32, Option<(u32, u32)>);
fn mouse_action(msg: u32, data: i32) -> Option<MouseAction> {
    let (down, release, data) = match msg {
        WM_LBUTTONDOWN | WM_LBUTTONUP => (MOUSEEVENTF_LEFTDOWN, msg == WM_LBUTTONUP, 0),
        WM_RBUTTONDOWN | WM_RBUTTONUP => (MOUSEEVENTF_RIGHTDOWN, msg == WM_RBUTTONUP, 0),
        WM_MBUTTONDOWN | WM_MBUTTONUP => (MOUSEEVENTF_MIDDLEDOWN, msg == WM_MBUTTONUP, 0),
        WM_XBUTTONDOWN | WM_XBUTTONUP if matches!(data, 1 | 2) => {
            (MOUSEEVENTF_XDOWN, msg == WM_XBUTTONUP, data as u32)
        }
        WM_MOUSEWHEEL => return Some((MOUSEEVENTF_WHEEL, data as u32, None)),
        WM_MOUSEHWHEEL => return Some((MOUSEEVENTF_HWHEEL, data as u32, None)),
        _ => return None,
    };
    Some((
        if release { down << 1 } else { down },
        data,
        Some((down, data)),
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pairing_authenticates_and_transports_event() {
        let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).unwrap();
        let addr = listener.local_addr().unwrap();
        let host = thread::spawn(move || {
            let (mut peer, _) = listener.accept().unwrap();
            let (_, mut rx, _) = handshake(&mut peer, &[42; 32], true, false).unwrap();
            assert_eq!(
                rx.read(&mut peer).unwrap().bytes(),
                Packet(MOVE, -12, 8, 0).bytes()
            );
        });
        let mut client = TcpStream::connect(addr).unwrap();
        let (mut tx, _, a_left) = handshake(&mut client, &[42; 32], false, true).unwrap();
        assert!(!a_left);
        tx.send(&mut client, Packet(MOVE, -12, 8, 0)).unwrap();
        host.join().unwrap();
    }

    #[test]
    fn different_keys_cannot_pair() {
        let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).unwrap();
        let addr = listener.local_addr().unwrap();
        let host = thread::spawn(move || {
            let (mut peer, _) = listener.accept().unwrap();
            assert!(handshake(&mut peer, &[42; 32], true, true).is_err());
        });
        let mut client = TcpStream::connect(addr).unwrap();
        assert!(handshake(&mut client, &[43; 32], false, true).is_err());
        host.join().unwrap();
    }

    #[test]
    fn local_pair_can_install_and_release_both_hook_sessions() {
        let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).unwrap();
        let addr = listener.local_addr().unwrap();
        let stop = Arc::new(AtomicBool::new(false));
        let a_stop = Arc::clone(&stop);
        let host = thread::spawn(move || {
            let (mut peer, _) = listener.accept().unwrap();
            let (tx, rx, _) = handshake(&mut peer, &[22; 32], true, true).unwrap();
            session(
                &mut peer,
                tx,
                rx,
                a_stop,
                Arc::new(AtomicBool::new(false)),
                true,
                0,
            )
            .map_err(|err| err.to_string())
        });
        let b_stop = Arc::clone(&stop);
        let client = thread::spawn(move || {
            let mut peer = TcpStream::connect(addr).unwrap();
            let (tx, rx, _) = handshake(&mut peer, &[22; 32], false, true).unwrap();
            session(
                &mut peer,
                tx,
                rx,
                b_stop,
                Arc::new(AtomicBool::new(false)),
                false,
                0,
            )
            .map_err(|err| err.to_string())
        });
        thread::sleep(Duration::from_millis(150));
        stop.store(true, Ordering::Relaxed);
        host.join().unwrap().unwrap();
        client.join().unwrap().unwrap();
    }
}
