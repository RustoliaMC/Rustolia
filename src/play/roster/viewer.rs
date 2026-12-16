//! Client-only changes never enter a chunk, player inventory or tracker baseline.
use super::PlayerEntities;
use crate::nbt::{Tag, read_network, read_network_prefix};
use crate::protocol::boss::{BOSS_EVENT, Color, Overlay};
use crate::protocol::{Packet, pack_position, put_varint, varint};
use crate::registry::RegistrySnapshot;

pub enum ViewerChange {
    BossEvent(BossEventPayload),
    Block {
        pos: [i32; 3],
        state: u32,
    },
    Section {
        section: [i32; 3],
        changes: Vec<(u16, u32)>,
    },
    Tile {
        pos: [i32; 3],
        kind: u32,
        tag: Vec<u8>,
    },
    Damage {
        pos: [i32; 3],
        source: i32,
        progress: f32,
    },
    /// Each optional stack is a copy from the pinned registry codec. It
    /// may carry components unsupported for persisted Rust inventories.
    Equipment {
        entity: i32,
        slots: Vec<(u8, Vec<u8>)>,
    },
    Hurt {
        entity: i32,
        yaw: f32,
    },
    EntityEffect {
        entity: i32,
        effect: u8,
    },
    ElderGuardian {
        silent: bool,
    },
    LevelEvent {
        pos: [i32; 3],
        event: i32,
        value: i32,
    },
    Potion {
        entity: i32,
        effect: u32,
        details: Option<crate::effects::Details>,
    },
    Particle {
        options: Vec<u8>,
        center: [f64; 3],
        motion: [f32; 6],
        force: bool,
        count: i32,
        randomization: u8,
    },
    Message {
        component: Vec<u8>,
        overlay: bool,
    },
    BoundMessage {
        kind: u32,
        target: bool,
        components: Vec<u8>,
    },
}

pub struct BossEventPayload(Vec<u8>);

fn boss_progress(bytes: &[u8]) -> bool {
    <[u8; 4]>::try_from(bytes).is_ok_and(|value| (0.0..=1.0).contains(&f32::from_be_bytes(value)))
}

fn boss_style(bytes: &[u8]) -> bool {
    matches!(bytes, [color, overlay] if usize::from(*color) < Color::ALL.len()
        && usize::from(*overlay) < Overlay::ALL.len())
}

fn boss_properties(bytes: &[u8]) -> bool {
    matches!(bytes, [flags] if flags & !7 == 0)
}

fn component<'a>(input: &mut &'a [u8]) -> Option<&'a [u8]> {
    let (tag, size) = read_network_prefix(input, Default::default()).ok()?;
    if !matches!(tag, Tag::Compound(_) | Tag::String(_) | Tag::List(_)) {
        return None;
    }
    let (value, next) = input.split_at(size);
    *input = next;
    Some(value)
}

impl ViewerChange {
    pub fn boss_event(bytes: &[u8]) -> Option<Self> {
        if bytes.len() > 1024 * 1024 {
            return None;
        }
        // The operation and enum ordinals all fit in one canonical VarInt byte.
        let (&operation, mut data) = bytes.get(16..)?.split_first()?;
        let valid = match operation {
            0 => {
                component(&mut data)?;
                data.len() == 7
                    && boss_progress(&data[..4])
                    && boss_style(&data[4..6])
                    && boss_properties(&data[6..])
            }
            1 => data.is_empty(),
            2 => boss_progress(data),
            3 => component(&mut data).is_some() && data.is_empty(),
            4 => boss_style(data),
            5 => boss_properties(data),
            _ => false,
        };
        valid.then(|| Self::BossEvent(BossEventPayload(bytes.to_vec())))
    }

    fn packet(self, registry: &RegistrySnapshot) -> Option<Packet> {
        let mut payload = Vec::new();
        let id = match self {
            Self::BossEvent(BossEventPayload(bytes)) => {
                return Some(Packet {
                    id: BOSS_EVENT,
                    payload: bytes,
                });
            }
            Self::Message {
                component: bytes,
                overlay,
            } => {
                let mut input = bytes.as_slice();
                payload.extend(component(&mut input)?);
                if !input.is_empty() {
                    return None;
                }
                payload.push(u8::from(overlay));
                124
            }
            Self::BoundMessage {
                kind,
                target,
                components,
            } => {
                let mut input = components.as_slice();
                payload.extend(component(&mut input)?);
                // Holder codec reserves zero for an inline, unregistered type.
                put_varint(&mut payload, kind.checked_add(1)? as usize);
                payload.extend(component(&mut input)?);
                payload.push(u8::from(target));
                if target {
                    payload.extend(component(&mut input)?);
                }
                if !input.is_empty() {
                    return None;
                }
                33
            }
            Self::Hurt { entity, yaw } => {
                put_varint(&mut payload, entity as u32 as usize);
                payload.extend((yaw + 90.).to_be_bytes());
                43
            }
            Self::EntityEffect { entity, effect } => {
                payload.extend(entity.to_be_bytes());
                payload.push(effect);
                34
            }
            Self::ElderGuardian { silent } => {
                payload.push(10);
                payload.extend(if silent { 0f32 } else { 1f32 }.to_be_bytes());
                39
            }
            Self::LevelEvent { pos, event, value } => {
                payload.extend(event.to_be_bytes());
                payload.extend(pack_position(pos).to_be_bytes());
                payload.extend(value.to_be_bytes());
                payload.push(0);
                47
            }
            Self::Potion {
                entity,
                effect,
                details,
            } => {
                let kind =
                    crate::effects::Kind::lookup(registry.name("minecraft:mob_effect", effect)?)?;
                payload = kind.remove_packet(entity, registry).ok()?;
                if let Some(details) = details {
                    put_varint(&mut payload, details.amplifier as usize);
                    put_varint(&mut payload, details.duration as u32 as usize);
                    payload.push(
                        8 | u8::from(details.ambient)
                            | (u8::from(details.visible) << 1)
                            | (u8::from(details.icon) << 2),
                    );
                    crate::effects::UPDATE_MOB_EFFECT
                } else {
                    crate::effects::REMOVE_MOB_EFFECT
                }
            }
            Self::Particle {
                options,
                center,
                motion,
                force,
                count,
                randomization,
            } => {
                if options.len() > 1024 * 1024 - 64 || randomization > 2 {
                    return None;
                }
                let mut bytes = options.as_slice();
                registry.name("minecraft:particle_type", varint(&mut bytes, 5).ok()?)?;
                return Some(crate::protocol::particle::packet_with_randomization(
                    options,
                    force,
                    center,
                    motion,
                    count as u32 as usize,
                    randomization,
                ));
            }
            Self::Block { pos, state } => {
                registry.block_state(state)?;
                payload.extend(pack_position(pos).to_be_bytes());
                put_varint(&mut payload, state as usize);
                8
            }
            Self::Section {
                section: [x, y, z],
                changes,
            } => {
                if changes.is_empty() || changes.len() > 4096 {
                    return None;
                }
                let packed = ((i64::from(x) & 0x3f_ffff) << 42)
                    | ((i64::from(z) & 0x3f_ffff) << 20)
                    | (i64::from(y) & 0xf_ffff);
                payload.extend(packed.to_be_bytes());
                put_varint(&mut payload, changes.len());
                for (index, state) in changes {
                    if index > 4095 {
                        return None;
                    }
                    registry.block_state(state)?;
                    let entry = (u64::from(state) << 12) | u64::from(index);
                    put_varint(&mut payload, usize::try_from(entry).ok()?);
                }
                86
            }
            Self::Tile { pos, kind, tag } => {
                registry.name("minecraft:block_entity_type", kind)?;
                if tag.len() > 1024 * 1024
                    || !matches!(read_network(&tag, Default::default()), Ok(Tag::Compound(_)))
                {
                    return None;
                }
                payload.extend(pack_position(pos).to_be_bytes());
                put_varint(&mut payload, kind as usize);
                payload.extend(tag);
                6
            }
            Self::Damage {
                pos,
                source,
                progress,
            } => {
                if !(0.0..=1.0).contains(&progress) {
                    return None;
                }
                put_varint(&mut payload, source as u32 as usize);
                payload.extend(pack_position(pos).to_be_bytes());
                payload.push(if progress == 0. {
                    255
                } else {
                    (9. * progress) as u8
                });
                5
            }
            Self::Equipment { entity, slots } => {
                if slots.is_empty() || slots.len() > 8 {
                    return None;
                }
                put_varint(&mut payload, entity as u32 as usize);
                let count = slots.len();
                let mut used = 0u8;
                for (i, (slot, stack)) in slots.into_iter().enumerate() {
                    if slot >= 8 || used & (1 << slot) != 0 || stack.len() > 1024 * 1024 {
                        return None;
                    }
                    used |= 1 << slot;
                    let mut bytes = stack.as_slice();
                    let amount = varint(&mut bytes, 5).ok()?;
                    if amount == 0 {
                        if !bytes.is_empty() {
                            return None;
                        }
                    } else {
                        registry.name("minecraft:item", varint(&mut bytes, 5).ok()?)?;
                        if bytes.len() < 2 || amount > i32::MAX as u32 {
                            return None;
                        }
                    }
                    payload.push(slot | if i + 1 < count { 0x80 } else { 0 });
                    payload.extend(stack);
                }
                104
            }
        };
        (payload.len() <= 1024 * 1024).then_some(Packet { id, payload })
    }
}

impl PlayerEntities {
    pub fn send_view_change(
        &self,
        id: i32,
        registry: &RegistrySnapshot,
        change: ViewerChange,
    ) -> bool {
        let (Some(channels), Some(packet)) = (self.channels(id), change.packet(registry)) else {
            return false;
        };
        channels.lock().unwrap().enqueue(packet)
    }
}
