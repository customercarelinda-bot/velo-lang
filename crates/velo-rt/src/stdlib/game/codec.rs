//! Bounded little-endian wire format for specialized std.game.net messages.
//! Each generated codec runs synchronously, without callbacks. One reusable
//! scratch buffer per thread, no pointers in packets and no native struct casts.
use super::*;
use base64::{Engine, engine::general_purpose::STANDARD_NO_PAD as B64};
const LIMIT: usize = 1024 * 1024;
#[derive(Default)]
struct Codec {
    bytes: Vec<u8>,
    offset: usize,
    bad: bool,
}
thread_local! {static CODEC:RefCell<Codec>=RefCell::new(Codec::default());}
impl Codec {
    fn reset(&mut self) {
        self.bytes.clear();
        self.offset = 0;
        self.bad = false;
    }
    fn put(&mut self, bytes: &[u8]) {
        if !self.bad && bytes.len() <= LIMIT - self.bytes.len() {
            self.bytes.extend_from_slice(bytes);
        } else {
            self.bad = true;
        }
    }
    fn take(&mut self, n: usize) -> &[u8] {
        if self.bad || n > self.bytes.len() - self.offset {
            self.bad = true;
            return &[];
        }
        self.offset += n;
        &self.bytes[self.offset - n..self.offset]
    }
    fn read<const N: usize>(&mut self) -> [u8; N] {
        self.take(N).try_into().unwrap_or([0; N])
    }
    fn encode(&mut self, v: i64, k: i64) -> Result<i64, RtError> {
        match k {
            -2 => {
                self.reset();
                self.put(&v.to_le_bytes());
            }
            -3 => {
                return string(if self.bad {
                    String::new()
                } else {
                    B64.encode(&self.bytes)
                });
            }
            1..=3 => self.put(&v.to_le_bytes()),
            4 => self.put(&[v as u8]),
            6 => {
                let text = text(v)?;
                let data = text.as_bytes();
                self.put(&(data.len() as u32).to_le_bytes());
                self.put(data);
            }
            _ => self.put(&(v as u32).to_le_bytes()),
        }
        Ok(0)
    }
    fn decode(&mut self, v: i64, k: i64) -> Result<i64, RtError> {
        let value = match k {
            -1 => {
                self.reset();
                let raw = text(v)?;
                self.bad = raw.len() > LIMIT || B64.decode_vec(raw, &mut self.bytes).is_err();
                0
            }
            -2 => {
                if i64::from_le_bytes(self.read()) != v {
                    self.bad = true;
                }
                0
            }
            -3 => (!self.bad && self.offset == self.bytes.len()) as i64,
            1..=3 => i64::from_le_bytes(self.read()),
            4 => {
                let b = self.read::<1>()[0];
                if b > 1 {
                    self.bad = true;
                }
                i64::from(b == 1)
            }
            5 => {
                let c = u32::from_le_bytes(self.read());
                if char::from_u32(c).is_none() {
                    self.bad = true;
                    0
                } else {
                    c as i64
                }
            }
            6 => {
                let n = u32::from_le_bytes(self.read()) as usize;
                if let Ok(s) = std::str::from_utf8(self.take(n)) {
                    return string(s);
                }
                self.bad = true;
                return string("");
            }
            _ => {
                let tag = u32::from_le_bytes(self.read()) as i64;
                if tag >= k - 8 {
                    self.bad = true;
                    0
                } else {
                    tag
                }
            }
        };
        Ok(value)
    }
}
std_exports! {
    fn velo_game_net_encode(value,kind){CODEC.with(|c|c.borrow_mut().encode(value,kind))}
    fn velo_game_net_decode(value,kind){CODEC.with(|c|c.borrow_mut().decode(value,kind))}
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn malformed_fields_never_escape_as_tags_chars_or_pointers() {
        for (kind, bytes) in [
            (10, vec![2, 0, 0, 0]),
            (4, vec![2]),
            (5, vec![0, 216, 0, 0]),
            (1, vec![1]),
            (6, vec![255; 4]),
            (6, vec![1, 0, 0, 0, 255]),
        ] {
            let mut c = Codec {
                bytes,
                ..Default::default()
            };
            let x = c.decode(0, kind).unwrap();
            if kind == 6 {
                assert_eq!(text(x).unwrap(), "");
                release(x);
            } else {
                assert_eq!(x, 0);
            }
            assert_eq!(c.decode(0, -3).unwrap(), 0);
        }
    }
    #[test]
    fn bound_and_reset_scratch_between_packets() {
        let mut c = Codec::default();
        c.put(&vec![0; LIMIT + 1]);
        assert!(c.bad && c.bytes.is_empty());
        c.encode(42, -2).unwrap();
        let data = c.encode(0, -3).unwrap();
        c.decode(data, -1).unwrap();
        release(data);
        c.decode(42, -2).unwrap();
        assert_eq!(c.decode(0, -3).unwrap(), 1);
    }
}
