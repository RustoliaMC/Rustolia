//! ServerGamePacketListenerImpl handles both pick requests on the player
//! owner. Resolve the target there before allowing any slot override.
use super::*;
use crate::player_data::Item;
use crate::registry::CollisionBox;

mod blocks;

pub(in crate::play) enum Target {
    Block([i32; 3]),
    Entity(i32),
}

pub(in crate::play) struct Request {
    pub target: Target,
    pub eye: [f64; 3],
    pub include_data: bool,
    pub creative: bool,
    pub selected: usize,
    pub slots: Vec<Option<Item>>,
    pub permissions: Option<PlayerPermissions>,
}

pub(in crate::play) struct Selection {
    pub item: Item,
    pub source: Option<usize>,
    pub target: usize,
}

impl Request {
    fn slots(&self, item: &Item) -> (i32, i32) {
        let source = self.slots.iter().position(|stack| {
            stack
                .as_ref()
                .is_some_and(|stack| item.id == stack.id && item.components() == stack.components())
        });
        let hotbar = || (0..9).map(|offset| (self.selected + offset) % 9);
        let target = source
            .filter(|&slot| slot < 9)
            .or_else(|| hotbar().find(|&slot| self.slots[slot].is_none()))
            .or_else(|| {
                hotbar().find(|&slot| {
                    !matches!(
                        self.slots[slot].as_ref().and_then(|s| s.components().get("minecraft:enchantments")),
                        Some(crate::nbt::Tag::Compound(levels)) if !levels.is_empty()
                    )
                })
            })
            .unwrap_or(self.selected);
        (target as i32, source.map_or(-1, |slot| slot as i32))
    }
}

struct Entity {
    bounds: CollisionBox,
    key: ChunkPos,
    target: PickTarget,
    item: Item,
}

impl Simulation {
    fn pick_entity(&self, center: ChunkPos, id: i32) -> Option<Entity> {
        let groups = self.mob_snapshot(center);
        if let Some(mob) = groups.iter().flat_map(|g| g.iter()).find(|m| m.id == id) {
            let kind = mob.kind.id();
            return Some(Entity {
                bounds: mob.body(mob.pose.pos),
                key: mob.pose.chunk(),
                target: PickTarget::Mob(
                    id,
                    HitMob {
                        uuid: mob.uuid,
                        kind,
                        pose: mob.pose,
                        health: mob.health,
                    },
                ),
                item: Item::new(&format!("{kind}_spawn_egg"), 1).ok()?,
            });
        }
        if let Some(knot) = groups
            .iter()
            .flat_map(|g| g.iter())
            .filter_map(|mob| mob.leash?.knot())
            .find(|knot| knot.entity == id)
        {
            return Some(Entity {
                bounds: knot.target().body,
                key: ChunkPos::new(knot.pos[0] >> 4, knot.pos[2] >> 4),
                target: PickTarget::Knot(knot),
                item: Item::new("lead", 1).ok()?,
            });
        }
        if let Some(cushion) = self.cushions.lock().unwrap().get(&id) {
            return Some(Entity {
                bounds: cushion.body(),
                key: cushion.pose.chunk(),
                target: PickTarget::Cushion {
                    id,
                    uuid: cushion.uuid,
                    pose: cushion.pose,
                    stack: cushion.stack.clone(),
                    passenger: cushion.passenger(),
                },
                item: Item::new(&cushion.stack.id, 1).ok()?,
            });
        }
        if let Some(boat) = self.find_boat(center, id) {
            return Some(Entity {
                bounds: boat.body(),
                key: boat.pose.chunk(),
                target: PickTarget::Vehicle(boat.snapshot()),
                item: Item::new(boat.kind, 1).ok()?,
            });
        }
        let stands = self.stands.lock().unwrap();
        if let Some(stand) = grid(center)
            .filter_map(|key| stands.get(&key))
            .flatten()
            .find(|stand| stand.id == id)
        {
            return Some(Entity {
                bounds: stand.body(),
                key: stand.pose.chunk(),
                target: PickTarget::Stand {
                    id,
                    uuid: stand.uuid,
                    pose: stand.pose,
                    health: stand.health,
                    fire: stand.fire_ticks,
                    appearance: stand.appearance,
                    equipment: stand.equipment.clone(),
                },
                item: Item::new("armor_stand", 1).ok()?,
            });
        }
        drop(stands);
        let frames = self.frames.lock().unwrap();
        if let Some(frame) = frames.values().flatten().find(|frame| frame.id == id) {
            let pose = frame.pose();
            return Some(Entity {
                bounds: frame.bounds(),
                key: pose.chunk(),
                target: PickTarget::Frame {
                    id,
                    uuid: frame.uuid,
                    pose,
                    glow: frame.glow,
                    pos: frame.pos,
                    face: frame.face,
                    rotation: frame.rotation,
                    item: frame.item.clone(),
                },
                item: frame.item.clone().unwrap_or(frame.stack().ok()?),
            });
        }
        drop(frames);
        if let Some(painting) = self.paintings.lock().unwrap().get(&id) {
            return Some(Entity {
                bounds: painting.bounds(),
                key: painting.pose.chunk(),
                target: PickTarget::Painting(painting.target().ok()?),
                item: Item::new(Item::PAINTING, 1).ok()?,
            });
        }
        let crystal = self.all_crystals().into_iter().find(|c| c.id == id)?;
        Some(Entity {
            bounds: crystal.bounds(),
            key: crystal.pose.chunk(),
            target: PickTarget::Crystal {
                id,
                uuid: crystal.uuid,
                pose: crystal.pose,
                showing_base: crystal.showing_base,
            },
            item: Item::new("end_crystal", 1).ok()?,
        })
    }
}

impl World {
    pub(in crate::play) fn pick_item(
        &self,
        center: ChunkPos,
        actor: &roster::Slot,
        request: Request,
    ) -> io::Result<Option<Selection>> {
        actor.require_location(center)?;
        let (player, id) = (actor.profile_id, actor.id);
        let owner = self.live.clone();
        let residents = self.mobs.clone();
        let events = self.pick_events.clone();
        let barrel_rows = self.barrel_rows;
        let registry = self.registry.clone();
        self.call(center, move |chunks| {
            let registry = registry
                .as_deref()
                .or_else(|| Some(residents.get()?.registry.as_ref()))?;
            let active = chunks.get(&center)?.effects.recipients.get()?.get(player)?;
            if active.id() as i32 != id
                || active.is_retired()
                || active.attached_chunk()? != center
                || !owner.owns(center)
            {
                return None;
            }
            let snapshot = |key| {
                if !visible(center, key) || !owner.owns(key) {
                    return None;
                }
                Some(chunks.get(&key)?.chunk.read().unwrap().clone())
            };
            let (item, target, chunk) = match request.target {
                Target::Block(pos @ [x, _, z]) => {
                    let data = snapshot(ChunkPos::new(x >> 4, z >> 4))?;
                    let item = blocks::pick(&data, registry, pos, &request, id, barrel_rows)?;
                    (item, PickTarget::Block(pos), data)
                }
                Target::Entity(entity) => {
                    let entity = residents.get()?.pick_entity(center, entity)?;
                    let max = if request.creative { 8.0 } else { 6.0 };
                    let distance = request
                        .eye
                        .iter()
                        .enumerate()
                        .map(|(axis, &v)| {
                            (v - v.clamp(entity.bounds.min[axis], entity.bounds.max[axis])).powi(2)
                        })
                        .sum::<f64>();
                    if distance >= max * max {
                        return None;
                    }
                    (entity.item, entity.target, snapshot(entity.key)?)
                }
            };
            crate::menu::metadata(registry, &item).ok()?;
            let (target_slot, source_slot) = request.slots(&item);
            let (to, from) = if let Some(callback) = events {
                callback(PickEvent {
                    player,
                    target,
                    item: item.clone(),
                    include_data: request.include_data,
                    target_slot,
                    source_slot,
                    owner,
                    chunk,
                })?
            } else {
                (target_slot, source_slot)
            };
            if !(0..9).contains(&to) || !(-1..36).contains(&from) {
                return None;
            }
            Some(Selection {
                item,
                target: to as usize,
                source: usize::try_from(from).ok(),
            })
        })
    }
}
