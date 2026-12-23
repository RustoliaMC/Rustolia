//! Local equipment destinations. Release entity locks while listeners run;
//! revalidate the selected slot as well as the exact dispenser snapshot.
use super::*;
use crate::play::world::farming::Wear;
use crate::play::{DispenseAction, HitMob, PickTarget, PlateEntity};

enum MountSlot {
    Saddle,
    Armor,
    Chest,
}

fn slot(mob: &Mob, request: &Wear) -> Option<MountSlot> {
    if mob.health <= 0. || !request.bounds.intersects_entity(&mob.body(mob.pose.pos)) {
        return None;
    }
    let tamed = (mob.kind.horse_family() || mob.kind.nautilus()) && mob.horse.tamed;
    let stack = &request.item;
    if stack.id == "minecraft:chest" {
        return (tamed
            && (mob.kind.llama() || matches!(mob.kind, Kind::Donkey | Kind::Mule))
            && !mob.horse.chested
            && mob.horse.slots.is_empty())
        .then_some(MountSlot::Chest);
    }
    if mob.baby() {
        return None;
    }
    if (tamed && !mob.kind.llama() || matches!(mob.kind, Kind::Pig | Kind::Strider))
        && mob.saddle.is_none()
        && stack.id == "minecraft:saddle"
    {
        return Some(MountSlot::Saddle);
    }
    ((tamed || mob.kind == Kind::HappyGhast)
        && mob.horse.armor.is_none()
        && crate::mobs::Horse::equippable(mob.kind, 1, stack))
    .then_some(MountSlot::Armor)
}

fn wear(mob: &mut Mob, slot: MountSlot, item: &Item) -> Option<&'static str> {
    let sound = match slot {
        MountSlot::Chest => {
            mob.horse.chested = true;
            let columns = mob.horse.chest_columns(mob.kind);
            mob.horse.slots.resize(usize::from(columns) * 3, None);
            if mob.kind.llama() {
                "minecraft:entity.llama.chest"
            } else if mob.kind == Kind::Donkey {
                "minecraft:entity.donkey.chest"
            } else {
                "minecraft:entity.mule.chest"
            }
        }
        MountSlot::Saddle => {
            mob.saddle = Some(item.clone());
            mob.saddle_drop = true;
            mob.persistent = true;
            mob.mount_equip_sound(0)
        }
        MountSlot::Armor => {
            mob.horse.armor = Some(item.clone());
            mob.horse.armor_drop = true;
            mob.persistent = true;
            mob.mount_equip_sound(1)
        }
    };
    (!mob.silent && mob.ticks > 0).then_some(sound)
}

fn eligible(stand: &ArmorStand, request: &Wear) -> bool {
    stand.health > 0.
        && !stand.appearance.marker()
        && stand.equipment[request.ordinal].is_none()
        && stand.appearance.disabled & (1 << (request.ordinal - 1)) == 0
        && request.bounds.intersects_entity(&stand.body())
}

impl Simulation {
    // Some(true) is a handled attempt, including a stale edit. Never fall
    // back to ejecting from an inventory that changed under a callback.
    pub(in crate::play::world) fn equip_local(
        &self,
        chunks: &mut Chunks,
        live: &TickWorld,
        request: &Wear,
        approve: impl FnOnce(DispenseAction) -> Option<Wear>,
    ) -> io::Result<Option<bool>> {
        let [x, _, z] = request.bounds.min;
        let center = ChunkPos::new(x as i32 >> 4, z as i32 >> 4);
        let mut keys = grid(center).filter(|k| {
            k.x.abs_diff(center.x) <= 1
                && k.z.abs_diff(center.z) <= 1
                && live.owns(*k)
                && chunks
                    .get(k)
                    .is_some_and(|l| l.editable && !l.copied && l.writing.strong_count() == 0)
        });
        if (2..=5).contains(&request.ordinal) {
            let target = {
                let stands = self.stands.lock().unwrap();
                keys.find_map(|key| {
                    stands
                        .get(&key)?
                        .iter()
                        .find(|s| eligible(s, request))
                        .cloned()
                })
            };
            let Some(stand) = target else { return Ok(None) };
            let target = PickTarget::Stand {
                id: stand.id,
                uuid: stand.uuid,
                pose: stand.pose,
                health: stand.health,
                fire: stand.fire_ticks,
                appearance: stand.appearance,
                equipment: stand.equipment.clone(),
            };
            let Some(approved) = approve(DispenseAction::EquipStand {
                item: request.item.clone(),
                stand: Box::new(target),
            }) else {
                return Ok(Some(false));
            };
            let Some(stage) = approved.debit(self, chunks, live)? else {
                return Ok(Some(true));
            };
            {
                let _checkpoint = self.rewards.read().unwrap();
                let mut stands = self.stands.lock().unwrap();
                let Some(current) = stands.get_mut(&stand.pose.chunk()).and_then(|group| {
                    group.iter_mut().find(|s| {
                        s.id == stand.id
                            && s.uuid == stand.uuid
                            && s.pose == stand.pose
                            && s.appearance == stand.appearance
                            && s.equipment == stand.equipment
                            && eligible(s, request)
                    })
                }) else {
                    return Ok(Some(true));
                };
                Arc::make_mut(&mut current.equipment)[request.ordinal] =
                    Some(approved.worn().clone());
                approved.commit(self, chunks, stage);
            }
            if !stand.silent {
                self.play_sound(
                    armor_stands::equip_sound(approved.worn()),
                    6,
                    stand.pose.pos,
                    1.,
                    1.,
                );
            }
        } else {
            let target = {
                let state = self.state.lock().unwrap();
                keys.find_map(|key| {
                    let mob = state
                        .by_chunk
                        .get(&key)?
                        .iter()
                        .find(|mob| slot(mob, request).is_some())?;
                    Some((
                        mob.id,
                        HitMob {
                            uuid: mob.uuid,
                            kind: mob.kind.id(),
                            pose: mob.pose,
                            health: mob.health,
                        },
                    ))
                })
            };
            let Some((id, mob)) = target else {
                return Ok(None);
            };
            let Some(approved) = approve(DispenseAction::Equip {
                item: request.item.clone(),
                target: PlateEntity::Mob(id, mob.clone()),
            }) else {
                return Ok(Some(false));
            };
            let Some(stage) = approved.debit(self, chunks, live)? else {
                return Ok(Some(true));
            };
            let sound = {
                let _checkpoint = self.rewards.read().unwrap();
                let mut state = self.state.lock().unwrap();
                let Some(current) = state.by_chunk.get_mut(&mob.pose.chunk()).and_then(|group| {
                    Arc::make_mut(group).iter_mut().find(|other| {
                        other.id == id
                            && other.uuid == mob.uuid
                            && other.kind.id() == mob.kind
                            && other.pose == mob.pose
                    })
                }) else {
                    return Ok(Some(true));
                };
                let Some(slot) = slot(current, request) else {
                    return Ok(Some(true));
                };
                let sound = wear(current, slot, approved.worn());
                approved.commit(self, chunks, stage);
                sound
            };
            if let Some(name) = sound {
                self.play_sound(name, 6, mob.pose.pos, 1., 1.);
            }
        }
        Ok(Some(true))
    }
}
