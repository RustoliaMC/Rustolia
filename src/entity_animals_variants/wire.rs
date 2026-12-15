//! Stream codecs for animal enum IDs and registry-backed variant holders.
//! Supply the active registry's numeric ID order when encoding or decoding holders.

use super::equine::Variant;
use super::sniffer::State;
use super::variant::{ModelAndTexture, RegistryEntry, ResourceTexture};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DecodeError {
    Truncated,
    VarIntTooLong,
    InvalidLength,
    InvalidIdentifier,
    UnknownRegistryId,
}

pub fn write_var_int(value: i32, output: &mut Vec<u8>) {
    let mut bits = value as u32;
    while bits & !0x7f != 0 {
        output.push((bits as u8 & 0x7f) | 0x80);
        bits >>= 7;
    }
    output.push(bits as u8);
}

pub fn read_var_int(input: &mut &[u8]) -> Result<i32, DecodeError> {
    let mut bits = 0u32;
    for shift in (0..32).step_by(7) {
        let (&byte, rest) = input.split_first().ok_or(DecodeError::Truncated)?;
        *input = rest;
        bits |= u32::from(byte & 0x7f) << shift;
        if byte & 0x80 == 0 {
            return Ok(bits as i32);
        }
    }
    Err(DecodeError::VarIntTooLong)
}

pub fn write_horse_variant(variant: Variant, output: &mut Vec<u8>) {
    write_var_int(i32::from(variant.id()), output);
}

pub fn read_horse_variant(input: &mut &[u8]) -> Result<Variant, DecodeError> {
    read_var_int(input).map(Variant::by_id)
}

pub fn write_sniffer_state(state: State, output: &mut Vec<u8>) {
    write_var_int(i32::from(state.id()), output);
}

pub fn read_sniffer_state(input: &mut &[u8]) -> Result<State, DecodeError> {
    read_var_int(input).map(State::by_id)
}

pub fn write_holder<T>(
    id: &str,
    registry: &[RegistryEntry<T>],
    output: &mut Vec<u8>,
) -> Result<(), DecodeError> {
    let index = registry
        .iter()
        .position(|entry| entry.id == id)
        .and_then(|index| i32::try_from(index).ok())
        .ok_or(DecodeError::UnknownRegistryId)?;
    write_var_int(index, output);
    Ok(())
}

pub fn read_holder<'a, T>(
    registry: &'a [RegistryEntry<T>],
    input: &mut &[u8],
) -> Result<&'a RegistryEntry<T>, DecodeError> {
    let index =
        usize::try_from(read_var_int(input)?).map_err(|_| DecodeError::UnknownRegistryId)?;
    registry.get(index).ok_or(DecodeError::UnknownRegistryId)
}

const MAX_IDENTIFIER_BYTES: usize = 32_767;

fn normalize_identifier(id: &str) -> Result<String, DecodeError> {
    let (namespace, path) = id.split_once(':').unwrap_or(("minecraft", id));
    let namespace = if namespace.is_empty() {
        "minecraft"
    } else {
        namespace
    };
    let common =
        |ch: u8| ch.is_ascii_lowercase() || ch.is_ascii_digit() || matches!(ch, b'_' | b'-' | b'.');
    if !namespace.bytes().all(common) || !path.bytes().all(|ch| common(ch) || ch == b'/') {
        return Err(DecodeError::InvalidIdentifier);
    }
    Ok(format!("{namespace}:{path}"))
}

fn read_identifier(input: &mut &[u8]) -> Result<String, DecodeError> {
    let length = usize::try_from(read_var_int(input)?).map_err(|_| DecodeError::InvalidLength)?;
    if length > MAX_IDENTIFIER_BYTES * 3 {
        return Err(DecodeError::InvalidLength);
    }
    let (bytes, rest) = input
        .split_at_checked(length)
        .ok_or(DecodeError::Truncated)?;
    *input = rest;
    let id = std::str::from_utf8(bytes).map_err(|_| DecodeError::InvalidIdentifier)?;
    if id.encode_utf16().count() > MAX_IDENTIFIER_BYTES {
        return Err(DecodeError::InvalidLength);
    }
    normalize_identifier(id)
}

pub fn write_model_and_texture<T, I: AsRef<str>>(
    value: &ModelAndTexture<T, I>,
    output: &mut Vec<u8>,
    write_model: impl FnOnce(&T, &mut Vec<u8>),
) -> Result<(), DecodeError> {
    let id = normalize_identifier(value.asset.0.as_ref())?;
    if id.len() > MAX_IDENTIFIER_BYTES {
        return Err(DecodeError::InvalidLength);
    }
    write_model(&value.model, output);
    write_var_int(id.len() as i32, output);
    output.extend_from_slice(id.as_bytes());
    Ok(())
}

pub fn read_model_and_texture<T>(
    input: &mut &[u8],
    read_model: impl FnOnce(&mut &[u8]) -> Result<T, DecodeError>,
) -> Result<ModelAndTexture<T, String>, DecodeError> {
    let model = read_model(input)?;
    let asset = ResourceTexture(read_identifier(input)?);
    Ok(ModelAndTexture { model, asset })
}
