use super::*;
use std::collections::HashMap;
use std::sync::{LazyLock, Mutex};

#[derive(Clone, Default)]
pub(in crate::play::game) struct Weapon {
    pub cause: Option<&'static str>,
    pub breach: u8,
    pub fire_aspect: u8,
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
static IN_FLIGHT: LazyLock<Mutex<HashMap<Key, Weapon>>> = LazyLock::new(Mutex::default);

fn key(world: &World, hit: &world::Hit) -> Key {
    (Arc::as_ptr(&world.live) as usize, hit.player, hit.entity)
}

// An attacker waits for the receipt before it can send another primary hit.
// The recipient snapshots the weapon before trying to claim that hit.
pub(super) struct Offer(Key);

impl Offer {
    pub(super) fn new(world: &World, hit: &world::Hit, weapon: Weapon) -> Self {
        let key = key(world, hit);
        IN_FLIGHT.lock().unwrap().insert(key, weapon);
        Self(key)
    }
}

impl Drop for Offer {
    fn drop(&mut self) {
        IN_FLIGHT.lock().unwrap().remove(&self.0);
    }
}

pub(in crate::play::game) fn received(world: &World, request: &roster::combat::Request) -> Weapon {
    if request.swept() {
        return Weapon::default();
    }
    IN_FLIGHT
        .lock()
        .unwrap()
        .get(&key(world, &request.hit))
        .cloned()
        .unwrap_or_default()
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
