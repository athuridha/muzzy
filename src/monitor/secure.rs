use crate::Result;
use chacha20poly1305::{ChaCha20Poly1305, KeyInit, aead::AeadInPlace};
use hkdf::Hkdf;
use sha2::Sha256;
use spake2::{Ed25519Group, Identity, Password, Spake2};
use std::io::{Read, Write};

pub(crate) type Secret = [u8; 32];
const MAX_PACKET: usize = 1024 * 1024;
const TAG_BYTES: usize = 16;
const VERSION: &[u8; 4] = b"MZM1";

#[derive(Clone, Copy)]
pub(crate) enum Request {
    Pair,
    Resume,
}

pub(crate) fn begin(stream: &mut (impl Read + Write), request: Request) -> Result<()> {
    stream.write_all(VERSION)?;
    stream.write_all(&[match request {
        Request::Pair => 1,
        Request::Resume => 2,
    }])?;
    Ok(())
}

pub(crate) fn request(stream: &mut (impl Read + Write)) -> Result<Request> {
    let mut message = [0; 5];
    stream.read_exact(&mut message)?;
    match (&message[..4], message[4]) {
        (version, 1) if version == VERSION => Ok(Request::Pair),
        (version, 2) if version == VERSION => Ok(Request::Resume),
        _ => Err("Unsupported Live Monitor protocol.".into()),
    }
}

pub(crate) fn pair(
    stream: &mut (impl Read + Write),
    pin: &str,
    host: bool,
) -> Result<(Channel, Secret)> {
    let password = Password::new(pin.as_bytes());
    let viewer_id = Identity::new(b"Muzzy Live Monitor viewer v1");
    let host_id = Identity::new(b"Muzzy Live Monitor host v1");
    let (exchange, local) = if host {
        Spake2::<Ed25519Group>::start_b(&password, &viewer_id, &host_id)
    } else {
        Spake2::<Ed25519Group>::start_a(&password, &viewer_id, &host_id)
    };
    let mut remote = [0; 33];
    stream.write_all(&local)?;
    stream.read_exact(&mut remote)?;
    let key = exchange
        .finish(&remote)
        .map_err(|_| "Invalid PIN handshake.")?;
    let (mut channel, resume) = derive(&key, b"Muzzy Live Monitor pair v1", host)?;
    channel.confirm(stream, host)?;
    Ok((channel, resume))
}

pub(crate) fn resume(
    stream: &mut (impl Read + Write),
    secret: &Secret,
    host: bool,
) -> Result<Channel> {
    let mut local = [0; 32];
    let mut remote = [0; 32];
    getrandom::fill(&mut local).map_err(|err| err.to_string())?;
    stream.write_all(&local)?;
    stream.read_exact(&mut remote)?;
    let mut salt = [0; 64];
    let (viewer, host_nonce) = if host {
        (remote, local)
    } else {
        (local, remote)
    };
    salt[..32].copy_from_slice(&viewer);
    salt[32..].copy_from_slice(&host_nonce);
    let (mut channel, _) = derive(secret, &salt, host)?;
    channel.confirm(stream, host)?;
    Ok(channel)
}

fn derive(secret: &[u8], salt: &[u8], host: bool) -> Result<(Channel, Secret)> {
    let hkdf = Hkdf::<Sha256>::new(Some(salt), secret);
    let mut keys = [0; 96];
    hkdf.expand(b"Muzzy encrypted preview v1", &mut keys)
        .map_err(|_| "Could not derive preview keys.")?;
    let (out, inbound) = if host {
        (&keys[..32], &keys[32..64])
    } else {
        (&keys[32..64], &keys[..32])
    };
    Ok((
        Channel {
            tx: Cipher::new(out)?,
            rx: Cipher::new(inbound)?,
        },
        keys[64..].try_into()?,
    ))
}

pub(crate) struct Channel {
    tx: Cipher,
    rx: Cipher,
}

impl Channel {
    fn confirm(&mut self, stream: &mut (impl Read + Write), host: bool) -> Result<()> {
        if host {
            if self.read(stream)? != b"watch" {
                return Err("Invalid viewer confirmation.".into());
            }
            let mut confirmation = *b"ready";
            self.send(stream, &mut confirmation)
        } else {
            let mut confirmation = *b"watch";
            self.send(stream, &mut confirmation)?;
            if self.read(stream)? != b"ready" {
                return Err("Invalid host confirmation.".into());
            }
            Ok(())
        }
    }

    pub(crate) fn send(
        &mut self,
        stream: &mut (impl Read + Write),
        bytes: &mut [u8],
    ) -> Result<()> {
        if bytes.is_empty() || bytes.len() > MAX_PACKET {
            return Err("Invalid preview packet size.".into());
        }
        let nonce = self.tx.nonce()?;
        let tag = self
            .tx
            .key
            .encrypt_in_place_detached((&nonce).into(), VERSION, bytes)
            .map_err(|_| "Could not encrypt the preview packet.")?;
        stream.write_all(&(bytes.len() as u32).to_be_bytes())?;
        stream.write_all(bytes)?;
        stream.write_all(&tag)?;
        Ok(())
    }

    pub(crate) fn read(&mut self, stream: &mut (impl Read + Write)) -> Result<Vec<u8>> {
        let mut header = [0; 4];
        stream.read_exact(&mut header)?;
        let len = u32::from_be_bytes(header) as usize;
        if !(1..=MAX_PACKET).contains(&len) {
            return Err("Invalid preview packet size.".into());
        }
        let mut bytes = vec![0; len];
        let mut tag = [0; TAG_BYTES];
        stream.read_exact(&mut bytes)?;
        stream.read_exact(&mut tag)?;
        let nonce = self.rx.nonce()?;
        self.rx
            .key
            .decrypt_in_place_detached((&nonce).into(), VERSION, &mut bytes, (&tag).into())
            .map_err(|_| "Could not authenticate the preview packet.")?;
        Ok(bytes)
    }
}

struct Cipher {
    key: ChaCha20Poly1305,
    sequence: u64,
}

impl Cipher {
    fn new(key: &[u8]) -> Result<Self> {
        Ok(Self {
            key: ChaCha20Poly1305::new_from_slice(key).map_err(|_| "Invalid preview key.")?,
            sequence: 0,
        })
    }

    fn nonce(&mut self) -> Result<[u8; 12]> {
        let mut nonce = [0; 12];
        nonce[4..].copy_from_slice(&self.sequence.to_be_bytes());
        self.sequence = self
            .sequence
            .checked_add(1)
            .ok_or("The preview session ended.")?;
        Ok(nonce)
    }
}
