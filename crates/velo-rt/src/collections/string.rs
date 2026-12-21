use super::{ErrorKind, RtError, allocation, bounds, overflow};
use std::borrow::Borrow;
use std::cmp::Ordering;
use std::fmt;
use std::hash::{Hash, Hasher};
use std::ops::Deref;

const SHORT: usize = 24;

/// Only constructors and concatenation can modify the initialized prefix.
/// A borrowed short string never needs a second allocation for its bytes.
#[derive(Debug)]
enum Storage {
    Inline { len: u8, bytes: [u8; SHORT] },
    Heap(String),
}
pub struct VeloStr(Storage);

impl VeloStr {
    pub const fn new() -> Self {
        Self(Storage::Inline {
            len: 0,
            bytes: [0; SHORT],
        })
    }

    #[inline]
    pub fn try_from_str(s: &str) -> Result<Self, RtError> {
        Self::from_parts(s, "")
    }

    pub fn from_utf8(data: &[u8]) -> Result<Self, RtError> {
        let s = std::str::from_utf8(data)
            .map_err(|_| RtError::new(ErrorKind::Utf8, "字符串含有无效的 UTF-8 字节"))?;
        Self::try_from_str(s)
    }

    #[inline]
    pub fn as_str(&self) -> &str {
        match &self.0 {
            Storage::Inline { len, bytes } => {
                // SAFETY: the inline prefix consists of complete &str copies.
                unsafe { std::str::from_utf8_unchecked(&bytes[..*len as usize]) }
            }
            Storage::Heap(text) => text,
        }
    }

    pub fn into_string(self) -> String {
        match self.0 {
            Storage::Heap(s) => s,
            Storage::Inline { .. } => self.as_str().to_owned(),
        }
    }

    pub fn slice(&self, start: usize, end: usize) -> Result<Self, RtError> {
        Self::try_from_str(self.as_str().get(start..end).ok_or_else(bounds)?)
    }

    pub fn try_concat(&self, other: &str) -> Result<Self, RtError> {
        Self::from_parts(self, other)
    }

    #[inline]
    fn from_parts(left: &str, right: &str) -> Result<Self, RtError> {
        let n = left.len().checked_add(right.len()).ok_or_else(overflow)?;
        if n <= SHORT {
            let mut bytes = [0; SHORT];
            bytes[..left.len()].copy_from_slice(left.as_bytes());
            bytes[left.len()..n].copy_from_slice(right.as_bytes());
            return Ok(Self(Storage::Inline {
                len: n as u8,
                bytes,
            }));
        }
        let mut text = String::new();
        text.try_reserve_exact(n).map_err(allocation)?;
        text.push_str(left);
        text.push_str(right);
        Ok(Self(Storage::Heap(text)))
    }

    pub fn concat(&self, other: &str) -> Self {
        self.try_concat(other).expect("VeloStr concatenation")
    }

    #[inline]
    pub fn try_push_str(&mut self, text: &str) -> Result<(), RtError> {
        match &mut self.0 {
            Storage::Inline { len, bytes } if text.len() <= SHORT - *len as usize => {
                let end = *len as usize + text.len();
                bytes[*len as usize..end].copy_from_slice(text.as_bytes());
                *len = end as u8;
            }
            Storage::Inline { .. } => *self = self.try_concat(text)?,
            Storage::Heap(s) => {
                s.try_reserve(text.len()).map_err(allocation)?;
                s.push_str(text);
            }
        }
        Ok(())
    }

    pub fn push_str(&mut self, text: &str) {
        self.try_push_str(text).expect("VeloStr growth");
    }
    pub fn is_inline(&self) -> bool {
        matches!(self.0, Storage::Inline { .. })
    }
}

impl Default for VeloStr {
    fn default() -> Self {
        Self::new()
    }
}
impl From<String> for VeloStr {
    fn from(s: String) -> Self {
        // Adopt existing storage without a copy and preserve reserved space.
        if s.capacity() == 0 {
            Self::new()
        } else {
            Self(Storage::Heap(s))
        }
    }
}
impl From<&str> for VeloStr {
    #[inline]
    fn from(s: &str) -> Self {
        Self::try_from_str(s).expect("VeloStr allocation")
    }
}
impl Clone for VeloStr {
    fn clone(&self) -> Self {
        Self::from(self.as_str())
    }
}
impl Deref for VeloStr {
    type Target = str;
    fn deref(&self) -> &str {
        self.as_str()
    }
}
impl Borrow<str> for VeloStr {
    fn borrow(&self) -> &str {
        self.as_str()
    }
}
impl PartialEq for VeloStr {
    fn eq(&self, other: &Self) -> bool {
        self.as_str() == other.as_str()
    }
}
impl Eq for VeloStr {}
impl PartialOrd for VeloStr {
    fn partial_cmp(&self, other: &Self) -> Option<Ordering> {
        Some(self.cmp(other))
    }
}
impl Ord for VeloStr {
    fn cmp(&self, other: &Self) -> Ordering {
        self.as_str().cmp(other.as_str())
    }
}
impl Hash for VeloStr {
    fn hash<H: Hasher>(&self, state: &mut H) {
        self.as_str().hash(state);
    }
}
impl fmt::Display for VeloStr {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        fmt::Display::fmt(self.as_str(), f)
    }
}
impl fmt::Debug for VeloStr {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_tuple("VeloStr").field(&self.as_str()).finish()
    }
}
