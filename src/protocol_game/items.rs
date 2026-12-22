mod component_layout;

use std::io;

use crate::components::BUILTIN_TYPES;

use super::wire::{MAX_PACKET_BODY, invalid, read_id, write_id};
use super::{PacketReader, PacketWriter, WireCodec};
pub(crate) use component_layout::adventure_state_matches;
use component_layout::read_value;

/// Optional registry-aware checks for item packets.
pub trait CreativeStackValidator {
    fn validate_creative_stack(&self, stack: &StackData) -> io::Result<()>;
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ItemComponents {
    pub added: Vec<ItemComponent>,
    pub removed: Vec<u32>,
}

/// Encoded component payload without a type ID or length prefix.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ItemComponent {
    pub type_id: u32,
    pub payload: Vec<u8>,
}

fn component_key(id: u32) -> io::Result<&'static str> {
    BUILTIN_TYPES
        .get(id as usize)
        .map(|component| component.id)
        .ok_or_else(|| invalid("unknown data component type"))
}

/// Take one bare Protocol 777 component after checking its stream layout.
pub(crate) fn read_component_payload<'a>(
    data: &mut &'a [u8],
    key: &str,
    depth: usize,
    registry: Option<&crate::registry::RegistrySnapshot>,
) -> io::Result<&'a [u8]> {
    let mut input = PacketReader::new(data, None)?;
    component_layout::read_registered_value(&mut input, key, depth, registry)?;
    let (payload, rest) = data.split_at(data.len() - input.remaining());
    *data = rest;
    Ok(payload)
}

impl ItemComponents {
    fn read(input: &mut PacketReader<'_, '_>, delimited: bool) -> io::Result<Self> {
        let (added_count, removed_count) = read_patch_counts(input)?;
        let mut added = Vec::with_capacity(added_count);
        let mut removed = Vec::with_capacity(removed_count);
        let mut seen = [false; crate::components::BUILTIN_TYPES.len()];
        for _ in 0..added_count {
            let id = read_component_id(input, &mut seen)?;
            let key = component_key(id)?;
            let payload = if delimited {
                let size = input.length(MAX_PACKET_BODY, 1)?;
                let bytes = input.take(size)?;
                let mut component_input = PacketReader::new(bytes, input.creative_validator)?;
                read_value(&mut component_input, key, 0)?;
                component_input.finish()?;
                bytes.to_vec()
            } else {
                let start = input.input;
                read_value(input, key, 0)?;
                start[..start.len() - input.remaining()].to_vec()
            };
            added.push(ItemComponent {
                type_id: id,
                payload,
            });
        }
        for _ in 0..removed_count {
            removed.push(read_component_id(input, &mut seen)?);
        }
        Ok(Self { added, removed })
    }

    fn write(&self, output: &mut PacketWriter, delimited: bool) -> io::Result<()> {
        let count = BUILTIN_TYPES.len();
        if self.added.len().saturating_add(self.removed.len()) > count {
            return Err(invalid("too many data component patch entries"));
        }
        output.length(self.added.len(), count)?;
        output.length(self.removed.len(), count)?;
        let mut seen = [false; crate::components::BUILTIN_TYPES.len()];
        for component in &self.added {
            let key = component_key(component.type_id)?;
            mark_component_id(component.type_id, &mut seen)?;
            let mut component_input = PacketReader::new(&component.payload, None)?;
            read_value(&mut component_input, key, 0)?;
            component_input.finish()?;
            write_id(component.type_id, output)?;
            if delimited {
                output.length(component.payload.len(), MAX_PACKET_BODY)?;
            }
            output.put(&component.payload)?;
        }
        for &id in &self.removed {
            mark_component_id(id, &mut seen)?;
            write_id(id, output)?;
        }
        Ok(())
    }
}

fn read_patch_counts(input: &mut PacketReader<'_, '_>) -> io::Result<(usize, usize)> {
    let added = input.length(BUILTIN_TYPES.len(), 1)?;
    let removed = input.length(BUILTIN_TYPES.len() - added, 1)?;
    if added + removed > input.remaining() {
        return Err(invalid(
            "data component patch entries exceed remaining bytes",
        ));
    }
    Ok((added, removed))
}

fn mark_component_id(id: u32, seen: &mut [bool]) -> io::Result<()> {
    let entry = seen
        .get_mut(id as usize)
        .ok_or_else(|| invalid("unknown data component type"))?;
    if std::mem::replace(entry, true) {
        return Err(invalid("duplicate data component type"));
    }
    Ok(())
}

fn read_component_id(input: &mut PacketReader<'_, '_>, seen: &mut [bool]) -> io::Result<u32> {
    let id = read_id(input)?;
    mark_component_id(id, seen)?;
    Ok(id)
}

pub(super) fn skip_template(
    input: &mut PacketReader<'_, '_>,
    depth: usize,
    registry: Option<&crate::registry::RegistrySnapshot>,
) -> io::Result<()> {
    let item_id = read_id(input)?;
    let count = input.var_int()?;
    validate_template(item_id, count)?;
    if let Some(registry) = registry
        && (!(1..=99).contains(&count)
            || !registry
                .item_metadata(item_id)
                .is_some_and(|item| item.enabled))
    {
        return Err(invalid("unknown, disabled or invalid nested item"));
    }
    let (added, removed) = read_patch_counts(input)?;
    let mut seen = [false; crate::components::BUILTIN_TYPES.len()];
    for _ in 0..added {
        let id = read_component_id(input, &mut seen)?;
        let key = match registry {
            Some(registry) => registry
                .name("minecraft:data_component_type", id)
                .ok_or_else(|| invalid("unknown nested item component"))?,
            None => component_key(id)?,
        };
        component_layout::read_registered_value(input, key, depth, registry)?;
    }
    for _ in 0..removed {
        let id = read_component_id(input, &mut seen)?;
        if registry
            .is_some_and(|registry| registry.name("minecraft:data_component_type", id).is_none())
        {
            return Err(invalid("unknown nested item component"));
        }
    }
    Ok(())
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct StackData {
    pub item_id: u32,
    pub count: i32,
    pub components: ItemComponents,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub enum ItemStack {
    #[default]
    Empty,
    Present(StackData),
}

impl ItemStack {
    fn read_stack(input: &mut PacketReader<'_, '_>, creative: bool) -> io::Result<Self> {
        let count = input.var_int()?;
        if count <= 0 {
            return Ok(Self::Empty);
        }
        let item_id = read_id(input)?;
        validate_template(item_id, count)?;
        if creative && count > 99 {
            return Err(invalid(
                "creative item count exceeds persistent stack limit",
            ));
        }
        let components = ItemComponents::read(input, creative)?;
        let stack = StackData {
            item_id,
            count,
            components,
        };
        if creative && let Some(registry) = input.creative_validator {
            registry.validate_creative_stack(&stack)?;
        }
        Ok(Self::Present(stack))
    }

    fn write_stack(&self, output: &mut PacketWriter, creative: bool) -> io::Result<()> {
        let Self::Present(stack) = self else {
            return output.var_int(0);
        };
        validate_template(stack.item_id, stack.count)?;
        if stack.count < 0 || (creative && stack.count > 99) {
            return Err(invalid("invalid item stack count"));
        }
        output.var_int(stack.count)?;
        write_id(stack.item_id, output)?;
        stack.components.write(output, creative)
    }

    pub(super) fn read_creative(input: &mut PacketReader<'_, '_>) -> io::Result<Self> {
        Self::read_stack(input, true)
    }

    pub(super) fn write_creative(&self, output: &mut PacketWriter) -> io::Result<()> {
        self.write_stack(output, true)
    }
}

impl WireCodec for ItemStack {
    fn read(input: &mut PacketReader<'_, '_>) -> io::Result<Self> {
        Self::read_stack(input, false)
    }

    fn write(&self, output: &mut PacketWriter) -> io::Result<()> {
        self.write_stack(output, false)
    }
}

/// ItemStackTemplate puts the item ID before the count and uses a bare patch.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ItemStackTemplate(pub StackData);

fn validate_template(item_id: u32, count: i32) -> io::Result<()> {
    if item_id == 0 || count == 0 {
        return Err(invalid("item stack template must be nonempty"));
    }
    Ok(())
}

impl WireCodec for ItemStackTemplate {
    fn read(input: &mut PacketReader<'_, '_>) -> io::Result<Self> {
        let item_id = read_id(input)?;
        let count = input.var_int()?;
        validate_template(item_id, count)?;
        Ok(Self(StackData {
            item_id,
            count,
            components: ItemComponents::read(input, false)?,
        }))
    }

    fn write(&self, output: &mut PacketWriter) -> io::Result<()> {
        validate_template(self.0.item_id, self.0.count)?;
        write_id(self.0.item_id, output)?;
        output.var_int(self.0.count)?;
        self.0.components.write(output, false)
    }
}
