//! Client-only changes never enter a chunk, player inventory or tracker baseline.
use super::{BuiltinDimension, PlayerEntities, channels::Channels};
use crate::nbt::{Tag, read_network, read_network_prefix};
use crate::protocol::boss::{BOSS_EVENT, Color, Overlay, is_region_bar_id};
use crate::protocol::{Packet, pack_position, put_varint, read_string, unpack_position, varint};
use crate::protocol_game::{CLIENTBOUND_TEMPLATE, game_packet_types};
use crate::registry::RegistrySnapshot;
use std::collections::{HashMap, HashSet};
use std::sync::{Arc, Mutex, Weak};

pub enum ViewerChange {
    BossEvent(BossEventPayload),
    Scoreboard(ScoreboardPayload),
    CombatTeam(CombatTeam),
    Block {
        pos: [i32; 3],
        state: u32,
    },
    Blocks {
        dimension: BuiltinDimension,
        changes: Vec<([i32; 3], u32)>,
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
pub struct ScoreboardPayload(Packet);

pub struct CombatTeam {
    custom_board: bool,
    team: Option<(bool, HashSet<String>)>,
}

// Channel identity binds state to the original login across region transfers.
static COMBAT_TEAMS: Mutex<Option<HashMap<usize, (Weak<Mutex<Channels>>, CombatTeam)>>> =
    Mutex::new(None);

impl CombatTeam {
    fn decode(mut input: &[u8]) -> Option<Self> {
        let custom_board = ordinal_value(&mut input, 1)? != 0;
        let team = match ordinal_value(&mut input, 2)? {
            0 => None,
            flag => {
                let mut members = HashSet::new();
                while !input.is_empty() {
                    members.insert(read_string(&mut input, 32767).ok()?.to_owned());
                }
                Some((flag == 2, members))
            }
        };
        input.is_empty().then_some(Self { custom_board, team })
    }

    fn relation(&self, target: &str) -> Option<(Option<bool>, bool)> {
        if let Some((friendly, members)) = &self.team {
            return Some((Some(*friendly), members.contains(target)));
        }
        self.custom_board.then_some((None, false))
    }
}

fn ordinal_value(input: &mut &[u8], max: u8) -> Option<u8> {
    let value = byte(input)?;
    (value <= max).then_some(value)
}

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

fn byte(input: &mut &[u8]) -> Option<u8> {
    let (&value, rest) = input.split_first()?;
    *input = rest;
    Some(value)
}

fn ordinal(input: &mut &[u8], max: u8) -> Option<()> {
    (byte(input)? <= max).then_some(())
}

fn optional(input: &mut &[u8], field: impl FnOnce(&mut &[u8]) -> Option<()>) -> Option<()> {
    match byte(input)? {
        0 => Some(()),
        1 => field(input),
        _ => None,
    }
}

fn score_name(input: &mut &[u8]) -> Option<()> {
    read_string(input, 32767).ok().map(|_| ())
}

fn number_format(input: &mut &[u8]) -> Option<()> {
    optional(input, |input| match byte(input)? {
        0 => Some(()), // blank
        1 => {
            // styled
            let (tag, size) = read_network_prefix(input, Default::default()).ok()?;
            *input = input.get(size..)?;
            matches!(tag, Tag::Compound(_)).then_some(())
        }
        2 => component(input).map(|_| ()), // fixed
        _ => None,
    })
}

fn team(input: &mut &[u8]) -> Option<()> {
    score_name(input)?;
    let method = byte(input)?;
    if method > 4 {
        return None;
    }
    if matches!(method, 0 | 2) {
        for _ in 0..3 {
            component(input)?;
        }
        ordinal(input, 3)?; // name tag visibility
        ordinal(input, 3)?; // collision rule
        optional(input, |input| ordinal(input, 15))?;
        ordinal(input, 3)?; // friendly fire and invisibility flags
    }
    if matches!(method, 0 | 3 | 4) {
        let count = varint(input, 5).ok()? as usize;
        if count > input.len() {
            return None;
        }
        for _ in 0..count {
            score_name(input)?;
        }
    }
    Some(())
}

impl ViewerChange {
    pub fn boss_event(bytes: &[u8]) -> Option<Self> {
        if bytes.len() > 1024 * 1024 || is_region_bar_id(bytes) {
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

    pub fn scoreboard(mode: i32, bytes: &[u8]) -> Option<Self> {
        use game_packet_types::*;
        if bytes.len() > 1024 * 1024 {
            return None;
        }
        let mut input = bytes;
        // Reserved bridge operation within the scoreboard request family.
        if mode == 28 && input.first() == Some(&0) && input.get(1) == Some(&5) {
            return CombatTeam::decode(&input[2..]).map(Self::CombatTeam);
        }
        let packet_type = match mode {
            24 => {
                score_name(&mut input)?;
                match byte(&mut input)? {
                    0 | 2 => {
                        component(&mut input)?;
                        ordinal(&mut input, 1)?;
                        number_format(&mut input)?;
                    }
                    1 => {}
                    _ => return None,
                }
                CLIENTBOUND_SET_OBJECTIVE
            }
            25 => {
                ordinal(&mut input, 18)?;
                score_name(&mut input)?;
                CLIENTBOUND_SET_DISPLAY_OBJECTIVE
            }
            26 => {
                score_name(&mut input)?;
                score_name(&mut input)?;
                varint(&mut input, 5).ok()?;
                optional(&mut input, |input| component(input).map(|_| ()))?;
                number_format(&mut input)?;
                CLIENTBOUND_SET_SCORE
            }
            27 => {
                score_name(&mut input)?;
                optional(&mut input, score_name)?;
                CLIENTBOUND_RESET_SCORE
            }
            28 => {
                team(&mut input)?;
                CLIENTBOUND_SET_PLAYER_TEAM
            }
            _ => return None,
        };
        if !input.is_empty() {
            return None;
        }
        let id = CLIENTBOUND_TEMPLATE.id(packet_type)? as u32;
        Some(Self::Scoreboard(ScoreboardPayload(Packet {
            id,
            payload: bytes.to_vec(),
        })))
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
            Self::Scoreboard(ScoreboardPayload(packet)) => return Some(packet),
            Self::CombatTeam(_) => return None,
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
            Self::Blocks { .. } => return None,
            Self::Block { pos, state } => {
                let packed = pack_position(pos);
                if unpack_position(packed) != pos {
                    return None;
                }
                registry.block_state(state)?;
                payload.extend(packed.to_be_bytes());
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
    pub(in crate::play) fn plugin_team_relation(
        &self,
        id: i32,
        target: &str,
    ) -> Option<(Option<bool>, bool)> {
        let channels = self.channels(id)?;
        let state = COMBAT_TEAMS.lock().unwrap();
        let (login, team) = state.as_ref()?.get(&(Arc::as_ptr(&channels) as usize))?;
        login
            .ptr_eq(&Arc::downgrade(&channels))
            .then(|| team.relation(target))?
    }

    pub fn send_view_change(
        &self,
        id: i32,
        registry: &RegistrySnapshot,
        change: ViewerChange,
    ) -> bool {
        if let ViewerChange::Scoreboard(ScoreboardPayload(packet)) = change {
            return self
                .channels(id)
                .is_some_and(|channels| channels.lock().unwrap().reliable(packet));
        }
        if let ViewerChange::CombatTeam(team) = change {
            let Some(channels) = self.channels(id) else {
                return false;
            };
            let mut state = COMBAT_TEAMS.lock().unwrap();
            let logins = state.get_or_insert_with(HashMap::new);
            logins.retain(|_, (login, _)| login.strong_count() != 0);
            logins.insert(
                Arc::as_ptr(&channels) as usize,
                (Arc::downgrade(&channels), team),
            );
            return true;
        }
        if let ViewerChange::Blocks { dimension, changes } = change {
            if changes.is_empty() || changes.len() > 4096 || self.dimension(id) != Some(dimension) {
                return false;
            }
            let Some(packets) = changes
                .into_iter()
                .map(|(pos, state)| ViewerChange::Block { pos, state }.packet(registry))
                .collect()
            else {
                return false;
            };
            return self.channels(id).is_some_and(|channels| {
                channels.lock().unwrap().enqueue_blocks(dimension, packets)
            });
        }
        let (Some(channels), Some(packet)) = (self.channels(id), change.packet(registry)) else {
            return false;
        };
        channels.lock().unwrap().enqueue(packet)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn plugin_scoreboard_projects_attacker_membership_and_empty_custom_boards() {
        fn decode(bytes: &[u8]) -> CombatTeam {
            let Some(ViewerChange::CombatTeam(team)) = ViewerChange::scoreboard(28, bytes) else {
                panic!("missing combat team update");
            };
            team
        }
        let team = decode(b"\x00\x05\x01\x01\x03Bob");
        assert_eq!(team.relation("Bob"), Some((Some(false), true)));
        assert_eq!(team.relation("Other"), Some((Some(false), false)));
        assert_eq!(
            decode(b"\x00\x05\x01\x00").relation("Bob"),
            Some((None, false))
        );
        assert_eq!(decode(b"\x00\x05\x00\x00").relation("Bob"), None);
        assert!(ViewerChange::scoreboard(28, b"\x00\x05\x01\x01\x03Bo").is_none());
    }
}
