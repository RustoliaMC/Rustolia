//! Protocol 777 stream codecs. The caller supplies synchronized registry
//! mappings and the codecs for component types outside this subsystem.
use super::{CodecError, ComponentPatch, HolderSet, Identifier, ItemTemplate};
use crate::nbt::{self, Limits, Tag};
use serde_json::Value;

const MAX_LIST: usize = 65_536;
const MAX_DEPTH: u8 = 64;

pub type Result<T> = std::result::Result<T, CodecError>;

pub trait RegistryCodec {
    fn id(&self, registry: &str, key: &Identifier) -> Option<i32>;
    fn name(&self, registry: &str, id: i32) -> Option<Identifier>;
    fn tag_is_empty(&self, _registry: &str, _tag: &Identifier) -> Option<bool> {
        None
    }

    fn encode_component(&self, _key: &Identifier, _value: &Value, _out: &mut Writer) -> Result<()> {
        Err(CodecError("component payload codec unavailable"))
    }
    fn decode_component(&self, _key: &Identifier, _input: &mut Reader<'_>) -> Result<Value> {
        Err(CodecError("component payload codec unavailable"))
    }
}
impl RegistryCodec for () {
    fn id(&self, _: &str, _: &Identifier) -> Option<i32> {
        None
    }
    fn name(&self, _: &str, _: i32) -> Option<Identifier> {
        None
    }
}

impl RegistryCodec for crate::registry::RegistrySnapshot {
    fn id(&self, registry: &str, key: &Identifier) -> Option<i32> {
        i32::try_from(self.id(registry, key.as_str())?).ok()
    }
    fn name(&self, registry: &str, id: i32) -> Option<Identifier> {
        Identifier::parse(self.name(registry, u32::try_from(id).ok()?)?).ok()
    }
    fn tag_is_empty(&self, registry: &str, tag: &Identifier) -> Option<bool> {
        self.tag_ids(registry, tag.as_str())
            .ok()
            .flatten()
            .map(|values| values.is_empty())
    }
}

pub trait StreamCodec: Sized {
    fn write(&self, out: &mut Writer, registry: &dyn RegistryCodec) -> Result<()>;
    fn read(input: &mut Reader<'_>, registry: &dyn RegistryCodec) -> Result<Self>;
    fn encode(&self, registry: &dyn RegistryCodec) -> Result<Vec<u8>> {
        let mut out = Writer::default();
        self.write(&mut out, registry)?;
        Ok(out.into_bytes())
    }
    fn decode(bytes: &[u8], registry: &dyn RegistryCodec) -> Result<Self> {
        let mut input = Reader::new(bytes);
        let value = Self::read(&mut input, registry)?;
        if !input.remaining().is_empty() {
            return Err(CodecError("trailing protocol data"));
        }
        Ok(value)
    }
}

#[derive(Default)]
pub struct Writer {
    bytes: Vec<u8>,
    depth: u8,
}
impl Writer {
    pub fn into_bytes(self) -> Vec<u8> {
        self.bytes
    }
    pub fn raw(&mut self, bytes: &[u8]) {
        self.bytes.extend_from_slice(bytes);
    }
    pub fn var_int(&mut self, value: i32) {
        let mut value = value as u32;
        while value > 0x7f {
            self.bytes.push(value as u8 | 0x80);
            value >>= 7;
        }
        self.bytes.push(value as u8);
    }
    pub fn fixed_int(&mut self, value: i32) {
        self.raw(&value.to_be_bytes());
    }
    pub fn long(&mut self, value: i64) {
        self.raw(&value.to_be_bytes());
    }
    pub fn nbt(&mut self, tag: &Tag) -> Result<()> {
        self.raw(&nbt::write_network(tag).map_err(|_| CodecError("invalid network NBT"))?);
        Ok(())
    }
    pub fn string(&mut self, value: &str) -> Result<()> {
        if value.len() > 32_767 * 3 || value.encode_utf16().count() > 32_767 {
            return Err(CodecError("protocol string exceeds limit"));
        }
        self.var_int(value.len() as i32);
        self.raw(value.as_bytes());
        Ok(())
    }
    fn length(&mut self, length: usize, max: usize) -> Result<()> {
        if length > max {
            return Err(CodecError("protocol collection exceeds limit"));
        }
        self.var_int(
            i32::try_from(length).map_err(|_| CodecError("protocol collection exceeds limit"))?,
        );
        Ok(())
    }
    fn nested<T>(&mut self, operation: impl FnOnce(&mut Self) -> Result<T>) -> Result<T> {
        if self.depth >= MAX_DEPTH {
            return Err(CodecError("protocol nesting exceeds limit"));
        }
        self.depth += 1;
        let result = operation(self);
        self.depth -= 1;
        result
    }
}

pub struct Reader<'a> {
    bytes: &'a [u8],
    depth: u8,
}
impl<'a> Reader<'a> {
    pub fn new(bytes: &'a [u8]) -> Self {
        Self { bytes, depth: 0 }
    }
    pub fn remaining(&self) -> &'a [u8] {
        self.bytes
    }
    pub fn raw(&mut self, length: usize) -> Result<&'a [u8]> {
        let (head, rest) = self
            .bytes
            .split_at_checked(length)
            .ok_or(CodecError("truncated protocol payload"))?;
        self.bytes = rest;
        Ok(head)
    }
    pub fn array<const N: usize>(&mut self) -> Result<[u8; N]> {
        self.raw(N)?
            .try_into()
            .map_err(|_| CodecError("truncated protocol payload"))
    }
    pub fn var_int(&mut self) -> Result<i32> {
        let mut result = 0_u32;
        for shift in [0, 7, 14, 21, 28] {
            let [byte] = self.array()?;
            if shift == 28 && byte > 0x0f {
                return Err(CodecError("invalid VarInt"));
            }
            result |= u32::from(byte & 0x7f) << shift;
            if byte & 0x80 == 0 {
                return Ok(result as i32);
            }
        }
        Err(CodecError("invalid VarInt"))
    }
    pub fn fixed_int(&mut self) -> Result<i32> {
        Ok(i32::from_be_bytes(self.array()?))
    }
    pub fn long(&mut self) -> Result<i64> {
        Ok(i64::from_be_bytes(self.array()?))
    }
    pub fn nbt(&mut self) -> Result<Tag> {
        let (tag, length) = nbt::read_network_prefix(self.bytes, Limits::default())
            .map_err(|_| CodecError("invalid network NBT"))?;
        self.raw(length)?;
        Ok(tag)
    }
    pub fn string(&mut self) -> Result<&'a str> {
        let length = self.length(32_767 * 3)?;
        let text =
            std::str::from_utf8(self.raw(length)?).map_err(|_| CodecError("invalid UTF-8"))?;
        if text.encode_utf16().count() > 32_767 {
            return Err(CodecError("protocol string exceeds limit"));
        }
        Ok(text)
    }
    fn length(&mut self, max: usize) -> Result<usize> {
        usize::try_from(self.var_int()?)
            .ok()
            .filter(|length| *length <= max)
            .ok_or(CodecError("protocol collection exceeds limit"))
    }
    fn nested<T>(&mut self, operation: impl FnOnce(&mut Self) -> Result<T>) -> Result<T> {
        if self.depth >= MAX_DEPTH {
            return Err(CodecError("protocol nesting exceeds limit"));
        }
        self.depth += 1;
        let result = operation(self);
        self.depth -= 1;
        result
    }
}

macro_rules! record {
    ($type:ty { $($field:ident),* $(,)? }) => {
        impl StreamCodec for $type {
            fn write(&self, out: &mut Writer, registry: &dyn RegistryCodec) -> Result<()> {
                $(self.$field.write(out, registry)?;)*
                Ok(())
            }
            fn read(input: &mut Reader<'_>, registry: &dyn RegistryCodec) -> Result<Self> {
                Ok(Self { $($field: StreamCodec::read(input, registry)?),* })
            }
        }
    };
}

mod components;
mod displays;
mod recipes;

impl StreamCodec for bool {
    fn write(&self, out: &mut Writer, _: &dyn RegistryCodec) -> Result<()> {
        out.raw(&[u8::from(*self)]);
        Ok(())
    }
    fn read(input: &mut Reader<'_>, _: &dyn RegistryCodec) -> Result<Self> {
        let [value] = input.array()?;
        Ok(value != 0)
    }
}
impl StreamCodec for i32 {
    fn write(&self, out: &mut Writer, _: &dyn RegistryCodec) -> Result<()> {
        out.var_int(*self);
        Ok(())
    }
    fn read(input: &mut Reader<'_>, _: &dyn RegistryCodec) -> Result<Self> {
        input.var_int()
    }
}
impl StreamCodec for f32 {
    fn write(&self, out: &mut Writer, _: &dyn RegistryCodec) -> Result<()> {
        out.raw(&self.to_be_bytes());
        Ok(())
    }
    fn read(input: &mut Reader<'_>, _: &dyn RegistryCodec) -> Result<Self> {
        Ok(Self::from_be_bytes(input.array()?))
    }
}
impl StreamCodec for f64 {
    fn write(&self, out: &mut Writer, _: &dyn RegistryCodec) -> Result<()> {
        out.raw(&self.to_be_bytes());
        Ok(())
    }
    fn read(input: &mut Reader<'_>, _: &dyn RegistryCodec) -> Result<Self> {
        Ok(Self::from_be_bytes(input.array()?))
    }
}
impl StreamCodec for String {
    fn write(&self, out: &mut Writer, _: &dyn RegistryCodec) -> Result<()> {
        out.string(self)
    }
    fn read(input: &mut Reader<'_>, _: &dyn RegistryCodec) -> Result<Self> {
        input.string().map(str::to_owned)
    }
}
impl StreamCodec for Identifier {
    fn write(&self, out: &mut Writer, _: &dyn RegistryCodec) -> Result<()> {
        out.string(self.as_str())
    }
    fn read(input: &mut Reader<'_>, _: &dyn RegistryCodec) -> Result<Self> {
        Self::parse(input.string()?)
    }
}
impl<T: StreamCodec> StreamCodec for Option<T> {
    fn write(&self, out: &mut Writer, registry: &dyn RegistryCodec) -> Result<()> {
        self.is_some().write(out, registry)?;
        if let Some(value) = self {
            value.write(out, registry)?;
        }
        Ok(())
    }
    fn read(input: &mut Reader<'_>, registry: &dyn RegistryCodec) -> Result<Self> {
        if bool::read(input, registry)? {
            Ok(Some(T::read(input, registry)?))
        } else {
            Ok(None)
        }
    }
}
impl<T: StreamCodec> StreamCodec for Vec<T> {
    fn write(&self, out: &mut Writer, registry: &dyn RegistryCodec) -> Result<()> {
        out.length(self.len(), MAX_LIST)?;
        for value in self {
            value.write(out, registry)?;
        }
        Ok(())
    }
    fn read(input: &mut Reader<'_>, registry: &dyn RegistryCodec) -> Result<Self> {
        let count = input.length(MAX_LIST)?;
        (0..count).map(|_| T::read(input, registry)).collect()
    }
}

fn registry_id(registry: &dyn RegistryCodec, kind: &str, key: &Identifier) -> Result<i32> {
    registry
        .id(kind, key)
        .filter(|id| *id >= 0)
        .ok_or(CodecError("unknown protocol registry key"))
}
fn registry_name(registry: &dyn RegistryCodec, kind: &str, id: i32) -> Result<Identifier> {
    if id < 0 {
        return Err(CodecError("negative registry ID"));
    }
    registry
        .name(kind, id)
        .ok_or(CodecError("unknown protocol registry ID"))
}
fn key_write(
    out: &mut Writer,
    registry: &dyn RegistryCodec,
    kind: &str,
    key: &Identifier,
) -> Result<()> {
    out.var_int(registry_id(registry, kind, key)?);
    Ok(())
}
fn key_read(
    input: &mut Reader<'_>,
    registry: &dyn RegistryCodec,
    kind: &str,
) -> Result<Identifier> {
    registry_name(registry, kind, input.var_int()?)
}
fn set_write(
    set: &HolderSet,
    out: &mut Writer,
    registry: &dyn RegistryCodec,
    kind: &str,
) -> Result<()> {
    match set {
        HolderSet::Tag(tag) => {
            out.var_int(0);
            tag.write(out, registry)?;
        }
        HolderSet::Direct(items) => {
            out.length(items.len().saturating_add(1), MAX_LIST + 1)?;
            for item in items {
                key_write(out, registry, kind, item)?;
            }
        }
    }
    Ok(())
}
fn set_read(input: &mut Reader<'_>, registry: &dyn RegistryCodec, kind: &str) -> Result<HolderSet> {
    let count = input.length(MAX_LIST + 1)?;
    if count == 0 {
        return Ok(HolderSet::Tag(Identifier::read(input, registry)?));
    }
    (1..count)
        .map(|_| key_read(input, registry, kind))
        .collect::<Result<_>>()
        .map(HolderSet::Direct)
}
fn write_optional_set(
    set: Option<&HolderSet>,
    out: &mut Writer,
    registry: &dyn RegistryCodec,
    kind: &str,
) -> Result<()> {
    set.is_some().write(out, registry)?;
    if let Some(set) = set {
        set_write(set, out, registry, kind)?;
    }
    Ok(())
}
fn read_optional_set(
    input: &mut Reader<'_>,
    registry: &dyn RegistryCodec,
    kind: &str,
) -> Result<Option<HolderSet>> {
    if bool::read(input, registry)? {
        Ok(Some(set_read(input, registry, kind)?))
    } else {
        Ok(None)
    }
}

fn holder_write(
    out: &mut Writer,
    registry: &dyn RegistryCodec,
    kind: &str,
    key: &Identifier,
) -> Result<()> {
    out.var_int(
        registry_id(registry, kind, key)?
            .checked_add(1)
            .ok_or(CodecError("registry ID overflow"))?,
    );
    Ok(())
}
fn holder_read(
    input: &mut Reader<'_>,
    registry: &dyn RegistryCodec,
    kind: &str,
) -> Result<Option<Identifier>> {
    let id = input.var_int()?;
    if id == 0 {
        return Ok(None);
    }
    registry_name(
        registry,
        kind,
        id.checked_sub(1).ok_or(CodecError("invalid registry ID"))?,
    )
    .map(Some)
}

impl StreamCodec for ComponentPatch {
    fn write(&self, out: &mut Writer, registry: &dyn RegistryCodec) -> Result<()> {
        out.nested(|out| {
            let removed = self.keys().filter(|key| key.starts_with('!')).count();
            out.length(self.len() - removed, MAX_LIST)?;
            out.length(removed, MAX_LIST)?;
            for (key, value) in self.iter().filter(|(key, _)| !key.starts_with('!')) {
                let key = Identifier::parse(key)?;
                key_write(out, registry, "minecraft:data_component_type", &key)?;
                components::encode(&key, value, out, registry)?;
            }
            for key in self.keys().filter_map(|key| key.strip_prefix('!')) {
                let key = Identifier::parse(key)?;
                key_write(out, registry, "minecraft:data_component_type", &key)?;
            }
            Ok(())
        })
    }
    fn read(input: &mut Reader<'_>, registry: &dyn RegistryCodec) -> Result<Self> {
        input.nested(|input| {
            let additions = input.length(MAX_LIST)?;
            let removals = input.length(MAX_LIST)?;
            let mut patch = Self::new();
            for _ in 0..additions {
                let key = key_read(input, registry, "minecraft:data_component_type")?;
                let value = components::decode(&key, input, registry)?;
                patch.insert(key.to_string(), value);
            }
            for _ in 0..removals {
                let key = key_read(input, registry, "minecraft:data_component_type")?;
                patch.remove(key.as_str());
                patch.insert(format!("!{key}"), Value::Object(Default::default()));
            }
            Ok(patch)
        })
    }
}
impl StreamCodec for ItemTemplate {
    fn write(&self, out: &mut Writer, registry: &dyn RegistryCodec) -> Result<()> {
        key_write(out, registry, "minecraft:item", &self.id)?;
        self.count.write(out, registry)?;
        self.components.write(out, registry)
    }
    fn read(input: &mut Reader<'_>, registry: &dyn RegistryCodec) -> Result<Self> {
        Ok(Self {
            id: key_read(input, registry, "minecraft:item")?,
            count: i32::read(input, registry)?,
            components: ComponentPatch::read(input, registry)?,
        })
    }
}
