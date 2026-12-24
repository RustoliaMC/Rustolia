//! Private display and sound updates use the same ordered, bounded connection
//! outbox as custom payloads. A plugin never writes to the player socket.
use super::{BuiltinDimension, PlayerEntities, Slot};
use crate::experience::{Experience, SET_EXPERIENCE};
use crate::nbt::{Tag, read_network};
use crate::protocol::{Packet, pack_position, put_string, put_varint, sound, unpack_position};

pub enum ClientFeedback {
    Compass {
        dimension: BuiltinDimension,
        pos: [i32; 3],
        rotation: [f32; 2],
    },
    Experience {
        progress: f32,
        level: i32,
        total: i32,
    },
    DemoScreen,
    Title(Vec<u8>),
    Subtitle(Vec<u8>),
    ActionBar(Vec<u8>),
    TitleTimes([i32; 3]),
    ClearTitle {
        reset: bool,
    },
    Sound {
        key: String,
        registered: Option<u32>,
        category: u8,
        pos: [f64; 3],
        entity: Option<i32>,
        volume: f32,
        pitch: f32,
        seed: i64,
    },
    StopSound {
        key: Option<String>,
        category: Option<u8>,
    },
}

pub(in crate::play) fn compass_packet(
    dimension: BuiltinDimension,
    pos: [i32; 3],
    rotation: [f32; 2],
) -> Vec<u8> {
    compass_packet_for_key(dimension.id(), pos, rotation)
}

pub(in crate::play) fn compass_packet_for_key(
    dimension: &str,
    pos: [i32; 3],
    rotation: [f32; 2],
) -> Vec<u8> {
    let mut data = Vec::new();
    put_string(&mut data, dimension);
    data.extend(pack_position(pos).to_be_bytes());
    for angle in rotation {
        data.extend(angle.to_be_bytes());
    }
    data
}

impl Slot {
    pub(in crate::play) fn reset_compass(&self) {
        let mut channels = self.channels.lock().unwrap();
        // The connection sends its default spawn before draining private feedback.
        if !channels.compass_pending {
            channels.compass = None;
        }
    }
}

fn component(bytes: Vec<u8>) -> Option<Vec<u8>> {
    if bytes.len() > 1024 * 1024 {
        return None;
    }
    match read_network(&bytes, Default::default()).ok()? {
        Tag::String(_) | Tag::Compound(_) | Tag::List(_) => Some(bytes),
        _ => None,
    }
}

impl ClientFeedback {
    fn packet(self) -> Option<Packet> {
        use crate::entity_ai_core::control::wrap_degrees;
        let (id, payload) = match self {
            Self::Compass {
                dimension,
                pos,
                rotation,
            } => {
                let packed = pack_position(pos);
                if packed == i64::MIN
                    || unpack_position(packed) != pos
                    || !rotation.into_iter().all(f32::is_finite)
                {
                    return None;
                }
                let [yaw, pitch] = rotation;
                (
                    99,
                    compass_packet(dimension, pos, [wrap_degrees(yaw), pitch.clamp(-90., 90.)]),
                )
            }
            Self::Experience {
                progress,
                level,
                total,
            } => {
                if !(0.0..=1.0).contains(&progress) || level < 0 || total < 0 {
                    return None;
                }
                let xp = Experience {
                    progress,
                    level,
                    total,
                    ..Default::default()
                };
                (SET_EXPERIENCE, xp.packet())
            }
            Self::DemoScreen => (39, vec![5, 0, 0, 0, 0]),
            Self::Title(bytes) => (116, component(bytes)?),
            Self::Subtitle(bytes) => (114, component(bytes)?),
            Self::ActionBar(bytes) => (89, component(bytes)?),
            Self::TitleTimes(ticks) => {
                (117, ticks.into_iter().flat_map(i32::to_be_bytes).collect())
            }
            Self::ClearTitle { reset } => (14, vec![u8::from(reset)]),
            Self::StopSound { key, category } => {
                if category.is_some_and(|value| value > 10) {
                    return None;
                }
                (sound::STOP_SOUND, sound::stop(key.as_deref(), category))
            }
            Self::Sound {
                key,
                registered,
                category,
                pos,
                entity,
                volume,
                pitch,
                seed,
            } => {
                if category > 10 || key.is_empty() || key.len() > 32767 || !key.is_ascii() {
                    return None;
                }
                if let Some(entity) = entity {
                    let mut data = Vec::new();
                    match registered {
                        Some(value) => put_varint(&mut data, value as usize + 1),
                        None => {
                            data.push(0);
                            put_string(&mut data, &key);
                            data.push(0);
                        }
                    }
                    data.push(category);
                    put_varint(&mut data, entity as u32 as usize);
                    data.extend(volume.to_be_bytes());
                    data.extend(pitch.to_be_bytes());
                    data.extend(seed.to_be_bytes());
                    (118, data)
                } else {
                    let packet = match registered {
                        Some(value) => sound::packet(value, category, pos, volume, pitch, seed),
                        None => sound::direct(&key, category, pos, volume, pitch, seed),
                    };
                    (sound::SOUND, packet)
                }
            }
        };
        Some(Packet { id, payload })
    }
}

impl PlayerEntities {
    pub fn compass_target(&self, id: i32) -> Option<i64> {
        self.channels(id)?.lock().ok()?.compass.map(pack_position)
    }

    pub fn client_feedback(&self, id: i32, update: ClientFeedback) -> bool {
        let compass = match &update {
            ClientFeedback::Compass { pos, .. } => Some(*pos),
            _ => None,
        };
        let (Some(channels), Some(packet)) = (self.channels(id), update.packet()) else {
            return false;
        };
        let mut queue = channels.lock().unwrap();
        if !queue.enqueue(packet) {
            return false;
        }
        // Packet listener records a block position in the current world.
        // Rotation and the packet's explicit dimension do not enter the getter.
        if let Some(pos) = compass {
            queue.compass = Some(pos);
            queue.compass_pending = true;
        }
        true
    }
}
