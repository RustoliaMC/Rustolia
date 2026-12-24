//! CopperGolem's two persistent properties. The selected container, path
//! and opener lease are local to this loaded incarnation of the mob.
use super::{Brain, Mob};
use crate::nbt::{Compound, Tag};
use crate::player_data::Item;
use crate::protocol::invalid;
use crate::random::RandomSource;
use std::io;
use std::sync::Arc;
use std::sync::atomic::AtomicBool;

const WEATHER: [&str; 4] = ["unaffected", "exposed", "weathered", "oxidized"];

#[derive(Clone, Debug, Default)]
pub(crate) struct CopperGolem {
    pub weather: u8,
    pub next_weather_age: i64,
    last_lightning: Option<i32>,
    pub held: Option<Item>,
    pub action: u8,
    pub waiting: bool,
    pub target: Option<[i32; 3]>,
    pub cooldown: i32,
    pub progress: i32,
    pub travel: i32,
    pub visited: Vec<[i32; 3]>,
    pub unreachable: Vec<[i32; 3]>,
    pub expires: i32,
    // Cloning a snapshot must not create additional chest viewers.
    pub lids: Option<Arc<[Arc<AtomicBool>]>>,
}

impl CopperGolem {
    pub(super) fn new(brain: &mut Brain) -> Self {
        let mut random = brain.rng();
        let cooldown = 60 + random.next_bounded(40);
        brain.random = random.state().seed;
        Self {
            next_weather_age: -1,
            cooldown,
            ..Self::default()
        }
    }

    /// Returns true when canTurnToStatue must run. It checks for air
    /// before drawing from the level random, including on reactivation.
    pub(crate) fn weather_tick(&mut self, now: i64, random: &mut impl RandomSource) -> bool {
        match self.next_weather_age {
            -2 => (),
            -1 => {
                self.next_weather_age =
                    now.wrapping_add(i64::from(random.next_int_inclusive(504_000, 552_000)))
            }
            _ if self.weather == 3 => return true,
            at if now >= at => {
                self.weather += 1;
                self.next_weather_age = if self.weather == 3 {
                    0
                } else {
                    at.wrapping_add(i64::from(random.next_int_inclusive(504_000, 552_000)))
                };
            }
            _ => (),
        }
        false
    }

    pub(crate) fn struck_by_lightning(&mut self, bolt: i32) -> bool {
        if self.last_lightning == Some(bolt) || self.next_weather_age == -2 || self.weather == 0 {
            return false;
        }
        self.last_lightning = Some(bolt);
        self.weather -= 1;
        self.next_weather_age = -1;
        true
    }

    pub(crate) fn stop(&mut self) {
        self.action = 0;
        self.waiting = false;
        self.target = None;
        self.progress = 0;
        self.travel = 0;
        self.lids = None;
    }

    pub(crate) fn reset_search(&mut self) {
        self.stop();
        self.visited.clear();
        self.unreachable.clear();
        self.expires = 0;
    }
}

impl Mob {
    pub(super) fn save_copper(&self, tag: &mut Compound) {
        let Some(state) = &self.copper else { return };
        tag.insert(
            "weather_state",
            Tag::String(WEATHER[state.weather as usize].into()),
        );
        tag.insert("next_weather_age", Tag::Long(state.next_weather_age));
        let mut equipment = Compound::new();
        let mut chances = Compound::new();
        for (name, item) in [
            ("mainhand", state.held.as_ref()),
            ("saddle", self.saddle.as_ref()),
        ] {
            if let Some(stack) = item {
                equipment.insert(name, stack.compound(None));
                chances.insert(name, Tag::Float(2f32.to_bits()));
            }
        }
        if !equipment.is_empty() {
            tag.insert("equipment", Tag::Compound(equipment));
            tag.insert("drop_chances", Tag::Compound(chances));
        }
    }

    pub(super) fn load_copper(&mut self, tag: &Compound) -> io::Result<()> {
        let state = self
            .copper
            .as_mut()
            .ok_or_else(|| invalid("missing copper golem"))?;
        state.weather = match tag.get("weather_state") {
            None => 0,
            Some(Tag::String(stage)) => WEATHER
                .iter()
                .position(|&v| *stage == v)
                .ok_or_else(|| invalid("invalid weather state"))?
                as u8,
            _ => return Err(invalid("invalid weather state")),
        };
        state.next_weather_age = match tag.get("next_weather_age") {
            None => -1,
            Some(Tag::Long(t)) => *t,
            _ => return Err(invalid("invalid copper golem weather time")),
        };
        if let Some(Tag::Compound(slots)) = tag.get("equipment") {
            for (slot, stack) in slots.iter() {
                let Tag::Compound(stack) = stack else {
                    return Err(invalid("invalid copper golem item"));
                };
                let item = Item::parse(stack)?;
                match slot.to_string_lossy().as_str() {
                    "mainhand" if item.count <= 16 => state.held = Some(item),
                    "saddle" if item.id == "minecraft:poppy" && item.count == 1 => {
                        self.saddle = Some(item);
                        self.saddle_drop = true;
                    }
                    _ => return Err(invalid("invalid copper golem equipment")),
                }
            }
        }
        let mut saved = Compound::new();
        self.save_copper(&mut saved);
        if tag.get("equipment") != saved.get("equipment")
            || tag.get("drop_chances") != saved.get("drop_chances")
        {
            return Err(invalid("unsupported copper golem equipment"));
        }
        Ok(())
    }
}

#[test]
fn lightning_deoxidizes_unwaxed_copper_once_per_bolt() {
    let mut copper = CopperGolem {
        weather: 3,
        next_weather_age: -2,
        ..Default::default()
    };
    assert!(!copper.struck_by_lightning(1));
    assert_eq!((copper.weather, copper.next_weather_age), (3, -2));
    copper.next_weather_age = 9000;
    assert!(copper.struck_by_lightning(2));
    assert!(!copper.struck_by_lightning(2));
    assert_eq!((copper.weather, copper.next_weather_age), (2, -1));
    assert!(copper.struck_by_lightning(3));
    assert_eq!(copper.weather, 1);
}
