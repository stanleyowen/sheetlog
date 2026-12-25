//! Keys and message sealing. `ui/src/panel/link.ts` is the other half and must match.
//!
//! - room = HKDF(code, "sheetlog/room/1"): tells the server which two ends belong together.
//! - Every connection starts with 16 random bytes from each side. The two message keys come from
//!   HKDF(code, salt = both), so nothing recorded from one connection works in another.
//! - Each message uses AES-256-GCM with its position as the nonce, so one that was changed,
//!   repeated, left out or moved is noticed at the next message, and ends the connection. If
//!   nothing arrives after it, a missing last message is only noticed by waiting too long.
use aes_gcm::aead::{Aead, KeyInit, Payload};
use aes_gcm::{Aes256Gcm, Key, Nonce};
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use base64::Engine;
use hkdf::Hkdf;
use sha2::Sha256;

pub const HELLO: u8 = 1;
pub const WELCOME: u8 = 2;
pub const SEALED: u8 = 3;
pub const REFUSED: u8 = 4;
pub const PIECE: usize = 128 * 1024;

/// No i, l, o or u, which are easy to misread.
const LETTERS: &[u8; 32] = b"0123456789abcdefghjkmnpqrstvwxyz";

/// 160 random bits, written as eight groups of four letters.
#[derive(Clone)]
pub struct Code([u8; 20]);

impl Code {
    pub fn generate() -> Result<Self, getrandom::Error> {
        let mut b = [0; 20];
        getrandom::fill(&mut b)?;
        Ok(Self(b))
    }

    pub fn parse(s: &str) -> Option<Self> {
        let (mut out, mut n, mut bits, mut count) = ([0u8; 20], 0u32, 0, 0);
        for c in s.bytes().filter(u8::is_ascii_alphanumeric) {
            let c = match c.to_ascii_lowercase() {
                b'o' => b'0',
                b'i' | b'l' => b'1',
                c => c,
            };
            n = n << 5 | LETTERS.iter().position(|l| *l == c)? as u32;
            bits += 5;
            if bits >= 8 {
                bits -= 8;
                *out.get_mut(count)? = (n >> bits) as u8;
                n &= (1 << bits) - 1;
                count += 1;
            }
        }
        (count == 20 && bits == 0).then_some(Self(out))
    }

    fn expand(&self, salt: &[u8], info: &str) -> [u8; 32] {
        let mut out = [0; 32];
        // Only fails for outputs over 8,160 bytes.
        let _ = Hkdf::<Sha256>::new(Some(salt), &self.0).expand(info.as_bytes(), &mut out);
        out
    }

    pub fn room(&self) -> String {
        URL_SAFE_NO_PAD.encode(self.expand(&[], "sheetlog/room/1"))
    }
}

impl std::fmt::Display for Code {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        for (g, chunk) in self.0.chunks(5).enumerate() {
            let n = chunk.iter().fold(0u64, |n, b| n << 8 | u64::from(*b));
            for i in 0..8 {
                if i % 4 == 0 && (g, i) != (0, 0) {
                    f.write_str("-")?;
                }
                write!(f, "{}", LETTERS[(n >> (35 - 5 * i) & 31) as usize] as char)?;
            }
        }
        Ok(())
    }
}

/// Never shown by accident, for example in a log.
impl std::fmt::Debug for Code {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Code(…)")
    }
}

struct Direction {
    cipher: Aes256Gcm,
    count: u64,
}

impl Direction {
    fn new(key: [u8; 32]) -> Self {
        Self { cipher: Aes256Gcm::new(&Key::<Aes256Gcm>::from(key)), count: 0 }
    }

    fn nonce(&mut self) -> [u8; 12] {
        let mut n = [0; 12];
        n[4..].copy_from_slice(&self.count.to_be_bytes());
        self.count += 1;
        n
    }
}

/// One panel's connection.
pub struct Session {
    send: Direction,
    receive: Direction,
    partial: Vec<u8>,
}

impl Session {
    /// `ours` and `theirs` are the random bytes each side chose for this connection.
    pub fn new(code: &Code, panel: &[u8; 16], desktop: &[u8; 16], is_desktop: bool) -> Self {
        let salt = [panel.as_slice(), desktop].concat();
        let up = Direction::new(code.expand(&salt, "sheetlog/panel-to-desktop/1"));
        let down = Direction::new(code.expand(&salt, "sheetlog/desktop-to-panel/1"));
        let (send, receive) = if is_desktop { (down, up) } else { (up, down) };
        Self { send, receive, partial: Vec::new() }
    }

    /// Seals a message, split into pieces small enough for the server.
    pub fn seal(&mut self, message: &[u8]) -> Vec<Vec<u8>> {
        let pieces: Vec<&[u8]> = if message.is_empty() { vec![&[]] } else { message.chunks(PIECE).collect() };
        let last = pieces.len() - 1;
        pieces
            .iter()
            .enumerate()
            .filter_map(|(i, piece)| {
                let head = [SEALED, u8::from(i < last)];
                let nonce = Nonce::from(self.send.nonce());
                let sealed = self.send.cipher.encrypt(&nonce, Payload { msg: piece, aad: &head }).ok()?;
                Some([head.as_slice(), &sealed].concat())
            })
            .collect()
    }

    /// Returns a message once all its pieces have arrived. Fails if anything was altered.
    pub fn open(&mut self, frame: &[u8], limit: usize) -> Result<Option<Vec<u8>>, ()> {
        let (head, body) = frame.split_at_checked(2).ok_or(())?;
        let nonce = Nonce::from(self.receive.nonce());
        let piece = self.receive.cipher.decrypt(&nonce, Payload { msg: body, aad: head }).map_err(|_| ())?;
        if self.partial.len() + piece.len() > limit {
            return Err(());
        }
        self.partial.extend(piece);
        Ok((head[1] == 0).then(|| std::mem::take(&mut self.partial)))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn pair() -> (Session, Session) {
        let code = Code::generate().unwrap();
        (Session::new(&code, &[1; 16], &[2; 16], false), Session::new(&code, &[1; 16], &[2; 16], true))
    }

    #[test]
    fn codes_survive_being_typed() {
        let c = Code([7; 20]);
        let s = c.to_string();
        assert_eq!(s.len(), 39);
        assert_eq!(Code::parse(&s).unwrap().0, c.0);
        assert_eq!(Code::parse(&s.to_uppercase().replace('-', " ").replace('0', "O").replace('1', "l")).unwrap().0, c.0);
        for bad in ["", "abcd", &s[1..], &format!("{s}0"), &s.replace('0', "u")] {
            assert!(Code::parse(bad).is_none(), "{bad}");
        }
        assert_eq!(c.room().len(), 43);
        assert_eq!(format!("{c:?}"), "Code(…)");
    }

    #[test]
    fn long_messages_arrive_whole() {
        let (mut panel, mut desktop) = pair();
        let long = vec![9; PIECE * 2 + 5];
        let frames = desktop.seal(&long);
        assert_eq!(frames.len(), 3);
        assert_eq!(panel.open(&frames[0], usize::MAX), Ok(None));
        assert_eq!(panel.open(&frames[1], usize::MAX), Ok(None));
        assert_eq!(panel.open(&frames[2], usize::MAX), Ok(Some(long)));
        let f = panel.seal(b"");
        assert_eq!(desktop.open(&f[0], 10), Ok(Some(vec![])));
    }

    #[test]
    fn tampering_is_noticed() {
        let frames = |d: &mut Session| [d.seal(b"one").remove(0), d.seal(b"two").remove(0)];
        let (mut p, mut d) = pair();
        let [one, two] = frames(&mut d);
        assert!(p.open(&two, 99).is_err(), "out of order");
        let (mut p, mut d) = pair();
        let [one2, _] = frames(&mut d);
        assert!(p.open(&one, 99).is_err(), "another code");
        assert!(p.open(&one2, 99).is_err(), "position already used");
        let (mut p, mut d) = pair();
        let one = d.seal(b"one").remove(0);
        assert!(p.open(&one, 99).is_ok());
        assert!(p.open(&one, 99).is_err(), "repeated");
        for i in 0..one.len() {
            let (mut p, mut d) = pair();
            let mut f = d.seal(b"one").remove(0);
            f[i] ^= 1;
            // The first byte says which kind of message this is, and is covered too.
            assert!(p.open(&f, 99).is_err(), "byte {i}");
        }
        let (mut p, mut d) = pair();
        let own = d.seal(b"x").remove(0);
        assert!(d.open(&own, 99).is_err(), "sent back to its sender");
        assert!(p.open(&own, 0).is_err(), "over the limit");
        assert!(p.open(&[3], 99).is_err());
    }
}
