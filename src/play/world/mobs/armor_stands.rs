//! Armor stands. Equipment is stored in EquipmentSlot ordinal order,
//! distinct from the bit numbers used for DisabledSlots.
use super::*;
use crate::play::StandCause;
use crate::player_data::{Item, StandAppearance};
use crate::registry::CollisionBox;

mod damage;
mod motion;
mod projectiles;
mod saved;
pub(super) use saved::SLOTS;
mod use_stand;
pub(super) use use_stand::equip_sound;

pub(super) const ID: &str = "minecraft:armor_stand";
const HEIGHT: f64 = 1.975f32 as f64;

#[derive(Clone, Debug)]
pub(in crate::play) struct ArmorStand {
    pub id: i32,
    pub uuid: [u8; 16],
    pub pose: EntityPose,
    pub name: Option<String>,
    pub(super) name_component: Option<(String, crate::nbt::Tag)>,
    pub appearance: StandAppearance,
    pub equipment: Arc<[Option<Item>; 6]>,
    pub wobble: u32,
    pub command_swing: crate::commands::view::SwingState,
    pub(super) persistent_data: crate::auxiliary::PersistentData,
    pub(super) scoreboard_tags: crate::auxiliary::EntityTags,
    pub(super) waypoint: crate::protocol::waypoint::Icon,
    pub health: f32,
    pub fire_ticks: i16,
    pub glowing: bool,
    pub silent: bool,
    pub invulnerable: bool,
    pub(super) ticks: i32,
    pub(super) portal_cooldown: i32,
    last_hit: i64,
    pub(super) java_nbt: store::JavaNbt,
}

impl ArmorStand {
    pub(in crate::play) fn name_tag(&self) -> Option<crate::nbt::Tag> {
        super::plugin_entities::name_tag(self.name.as_deref(), &self.name_component)
    }

    pub(super) fn contact_actor(&self) -> crate::play::PlateEntity {
        crate::play::PlateEntity::Stand(Box::new(crate::play::PickTarget::Stand {
            id: self.id,
            uuid: self.uuid,
            pose: self.pose,
            health: self.health,
            fire: self.fire_ticks,
            appearance: self.appearance,
            equipment: self.equipment.clone(),
        }))
    }

    pub(super) fn new(id: i32, pose: EntityPose) -> io::Result<Self> {
        pose.validate()?;
        let mut uuid = [0; 16];
        getrandom::fill(&mut uuid).map_err(io::Error::other)?;
        uuid[6] = (uuid[6] & 15) | 64;
        uuid[8] = (uuid[8] & 63) | 128;
        Ok(Self {
            id,
            uuid,
            pose,
            name: None,
            name_component: None,
            ticks: 0,
            portal_cooldown: 0,
            last_hit: 0,
            java_nbt: Default::default(),
            wobble: 0,
            command_swing: Default::default(),
            persistent_data: Default::default(),
            scoreboard_tags: Default::default(),
            waypoint: Default::default(),
            health: 20.,
            fire_ticks: 0,
            glowing: false,
            silent: false,
            invulnerable: false,
            appearance: StandAppearance::default(),
            equipment: Arc::new(Default::default()),
        })
    }

    pub(super) fn in_level(&self, id: i32, pose: EntityPose) -> Self {
        let mut stand = self.clone();
        stand.id = id;
        stand.pose = pose;
        stand.wobble = 0;
        stand.last_hit = 0;
        stand
    }

    fn bounds([x, y, z]: [f64; 3]) -> CollisionBox {
        CollisionBox {
            min: [x - 0.25, y, z - 0.25],
            max: [x + 0.25, y + HEIGHT, z + 0.25],
        }
    }

    pub(super) fn body(&self) -> CollisionBox {
        let [x, y, z] = self.pose.pos;
        let scale = if self.appearance.marker() {
            0.
        } else if self.appearance.small() {
            0.5
        } else {
            1.
        };
        let radius = 0.25 * scale;
        CollisionBox {
            min: [x - radius, y, z - radius],
            max: [x + radius, y + HEIGHT * scale, z + radius],
        }
    }

    fn stack(&self) -> io::Result<Item> {
        let mut item = Item::new(ID, 1)?;
        if let Some(name) = self.name_tag() {
            item.insert_patch_component(crate::anvil::CUSTOM_NAME, name);
        }
        Ok(item)
    }

    fn equipment_drops(&self) -> Vec<Item> {
        self.equipment
            .iter()
            .flatten()
            .filter(|item| item.enchantment("vanishing_curse") == 0)
            .cloned()
            .collect()
    }

    pub(super) fn validate(&self, registry: &RegistrySnapshot) -> io::Result<()> {
        crate::menu::metadata(registry, &self.stack()?)?;
        for (index, item) in self.equipment.iter().enumerate() {
            let Some(item) = item else { continue };
            let meta = crate::menu::metadata(registry, item)?;
            if item.count != 1 || (index >= 2 && meta.equipment_slot != Some(index as u8)) {
                return Err(invalid("invalid armor stand slot"));
            }
        }
        Ok(())
    }
}

#[derive(Clone, Copy)]
pub(in crate::play) enum StandAction {
    Place {
        clicked: [i32; 3],
        face: u8,
        yaw: f32,
    },
    Use {
        i: i32,
        y: f64,
    },
    Hit {
        i: i32,
        damage: f32,
        reach: f64,
        may_build: bool,
    },
}

pub(in crate::play) enum StandReply {
    Pass,
    Denied,
    Cancelled,
    Handled,
    Swap(Option<Item>),
}

impl World {
    pub(in crate::play) fn armor_stands(&self, view: TrackingView<'_>) -> Vec<ArmorStand> {
        let Some(sim) = self.mobs.get() else {
            return Vec::new();
        };
        let stands = sim.stands.lock().unwrap();
        if stands.is_empty() {
            return Vec::new();
        }
        view.grid()
            .filter_map(|key| stands.get(&key))
            .flatten()
            .cloned()
            .collect()
    }
}
