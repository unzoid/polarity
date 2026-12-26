//! The connection to a TV: requests and answers as in HTTP, in sealed pieces once both know each other.

use ring::aead::{Aad, CHACHA20_POLY1305, LessSafeKey, Nonce, UnboundKey};
use std::io::{self, ErrorKind};
use std::net::SocketAddr;
use std::time::Duration;
use tokio::io::{AsyncReadExt as _, AsyncWriteExt as _};
use tokio::net::TcpStream;
use tokio::time::timeout;

/// A TV that sleeps takes a while to wake up.
const REACHED: Duration = Duration::from_secs(10);
const ANSWERED: Duration = Duration::from_secs(10);
/// How much is sealed as one piece, and what is added to it.
const PIECE: usize = 1024;
const SEAL: usize = 16;
/// More than any answer has.
const MOST: usize = 4 << 20;

/// Seals what is said with one key.
pub struct Lock(LessSafeKey);

impl Lock {
    pub fn new(key: &[u8; 32]) -> Self {
        let key = UnboundKey::new(&CHACHA20_POLY1305, key).expect("the key is as long as it has to be");
        Self(LessSafeKey::new(key))
    }

    fn nonce(name: &[u8; 8]) -> Nonce {
        let mut nonce = [0; 12];
        nonce[4..].copy_from_slice(name);
        Nonce::assume_unique_for_key(nonce)
    }

    pub fn seal(&self, name: &[u8; 8], told: &[u8]) -> Vec<u8> {
        self.seal_with(name, &[], told)
    }

    pub fn open(&self, name: &[u8; 8], sealed: &[u8]) -> Option<Vec<u8>> {
        self.open_with(name, &[], sealed)
    }

    fn seal_with(&self, name: &[u8; 8], beside: &[u8], told: &[u8]) -> Vec<u8> {
        let mut bytes = told.to_vec();
        let sealed = self.0.seal_in_place_append_tag(Self::nonce(name), Aad::from(beside), &mut bytes);
        sealed.expect("nothing told here is too long");
        bytes
    }

    fn open_with(&self, name: &[u8; 8], beside: &[u8], sealed: &[u8]) -> Option<Vec<u8>> {
        let mut bytes = sealed.to_vec();
        Some(self.0.open_in_place(Self::nonce(name), Aad::from(beside), &mut bytes).ok()?.to_vec())
    }
}

/// Both ways of a connection, each with its key and the number of pieces so far.
struct Sealed {
    out: (Lock, u64),
    back: (Lock, u64),
}

impl Sealed {
    fn seal(&mut self, told: &[u8]) -> Vec<u8> {
        let mut bytes = Vec::with_capacity(told.len() + SEAL + 2);
        for piece in told.chunks(PIECE) {
            let length = (piece.len() as u16).to_le_bytes();
            bytes.extend(length);
            bytes.extend(self.out.0.seal_with(&self.out.1.to_le_bytes(), &length, piece));
            self.out.1 += 1;
        }
        bytes
    }

    /// Takes the pieces that are there as a whole.
    fn open(&mut self, raw: &mut Vec<u8>, plain: &mut Vec<u8>) -> io::Result<()> {
        while let [one, other, rest @ ..] = &raw[..] {
            let length = [*one, *other];
            let end = usize::from(u16::from_le_bytes(length)) + SEAL;
            let Some(piece) = rest.get(..end) else { break };
            let opened = self.back.0.open_with(&self.back.1.to_le_bytes(), &length, piece);
            plain.extend(opened.ok_or_else(|| io::Error::new(ErrorKind::InvalidData, "not sealed by the TV"))?);
            self.back.1 += 1;
            raw.drain(..2 + end);
        }
        Ok(())
    }
}

pub struct Answer {
    pub status: u16,
    pub body: Vec<u8>,
}

/// A request or an answer, as it came.
#[derive(Debug, PartialEq)]
pub struct Message {
    /// Three words, such as `POST /command RTSP/1.0` or `RTSP/1.0 200 OK`.
    pub first: [String; 3],
    headers: Vec<(String, String)>,
    pub body: Vec<u8>,
}

impl Message {
    /// The first one in there, if all of it is, and how long it is.
    fn read(bytes: &[u8]) -> io::Result<Option<(Self, usize)>> {
        let strange = || io::Error::new(ErrorKind::InvalidData, "not a message");
        let Some(head) = bytes.windows(4).position(|end| end == b"\r\n\r\n") else {
            return if bytes.len() > MOST { Err(strange()) } else { Ok(None) };
        };
        let text = String::from_utf8_lossy(&bytes[..head]);
        let mut lines = text.split("\r\n");
        let mut words = lines.next().unwrap_or_default().splitn(3, ' ').map(str::to_owned);
        let first = [words.next(), words.next(), words.next()].map(Option::unwrap_or_default);
        let headers = lines.filter_map(|line| line.split_once(':'));
        let headers = headers.map(|(name, value)| (name.trim().to_owned(), value.trim().to_owned())).collect();
        let mut message = Self { first, headers, body: Vec::new() };
        let length: usize = match message.header("content-length") {
            Some(length) => length.parse().ok().filter(|length| *length <= MOST).ok_or_else(strange)?,
            None => 0,
        };
        let end = head + 4 + length;
        let Some(body) = bytes.get(head + 4..end) else { return Ok(None) };
        message.body = body.to_vec();
        Ok(Some((message, end)))
    }

    pub fn header(&self, name: &str) -> Option<&str> {
        self.headers.iter().find(|(own, _)| own.eq_ignore_ascii_case(name)).map(|(_, value)| &value[..])
    }
}

/// A connection to a TV.
pub struct Line {
    stream: TcpStream,
    sealed: Option<Sealed>,
    raw: Vec<u8>,
    plain: Vec<u8>,
}

impl Line {
    pub async fn reach(to: SocketAddr) -> io::Result<Self> {
        let stream = timeout(REACHED, TcpStream::connect(to)).await.map_err(|_| ErrorKind::TimedOut)??;
        stream.set_nodelay(true)?;
        Ok(Self { stream, sealed: None, raw: Vec::new(), plain: Vec::new() })
    }

    pub fn own(&self) -> io::Result<SocketAddr> {
        self.stream.local_addr()
    }

    /// All after this is sealed.
    pub fn seal(&mut self, out: &[u8; 32], back: &[u8; 32]) {
        self.sealed = Some(Sealed { out: (Lock::new(out), 0), back: (Lock::new(back), 0) });
    }

    pub async fn http(
        &mut self,
        method: &str,
        path: &str,
        headers: &[(&str, &str)],
        body: &[u8],
    ) -> io::Result<Answer> {
        self.ask(&format!("{method} {path} HTTP/1.1"), headers, body).await
    }

    /// Says something and waits for the answer.
    pub async fn ask(&mut self, first: &str, headers: &[(&str, &str)], body: &[u8]) -> io::Result<Answer> {
        self.say(first, headers, body).await?;
        let answer = timeout(ANSWERED, self.hear()).await.map_err(|_| ErrorKind::TimedOut)??;
        let status = answer.first[1].parse().map_err(|_| io::Error::new(ErrorKind::InvalidData, "not an answer"))?;
        Ok(Answer { status, body: answer.body })
    }

    pub async fn say(&mut self, first: &str, headers: &[(&str, &str)], body: &[u8]) -> io::Result<()> {
        let mut text = format!("{first}\r\nContent-Length: {}\r\n", body.len());
        for (name, value) in headers {
            text += &format!("{name}: {value}\r\n");
        }
        text += "\r\n";
        let bytes = [text.as_bytes(), body].concat();
        match &mut self.sealed {
            Some(sealed) => self.stream.write_all(&sealed.seal(&bytes)).await,
            None => self.stream.write_all(&bytes).await,
        }
    }

    /// The next message. Whoever stops waiting for it loses nothing.
    pub async fn hear(&mut self) -> io::Result<Message> {
        loop {
            match &mut self.sealed {
                Some(sealed) => sealed.open(&mut self.raw, &mut self.plain)?,
                None => self.plain.append(&mut self.raw),
            }
            if let Some((message, length)) = Message::read(&self.plain)? {
                self.plain.drain(..length);
                return Ok(message);
            }
            if self.stream.read_buf(&mut self.raw).await? == 0 {
                return Err(ErrorKind::UnexpectedEof.into());
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_is_sealed_comes_out_again() {
        let (one, other) = ([1; 32], [2; 32]);
        let mut here = Sealed { out: (Lock::new(&one), 0), back: (Lock::new(&other), 0) };
        let mut there = Sealed { out: (Lock::new(&other), 0), back: (Lock::new(&one), 0) };
        let told: Vec<u8> = (0..2500).map(|index| index as u8).collect();
        let mut raw = here.seal(&told);
        assert_eq!(raw.len(), 2500 + 3 * (2 + SEAL));
        // It comes in parts that end anywhere.
        let (mut late, mut plain) = (raw.split_off(1500), Vec::new());
        there.open(&mut raw, &mut plain).unwrap();
        assert_eq!(plain.len(), PIECE);
        raw.append(&mut late);
        there.open(&mut raw, &mut plain).unwrap();
        assert_eq!((plain, raw.len()), (told, 0));
        let mut broken = here.seal(b"hello");
        broken[4] ^= 1;
        assert!(there.open(&mut broken, &mut Vec::new()).is_err());
    }

    #[test]
    fn a_message_is_only_read_as_a_whole() {
        let bytes = b"RTSP/1.0 200 OK\r\nCSeq: 3\r\ncontent-length: 5\r\n\r\nhelloRTSP/1.0 404 Not Found\r\n\r\n";
        assert_eq!(Message::read(&bytes[..50]).unwrap(), None);
        let (first, length) = Message::read(bytes).unwrap().unwrap();
        assert_eq!((&first.body[..], first.header("cseq"), &first.first[1][..]), (&b"hello"[..], Some("3"), "200"));
        let (second, _) = Message::read(&bytes[length..]).unwrap().unwrap();
        assert_eq!(second.first, ["RTSP/1.0", "404", "Not Found"]);
        assert!(Message::read(b"A B C\r\nContent-Length: 99999999999\r\n\r\n").is_err());
    }
}
