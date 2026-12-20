use super::Error;
use std::borrow::Borrow;
use std::fmt;
use std::sync::Arc;

/// Java string contents, retaining isolated surrogates and embedded NUL.
#[derive(Clone, Default, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct NbtString(Arc<[u16]>);

impl NbtString {
    pub fn from_utf16(units: &[u16]) -> Self {
        Self(units.into())
    }

    pub fn as_utf16(&self) -> &[u16] {
        &self.0
    }

    pub fn to_string_lossy(&self) -> String {
        String::from_utf16_lossy(&self.0)
    }

    // Match DataInputStream.readUTF, including acceptance of literal zero
    // and non-minimal two- or three-byte sequences. Four-byte UTF-8 is invalid.
    pub(super) fn decode(bytes: &[u8], start: usize) -> Result<Self, Error> {
        // Short ASCII keys and identifiers need just the final Arc allocation.
        // A literal zero decodes to U+0000 under DataInputStream.readUTF too.
        if bytes.len() <= 64 && bytes.is_ascii() {
            let mut units = [0u16; 64];
            for (unit, &b) in units.iter_mut().zip(bytes) {
                *unit = u16::from(b);
            }
            return Ok(Self::from_utf16(&units[..bytes.len()]));
        }
        let mut units = Vec::with_capacity(bytes.len());
        let mut i = 0;
        while i < bytes.len() {
            let lead = bytes[i] as u16;
            let (mut unit, extra) = match lead {
                0..=0x7f => (lead, 0),
                0xc0..=0xdf => (lead & 0x1f, 1),
                0xe0..=0xef => (lead & 0x0f, 2),
                _ => return Err(Error::MalformedUtf { offset: start + i }),
            };
            i += 1;
            for _ in 0..extra {
                let Some(byte @ 0x80..=0xbf) = bytes.get(i).copied() else {
                    return Err(Error::MalformedUtf { offset: start + i });
                };
                unit = (unit << 6) | (byte & 0x3f) as u16;
                i += 1;
            }
            units.push(unit);
        }
        Ok(Self(units.into()))
    }

    pub(super) fn write(&self, out: &mut Vec<u8>, fallback: bool) -> Result<(), Error> {
        let prefix = out.len();
        out.extend_from_slice(&[0, 0]);
        let start = out.len();
        for &unit in self.as_utf16() {
            match unit {
                1..=0x7f => out.push(unit as u8),
                0..=0x7ff => {
                    out.extend_from_slice(&[0xc0 | (unit >> 6) as u8, 0x80 | (unit & 0x3f) as u8])
                }
                _ => out.extend_from_slice(&[
                    0xe0 | (unit >> 12) as u8,
                    0x80 | ((unit >> 6) & 0x3f) as u8,
                    0x80 | (unit & 0x3f) as u8,
                ]),
            }
            if out.len() - start > u16::MAX as usize {
                if fallback {
                    out.truncate(start);
                    return Ok(());
                }
                return Err(Error::StringTooLong);
            }
        }
        let length = (out.len() - start) as u16;
        out[prefix..start].copy_from_slice(&length.to_be_bytes());
        Ok(())
    }
}

impl From<&str> for NbtString {
    fn from(value: &str) -> Self {
        Self(value.encode_utf16().collect())
    }
}

impl From<String> for NbtString {
    fn from(value: String) -> Self {
        value.as_str().into()
    }
}

impl Borrow<[u16]> for NbtString {
    fn borrow(&self) -> &[u16] {
        self.as_utf16()
    }
}

impl PartialEq<&str> for NbtString {
    #[inline]
    fn eq(&self, other: &&str) -> bool {
        // Most comparisons are against literal ASCII keys and block names.
        if other.is_ascii() {
            return self.0.len() == other.len()
                && self.0.iter().copied().eq(other.bytes().map(u16::from));
        }
        self.0.iter().copied().eq(other.encode_utf16())
    }
}

impl fmt::Debug for NbtString {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("\"")?;
        for unit in char::decode_utf16(self.0.iter().copied()) {
            match unit {
                Ok(c) => write!(f, "{}", c.escape_debug())?,
                Err(e) => write!(f, "\\u{:04x}", e.unpaired_surrogate())?,
            }
        }
        f.write_str("\"")
    }
}
