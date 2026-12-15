use super::{NetworkError, PacketReader, PacketWriter, Result};

pub struct Utf8String;

impl Utf8String {
    pub const DEFAULT_MAX_LENGTH: usize = 32767;

    pub const fn max_encoded_utf_length(max_utf16_units: usize) -> usize {
        max_utf16_units.saturating_mul(3)
    }

    pub fn read(input: &mut PacketReader<'_>, max: usize) -> Result<String> {
        let length = input.read_count("encoded UTF-8", Self::max_encoded_utf_length(max))?;
        let bytes = input.read_bytes(length)?;
        let decoded = Self::decode_java_utf8(bytes);
        NetworkError::check_limit("UTF-16", decoded.encode_utf16().count(), max)?;
        Ok(decoded)
    }

    fn decode_java_utf8(mut bytes: &[u8]) -> String {
        let mut result = String::new();
        loop {
            match std::str::from_utf8(bytes) {
                Ok(tail) => {
                    result.push_str(tail);
                    return result;
                }
                Err(error) => {
                    let (valid, invalid) = bytes.split_at(error.valid_up_to());
                    if let Ok(text) = std::str::from_utf8(valid) {
                        result.push_str(text);
                    }
                    result.push('\u{fffd}');
                    let mut bad_length = error.error_len().unwrap_or(invalid.len());
                    // Java treats the UTF-8 spelling of a surrogate as one malformed sequence.
                    if let [0xed, 0xa0..=0xbf, tail @ ..] = invalid {
                        bad_length = if matches!(tail.first(), Some(0x80..=0xbf)) {
                            3
                        } else {
                            2
                        };
                    }
                    bytes = &invalid[bad_length..];
                }
            }
        }
    }

    pub fn write(output: &mut PacketWriter<'_>, value: &str, max: usize) -> Result<()> {
        NetworkError::check_limit("UTF-16", value.encode_utf16().count(), max)?;
        output.write_byte_array(value.as_bytes(), Self::max_encoded_utf_length(max))
    }

    /// Supports Java CharSequence values with unpaired surrogate code units.
    pub fn write_utf16(output: &mut PacketWriter<'_>, value: &[u16], max: usize) -> Result<()> {
        NetworkError::check_limit("UTF-16", value.len(), max)?;
        let mut encoded = Vec::new();
        let mut units = value.iter().copied();
        while let Some(unit) = units.next() {
            let scalar = match unit {
                0xd800..=0xdbff => match units.next() {
                    Some(low @ 0xdc00..=0xdfff) => {
                        0x10000 + ((u32::from(unit) - 0xd800) << 10) + u32::from(low) - 0xdc00
                    }
                    next => {
                        encoded.push(b'?');
                        if let Some(next) = next {
                            // Netty writes this second code unit as a raw byte.
                            encoded.push(if (0xd800..=0xdbff).contains(&next) {
                                b'?'
                            } else {
                                next as u8
                            });
                        }
                        continue;
                    }
                },
                _ => u32::from(unit),
            };
            let mut buffer = [0; 4];
            encoded.extend_from_slice(
                char::from_u32(scalar)
                    .unwrap_or('?')
                    .encode_utf8(&mut buffer)
                    .as_bytes(),
            );
        }
        output.write_byte_array(&encoded, Self::max_encoded_utf_length(max))
    }
}
