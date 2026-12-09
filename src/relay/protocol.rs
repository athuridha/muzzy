pub(super) type Room = [u8; 16];
pub(super) const MAGIC: [u8; 4] = *b"MZR1";
pub(super) const HOST: u8 = 1;
pub(super) const JOIN: u8 = 2;
pub(super) const WAITING: u8 = 1;
pub(super) const MATCHED: u8 = 2;
pub(super) const UNAVAILABLE: u8 = 3;
