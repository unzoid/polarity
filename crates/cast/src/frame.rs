//! Length-prefixed `CastMessage` protobuf codec (no build step).

pub const MAX_FRAME: usize = 64 * 1024;

#[derive(Debug, Clone, PartialEq, Default)]
pub struct CastMessage {
    pub source: String,
    pub destination: String,
    pub namespace: String,
    pub payload: String,
}

fn varint(out: &mut Vec<u8>, mut n: u64) {
    while n >= 0x80 {
        out.push((n as u8) | 0x80);
        n >>= 7;
    }
    out.push(n as u8);
}

fn text(out: &mut Vec<u8>, field: u8, s: &str) {
    out.push(field << 3 | 2);
    varint(out, s.len() as u64);
    out.extend_from_slice(s.as_bytes());
}

fn read_varint(b: &mut &[u8]) -> Result<u64, String> {
    let mut n = 0u64;
    for shift in (0..64).step_by(7) {
        let (&byte, rest) = b.split_first().ok_or("cut short")?;
        *b = rest;
        n |= u64::from(byte & 0x7f) << shift;
        if byte < 0x80 {
            return Ok(n);
        }
    }
    Err("varint too long".into())
}

impl CastMessage {
    pub fn encode(&self) -> Vec<u8> {
        let mut frame = Vec::with_capacity(self.payload.len() + 100);
        self.encode_into(&mut frame);
        frame
    }

    /// Append this message as a length-prefixed frame directly into `out` (single allocation, no memcpy).
    pub fn encode_into(&self, out: &mut Vec<u8>) {
        let start = out.len();
        out.extend_from_slice(&[0u8; 4]);
        out.extend_from_slice(&[1 << 3, 0]); // protocol_version: CASTV2_1_0
        for (field, val) in [(2, &self.source), (3, &self.destination), (4, &self.namespace)] {
            text(out, field, val);
        }
        out.extend_from_slice(&[5 << 3, 0]); // payload_type: STRING
        text(out, 6, &self.payload);
        let len = (out.len() - start - 4) as u32;
        out[start..start + 4].copy_from_slice(&len.to_be_bytes());
    }

    /// A frame's protobuf (without its length), or why it isn't one.
    pub fn decode(mut b: &[u8]) -> Result<Self, String> {
        let mut m = CastMessage::default();
        while !b.is_empty() {
            let tag = read_varint(&mut b)?;
            match (tag >> 3, tag & 7) {
                (_, 0) => {
                    read_varint(&mut b)?;
                }
                (_, w @ (1 | 5)) => {
                    let (_, rest) = b.split_at_checked(if w == 1 { 8 } else { 4 }).ok_or("cut short")?;
                    b = rest;
                }
                (field, 2) => {
                    let len = read_varint(&mut b)? as usize;
                    let (value, rest) = b.split_at_checked(len).ok_or("cut short")?;
                    b = rest;
                    let s = || String::from_utf8(value.to_vec()).map_err(|_| "not UTF-8".to_string());
                    match field {
                        2 => m.source = s()?,
                        3 => m.destination = s()?,
                        4 => m.namespace = s()?,
                        6 => m.payload = s()?,
                        _ => {}
                    }
                }
                (_, wire) => return Err(format!("wire type {wire}")),
            }
        }
        Ok(m)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_message_comes_back_as_it_went() {
        let m = CastMessage {
            source: "sender-0".into(),
            destination: "receiver-0".into(),
            namespace: "urn:x-cast:com.google.cast.tp.connection".into(),
            payload: format!(r#"{{"type":"CONNECT","x":"{}"}}"#, "é".repeat(100)),
        };
        let frame = m.encode();
        assert_eq!(u32::from_be_bytes(frame[..4].try_into().unwrap()) as usize, frame.len() - 4);
        assert_eq!(CastMessage::decode(&frame[4..]).unwrap(), m);
    }

    #[test]
    fn known_bytes_and_broken_frames() {
        let bytes =
            [0x08, 0x00, 0x12, 1, b'a', 0x1a, 1, b'b', 0x22, 1, b'n', 0x28, 0x00, 0x32, 2, b'{', b'}', 0x3a, 1, 0xff];
        let m = CastMessage::decode(&bytes).unwrap();
        assert_eq!(
            (m.source.as_str(), m.destination.as_str(), m.namespace.as_str(), m.payload.as_str()),
            ("a", "b", "n", "{}")
        );
        for bad in [&[0x32, 10, b'{'][..], &[0xff; 12][..], &[0x33][..]] {
            assert!(CastMessage::decode(bad).is_err());
        }
    }
}
