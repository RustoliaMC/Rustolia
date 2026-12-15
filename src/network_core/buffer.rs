use super::{NetworkError, Result, Utf8String};
use crate::{nbt, registry::RegistrySnapshot};
use std::fmt;

#[derive(Clone, Debug, Eq, Hash, Ord, PartialEq, PartialOrd)]
pub struct Identifier(String);

impl Identifier {
    pub fn parse(value: &str) -> Result<Self> {
        let (namespace, path) = match value.split_once(':') {
            Some(("", path)) => ("minecraft", path),
            Some(parts) => parts,
            None => ("minecraft", value),
        };
        let valid =
            |byte: u8| byte.is_ascii_lowercase() || byte.is_ascii_digit() || b"_.-".contains(&byte);
        if namespace == ".."
            || !namespace.bytes().all(valid)
            || !path.bytes().all(|byte| valid(byte) || byte == b'/')
        {
            return Err(NetworkError::InvalidIdentifier(value.into()));
        }
        let length = namespace.len().saturating_add(path.len()).saturating_add(1);
        NetworkError::check_limit("identifier", length, u16::MAX as usize / 3)?;
        Ok(Self(format!("{namespace}:{path}")))
    }

    pub(crate) fn from_static(value: &'static str) -> Self {
        Self(value.into())
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl fmt::Display for Identifier {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

pub trait RegistryLookup: Send + Sync {
    fn name(&self, registry: &str, id: u32) -> Option<&str>;
    fn id(&self, registry: &str, name: &str) -> Option<u32>;
}

impl RegistryLookup for RegistrySnapshot {
    fn name(&self, registry: &str, id: u32) -> Option<&str> {
        self.name(registry, id)
    }

    fn id(&self, registry: &str, name: &str) -> Option<u32> {
        self.id(registry, name)
    }
}

/// Decorates packet readers and writers with the same registry context.
#[derive(Clone, Copy)]
pub struct RegistryFriendlyByteBuf<'a> {
    registry_access: &'a dyn RegistryLookup,
}

impl<'a> RegistryFriendlyByteBuf<'a> {
    pub fn decorator(registry_access: &'a dyn RegistryLookup) -> Self {
        Self { registry_access }
    }

    pub fn registry_access(self) -> &'a dyn RegistryLookup {
        self.registry_access
    }

    pub fn reader(self, data: &'a [u8]) -> PacketReader<'a> {
        PacketReader {
            data,
            registry: Some(self.registry_access),
            codec_depth: None,
        }
    }

    pub fn writer(self, data: &'a mut Vec<u8>) -> PacketWriter<'a> {
        PacketWriter {
            data,
            registry: Some(self.registry_access),
        }
    }
}

pub struct PacketReader<'a> {
    data: &'a [u8],
    registry: Option<&'a dyn RegistryLookup>,
    codec_depth: Option<u8>,
}

pub struct PacketWriter<'a> {
    data: &'a mut Vec<u8>,
    registry: Option<&'a dyn RegistryLookup>,
}

macro_rules! fixed_width {
    ($(($ty:ty, $read:ident, $write:ident)),* $(,)?) => {
        impl PacketReader<'_> {
            $(pub fn $read(&mut self) -> Result<$ty> {
                Ok(<$ty>::from_be_bytes(self.read_array()?))
            })*
        }

        impl PacketWriter<'_> {
            $(pub fn $write(&mut self, value: $ty) {
                self.write_bytes(&value.to_be_bytes());
            })*
        }
    };
}

fixed_width! {
    (i8, read_i8, write_i8), (u8, read_u8, write_u8),
    (i16, read_i16, write_i16), (u16, read_u16, write_u16),
    (i32, read_i32, write_i32), (u32, read_u32, write_u32),
    (i64, read_i64, write_i64), (u64, read_u64, write_u64),
    (f32, read_f32, write_f32), (f64, read_f64, write_f64),
}

impl<'a> PacketReader<'a> {
    pub fn new(data: &'a [u8]) -> Self {
        Self {
            data,
            registry: None,
            codec_depth: None,
        }
    }

    pub fn remaining(&self) -> usize {
        self.data.len()
    }

    pub fn unread_bytes(&self) -> &'a [u8] {
        self.data
    }

    pub fn registry_access(&self) -> Result<&'a dyn RegistryLookup> {
        self.registry.ok_or(NetworkError::MissingRegistryContext)
    }

    pub fn read_bytes(&mut self, size: usize) -> Result<&'a [u8]> {
        let (bytes, rest) = self
            .data
            .split_at_checked(size)
            .ok_or(NetworkError::Truncated {
                needed: size,
                remaining: self.remaining(),
            })?;
        self.data = rest;
        Ok(bytes)
    }

    pub fn read_array<const N: usize>(&mut self) -> Result<[u8; N]> {
        let mut bytes = [0; N];
        bytes.copy_from_slice(self.read_bytes(N)?);
        Ok(bytes)
    }

    pub fn read_remaining(&mut self, max: usize) -> Result<&'a [u8]> {
        NetworkError::check_limit("payload", self.remaining(), max)?;
        self.read_bytes(self.remaining())
    }

    pub fn child(&mut self, size: usize) -> Result<Self> {
        Ok(Self {
            data: self.read_bytes(size)?,
            registry: self.registry,
            codec_depth: self.codec_depth,
        })
    }

    pub fn track_codec_depth<T>(&mut self, read: impl FnOnce(&mut Self) -> Result<T>) -> Result<T> {
        self.codec_depth.get_or_insert(0);
        let result = read(self);
        self.codec_depth = None;
        result
    }

    pub fn increase_codec_depth(&mut self) -> Result<()> {
        if let Some(depth) = &mut self.codec_depth {
            *depth = depth.saturating_add(1);
            NetworkError::check_limit("codec depth", usize::from(*depth), 64)?;
        }
        Ok(())
    }

    pub fn read_bool(&mut self) -> Result<bool> {
        Ok(self.read_u8()? != 0)
    }

    fn read_var_number<const BYTES: usize>(&mut self) -> Result<u64> {
        let mut value = 0;
        for index in 0..BYTES {
            let byte = self.read_u8()?;
            value |= u64::from(byte & 127) << (7 * index);
            if byte & 128 == 0 {
                return Ok(value);
            }
        }
        // Canvas checks the byte count after fetching the next byte.
        self.read_u8()?;
        Err(NetworkError::VarIntTooLong)
    }

    pub fn read_var_i32(&mut self) -> Result<i32> {
        Ok(self.read_var_number::<5>()? as i32)
    }

    pub fn read_var_i64(&mut self) -> Result<i64> {
        Ok(self.read_var_number::<10>()? as i64)
    }

    pub fn read_count(&mut self, field: &'static str, max: usize) -> Result<usize> {
        let length = self.read_var_i32()?;
        let length = usize::try_from(length).map_err(|_| NetworkError::NegativeLength(length))?;
        NetworkError::check_limit(field, length, max)?;
        Ok(length)
    }

    pub fn read_byte_array(&mut self, max: usize) -> Result<&'a [u8]> {
        let size = self.read_count("byte array", max)?;
        self.read_bytes(size)
    }

    pub fn read_utf(&mut self, max: usize) -> Result<String> {
        Utf8String::read(self, max)
    }

    pub fn read_identifier(&mut self) -> Result<Identifier> {
        Identifier::parse(&self.read_utf(Utf8String::DEFAULT_MAX_LENGTH)?)
    }

    pub fn read_nullable<T>(
        &mut self,
        read: impl FnOnce(&mut Self) -> Result<T>,
    ) -> Result<Option<T>> {
        if self.read_bool()? {
            read(self).map(Some)
        } else {
            Ok(None)
        }
    }

    pub fn read_nbt(&mut self, mut limits: nbt::Limits) -> Result<nbt::Tag> {
        if let Some(depth) = self.codec_depth {
            limits.max_depth = limits.max_depth.saturating_sub(usize::from(depth) * 3);
        }
        let (tag, used) =
            nbt::read_network_prefix(self.data, limits).map_err(std::io::Error::other)?;
        self.read_bytes(used)?;
        Ok(tag)
    }

    pub fn read_registry_entry(&mut self, registry: &'static str) -> Result<Identifier> {
        let id = self.read_var_i32()?;
        let lookup = self.registry_access()?;
        u32::try_from(id)
            .ok()
            .and_then(|id| lookup.name(registry, id))
            .ok_or(NetworkError::UnknownRegistryId { registry, id })
            .and_then(Identifier::parse)
    }
}

impl<'a> PacketWriter<'a> {
    pub fn new(data: &'a mut Vec<u8>) -> Self {
        Self {
            data,
            registry: None,
        }
    }

    pub fn registry_access(&self) -> Result<&'a dyn RegistryLookup> {
        self.registry.ok_or(NetworkError::MissingRegistryContext)
    }

    pub fn write_bytes(&mut self, value: &[u8]) {
        self.data.extend_from_slice(value);
    }

    pub fn write_bool(&mut self, value: bool) {
        self.write_u8(u8::from(value));
    }

    fn write_var_number(&mut self, mut value: u64) {
        while value >= 128 {
            self.write_u8(value as u8 | 128);
            value >>= 7;
        }
        self.write_u8(value as u8);
    }

    pub fn write_var_i32(&mut self, value: i32) {
        self.write_var_number(u64::from(value as u32));
    }

    pub fn write_var_i64(&mut self, value: i64) {
        self.write_var_number(value as u64);
    }

    pub fn write_count(&mut self, field: &'static str, value: usize, max: usize) -> Result<()> {
        NetworkError::check_limit(field, value, max.min(i32::MAX as usize))?;
        self.write_var_i32(value as i32);
        Ok(())
    }

    pub fn write_byte_array(&mut self, value: &[u8], max: usize) -> Result<()> {
        self.write_count("byte array", value.len(), max)?;
        self.write_bytes(value);
        Ok(())
    }

    pub fn write_utf(&mut self, value: &str, max: usize) -> Result<()> {
        Utf8String::write(self, value, max)
    }

    pub fn write_identifier(&mut self, id: &Identifier) -> Result<()> {
        self.write_utf(id.as_str(), Utf8String::DEFAULT_MAX_LENGTH)
    }

    pub fn write_nullable<T>(
        &mut self,
        value: Option<&T>,
        write: impl FnOnce(&mut Self, &T) -> Result<()>,
    ) -> Result<()> {
        self.write_bool(value.is_some());
        if let Some(value) = value {
            write(self, value)?;
        }
        Ok(())
    }

    pub fn write_nbt(&mut self, tag: &nbt::Tag) -> Result<()> {
        self.write_bytes(&nbt::write_network(tag).map_err(std::io::Error::other)?);
        Ok(())
    }

    pub fn write_registry_entry(
        &mut self,
        registry: &'static str,
        entry: &Identifier,
    ) -> Result<()> {
        let id = self
            .registry_access()?
            .id(registry, entry.as_str())
            .and_then(|id| i32::try_from(id).ok())
            .ok_or_else(|| NetworkError::UnknownRegistryEntry {
                registry,
                entry: entry.clone(),
            })?;
        self.write_var_i32(id);
        Ok(())
    }
}
