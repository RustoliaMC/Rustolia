use super::*;
use crate::item_components_crafting::component::Stab;
use std::collections::HashMap;
use std::sync::{LazyLock, Mutex};

#[derive(Clone, Default)]
pub(in crate::play::game) struct Weapon {
    pub cause: Option<&'static str>,
    pub breach: u8,
    pub fire_aspect: u8,
    pub disable_blocking_seconds: f32,
    pub name: Option<crate::chat::Component>,
}

impl Weapon {
    pub fn damage_type(&self) -> &'static str {
        self.cause.unwrap_or("player_attack")
    }

    pub fn changes_damage(&self) -> bool {
        self.cause.is_some() || self.breach > 0 || self.fire_aspect > 0
    }
}

type Key = (usize, i32, i32);
type Offered = (Weapon, Option<Stab>);
static IN_FLIGHT: LazyLock<Mutex<HashMap<Key, Offered>>> = LazyLock::new(Mutex::default);

fn key(world: &World, hit: &world::Hit) -> Key {
    (Arc::as_ptr(&world.live) as usize, hit.player, hit.entity)
}

// An attacker waits for the receipt before it can send another primary hit.
// The recipient snapshots the weapon before trying to claim that hit.
pub(super) struct Offer(Key);

impl Offer {
    pub(super) fn new(world: &World, hit: &world::Hit, weapon: Weapon) -> Self {
        Self::offer(world, hit, weapon, None)
    }

    fn offer(world: &World, hit: &world::Hit, weapon: Weapon, stab: Option<Stab>) -> Self {
        let key = key(world, hit);
        IN_FLIGHT.lock().unwrap().insert(key, (weapon, stab));
        Self(key)
    }
}

impl Drop for Offer {
    fn drop(&mut self) {
        IN_FLIGHT.lock().unwrap().remove(&self.0);
    }
}

pub(in crate::play::game) fn received(world: &World, request: &roster::combat::Request) -> Offered {
    if request.swept() {
        return Offered::default();
    }
    IN_FLIGHT
        .lock()
        .unwrap()
        .get(&key(world, &request.hit))
        .cloned()
        .unwrap_or_default()
}

impl Player {
    pub(in crate::play::game) fn charged_player_stab(
        &mut self,
        session: &mut Session<'_>,
        mut hit: world::Hit,
        item: &Item,
        stab: Stab,
    ) -> io::Result<Option<[f64; 3]>> {
        if stab.deals_damage {
            hit.damage += melee_enchantment_damage(session.registry, item, true, None);
        }
        let weapon = Weapon {
            cause: Some("spear"),
            breach: item.enchantment("breach"),
            fire_aspect: item.enchantment("fire_aspect"),
            name: custom_name(item),
            disable_blocking_seconds: 0.,
        };
        let _offer = Offer::offer(session.world, &hit, weapon, Some(stab));
        let Some(pending) = session.slot.offer_hit(hit, self.pose.pos) else {
            return Ok(None);
        };
        Ok(self.await_hit(session, pending)?.map(|outcome| outcome.center))
    }
}

pub(in crate::play::game) fn custom_name(item: &Item) -> Option<crate::chat::Component> {
    let name = crate::chat::ComponentSerialization::from_nbt(
        item.components().get(crate::anvil::CUSTOM_NAME)?,
    )
    .ok()?;
    let mut display = crate::chat::Component::literal("[");
    display.append(name);
    display.append_text("]");
    Some(display)
}
