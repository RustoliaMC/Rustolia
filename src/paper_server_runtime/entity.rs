use super::{Key, util::BlockPos};
use std::collections::HashSet;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct EntityHandle(pub u64);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ActivationType {
    Water,
    FlyingMonster,
    Villager,
    Monster,
    Animal,
    Raider,
    Misc,
}

#[derive(Default)]
pub struct EntityClassification {
    pub water_animal: bool,
    pub ageable_water_creature: bool,
    pub nautilus: bool,
    pub villager: bool,
    pub ghast_or_phantom: bool,
    pub raider: bool,
    pub enemy: bool,
    pub pathfinder_or_ambient: bool,
}

impl EntityClassification {
    pub fn activation_type(&self) -> ActivationType {
        if self.water_animal || self.ageable_water_creature || self.nautilus {
            ActivationType::Water
        } else if self.villager {
            ActivationType::Villager
        } else if self.ghast_or_phantom {
            ActivationType::FlyingMonster
        } else if self.raider {
            ActivationType::Raider
        } else if self.enemy {
            ActivationType::Monster
        } else if self.pathfinder_or_ambient {
            ActivationType::Animal
        } else {
            ActivationType::Misc
        }
    }
}

pub trait LeashHost {
    fn generating(&self, entity: EntityHandle) -> bool;
    fn dead(&self, entity: EntityHandle) -> bool;
    fn leash_holder(&self, entity: EntityHandle) -> Option<EntityHandle>;
    fn remove_leash(&mut self, entity: EntityHandle);
    fn attach_leash(&mut self, entity: EntityHandle, holder: EntityHandle);
}

pub fn set_leash_holder(
    host: &mut impl LeashHost,
    entity: EntityHandle,
    holder: Option<EntityHandle>,
) -> bool {
    if host.generating(entity) || holder.is_some_and(|holder| host.dead(holder)) {
        return false;
    }
    let leashed = host.leash_holder(entity).is_some();
    if leashed {
        host.remove_leash(entity);
    }
    if let Some(holder) = holder {
        host.attach_leash(entity, holder);
    }
    leashed || holder.is_some()
}

pub trait SchoolHost {
    fn owns_entity(&self, entity: EntityHandle) -> bool;
    fn school_leader(&self, fish: EntityHandle) -> Option<EntityHandle>;
    fn school_sizes(&self, fish: EntityHandle) -> (u32, u32);
    fn stop_following(&mut self, fish: EntityHandle);
    fn start_following(&mut self, fish: EntityHandle, leader: EntityHandle);
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct WrongRegion;

pub fn follow_school(
    host: &mut impl SchoolHost,
    fish: EntityHandle,
    leader: EntityHandle,
) -> Result<(), WrongRegion> {
    if !host.owns_entity(fish) || !host.owns_entity(leader) {
        return Err(WrongRegion);
    }
    if host.school_leader(fish).is_some() {
        host.stop_following(fish);
    }
    host.start_following(fish, leader);
    Ok(())
}

pub trait BucketHost {
    type Item;
    fn is_from_bucket(&self, entity: EntityHandle) -> bool;
    fn set_from_bucket(&mut self, entity: EntityHandle, value: bool);
    fn base_bucket_item(&self, entity: EntityHandle) -> Self::Item;
    fn pickup_sound(&self, entity: EntityHandle) -> Key;
}

pub trait ShearHost {
    fn ready_to_shear(&self, entity: EntityHandle) -> bool;
    fn shear(&mut self, entity: EntityHandle, sound_source: &Key);
}

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct PaperPlayerGiveResult<I, E> {
    pub drops: Vec<E>,
    pub leftovers: Vec<I>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Occupancy {
    HasSpace,
    IsOccupied,
    Any,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PaperPoiType<S> {
    pub key: Key,
    pub states: Vec<S>,
    pub max_tickets: u32,
}

impl<S: PartialEq> PaperPoiType<S> {
    pub fn matches(&self, value: &S) -> bool {
        self.states.contains(value)
    }
    pub fn has_occupants(&self) -> bool {
        self.max_tickets > 0
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PaperPoiSearchResult<W> {
    pub world: W,
    pub position: BlockPos,
    pub kind: Key,
}

#[derive(Default)]
pub struct PaperPlayerPostEffects(Vec<Key>);

impl PaperPlayerPostEffects {
    pub fn values(&self) -> &[Key] {
        &self.0
    }

    pub fn set(&mut self, effects: Vec<Key>) -> Result<bool, Key> {
        let mut seen = HashSet::new();
        for effect in &effects {
            if !seen.insert(effect) {
                return Err(effect.clone());
            }
        }
        if self.0 == effects {
            return Ok(false);
        }
        self.0 = effects;
        Ok(true)
    }

    pub fn add(&mut self, key: Key) -> bool {
        if self.0.contains(&key) {
            return false;
        }
        self.0.push(key);
        true
    }

    pub fn remove(&mut self, key: &Key) -> bool {
        let Some(index) = self.0.iter().position(|item| item == key) else {
            return false;
        };
        self.0.remove(index);
        true
    }

    pub fn clear(&mut self) -> bool {
        !std::mem::take(&mut self.0).is_empty()
    }

    pub fn update(&self, owns_entity: bool, send: impl FnOnce(&[Key])) -> Result<(), WrongRegion> {
        if !owns_entity {
            return Err(WrongRegion);
        }
        send(&self.0);
        Ok(())
    }
}
