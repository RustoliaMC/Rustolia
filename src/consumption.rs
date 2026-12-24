//! Timed EAT and DRINK use of ordinary vanilla stacks. The player owner
//! holds the active use, supplies the current hand each tick and applies
//! nutrition only after finish succeeds. Effect-bearing consumables stay
//! unavailable until the corresponding effects can run.
pub mod chorus;
pub(crate) mod custom;
pub(crate) mod drink;
pub mod ominous;
use crate::brewing::{Brewing, Effect};
use crate::crafting::stew::StewEffect;
use crate::effects::{ActiveEffects, Event, Kind};
use crate::menu;
use crate::player_data::Item;
use crate::protocol::{invalid, put_varint};
use crate::random::RandomSource;
use crate::registry::RegistrySnapshot;
use ominous::OminousBottle;
use serde::Deserialize;
use std::collections::{HashMap, HashSet};
use std::fs::File;
use std::io::{self, Read};
use std::path::Path;
use std::time::Duration;

pub const VANILLA_CONSUMABLES: &str = "target/registry/consumption.json";

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Hand {
    Main,
    Off,
}
impl Hand {
    /// LivingEntity stops use by clearing only IS_USING. A fresh start
    /// updates both use bits and preserves unrelated flags such as spin.
    pub fn living_flags(self, previous: u8, active: bool) -> u8 {
        if !active {
            previous & !1
        } else {
            (previous & !3) | if self == Self::Main { 1 } else { 3 }
        }
    }
}

/// Body of ClientboundSetEntityDataPacket (protocol 777 ID 101) for
/// DATA_LIVING_ENTITY_FLAGS.
pub fn flags_packet(entity_id: i32, flags: u8) -> Vec<u8> {
    let mut data = Vec::with_capacity(9);
    put_varint(&mut data, entity_id as u32 as usize);
    data.extend([8, 0, flags, 0xff]);
    data
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Animation {
    Eat,
    Drink,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Consumable {
    pub ticks: i32,
    pub animation: Animation,
    pub sound: String,
    pub has_particles: bool,
    pub food: bool,
    pub nutrition: i32,
    /// Direct FoodProperties saturation points. No further modifier applies.
    pub saturation: f32,
    pub can_always_eat: bool,
    pub remainder: Option<Item>,
    max_stack: u8,
    ominous: Option<OminousBottle>,
    operation: Option<Operation>,
    steps: Vec<custom::Step>,
}

impl Consumable {
    pub fn can_consume(&self, food_level: i32, creative: bool) -> bool {
        !self.food || creative || self.can_always_eat || food_level < 20
    }

    pub fn should_emit(&self, remaining: i32) -> bool {
        self.ticks.saturating_sub(remaining) > (self.ticks as f32 * 0.21875) as i32
            && remaining % 4 == 0
    }

    fn accepts(&self, stack: &Item) -> bool {
        stack
            .stack_size(self.max_stack)
            .is_some_and(|limit| (1..=limit).contains(&stack.count))
            && menu::supported(stack)
            && (stack.components().get("minecraft:damage").is_none()
                || stack.components().get(custom::USE).is_some())
    }
}

#[derive(Debug)]
pub struct Consumables {
    chorus: Option<std::sync::Arc<chorus::Chorus>>,
    supported: HashMap<String, Consumable>,
    unavailable: Vec<String>,
}

impl Consumables {
    pub fn chorus(&self) -> Option<std::sync::Arc<chorus::Chorus>> {
        self.chorus.clone()
    }
    pub fn len(&self) -> usize {
        self.supported.len()
    }
    pub fn is_empty(&self) -> bool {
        self.supported.is_empty()
    }
    pub fn unavailable(&self) -> &[String] {
        &self.unavailable
    }

    pub fn get(&self, stack: &Item) -> Option<&Consumable> {
        if stack.components().get(custom::removal::NO_USE).is_some()
            || stack.components().get(custom::removal::NO_FOOD).is_some()
        {
            return None;
        }
        self.supported
            .get(&stack.id)
            .filter(|entry| entry.accepts(stack))
    }

    pub fn start(
        &self,
        hand: Hand,
        stack: &Item,
        food_level: i32,
        creative: bool,
    ) -> Option<ActiveUse> {
        self.start_with_brewing(hand, stack, food_level, creative, None)
    }

    /// Effect-bearing drinks require the same potion table as brewing.
    /// Unsupported effects leave the held stack untouched.
    pub fn start_with_brewing(
        &self,
        hand: Hand,
        stack: &Item,
        food_level: i32,
        creative: bool,
        brewing: Option<&Brewing>,
    ) -> Option<ActiveUse> {
        let stew = match stack.components().get(crate::crafting::stew::COMPONENT) {
            None => Vec::new(),
            Some(value) => StewEffect::parse_all(value, None)?,
        };
        let entry = custom::resolve(self.supported.get(&stack.id).cloned(), stack)?;
        let mut potion = if stack.components().get(crate::brewing::CONTENTS).is_some() {
            drink::Bottle::effects(stack, brewing)?
        } else {
            Vec::new()
        };
        let components = stack.components();
        let ominous_amplifier = stack.ominous_amplifier();
        let mut effects = Vec::new();
        let mut listeners = Vec::new();
        // The effective component map visits patch entries in order, then
        // visits prototype components that are untouched by the patch.
        for (key, _) in components.iter() {
            if *key == crate::brewing::CONTENTS && !potion.is_empty() {
                listeners.push(Listener::Potion(potion.len()));
                effects.append(&mut potion);
            } else if *key == crate::crafting::stew::COMPONENT && !stew.is_empty() {
                listeners.push(Listener::Stew(stew.len()));
                effects.extend(stew.iter().copied().map(StewEffect::effect));
            } else if *key == Item::OMINOUS_AMPLIFIER && let Some(amplifier) = ominous_amplifier {
                listeners.push(Listener::Omen);
                effects.push(OminousBottle::effect(amplifier));
            } else if *key == custom::FOOD && entry.food {
                listeners.push(Listener::Food);
            }
        }
        if entry.food && components.get(custom::FOOD).is_none() {
            listeners.push(Listener::Food);
        }
        if components.get(Item::OMINOUS_AMPLIFIER).is_none()
            && let Some(amplifier) = ominous_amplifier
        {
            listeners.push(Listener::Omen);
            effects.push(OminousBottle::effect(amplifier));
        }
        if !entry.accepts(stack) {
            return None;
        }
        if !entry.can_consume(food_level, creative) {
            return None;
        }
        Some(ActiveUse {
            hand,
            id: stack.id.clone(),
            stew,
            listeners,
            effects,
            initial_ticks: entry.ticks,
            remaining: entry.ticks,
            components: stack.components().clone(),
            entry,
            cancelled: false,
        })
    }

    /// LivingEntity.completeUsingItem finishes a listener's substitute
    /// immediately. The original hand already passed the hunger and time
    /// checks. Plain blocks and air have no consume action or nutrition.
    pub(crate) fn finish_substitute(
        &self,
        hand: Hand,
        stack: &mut Option<Item>,
        creative: bool,
        brewing: Option<&Brewing>,
    ) -> io::Result<Option<Consumed>> {
        let Some(item) = stack.as_ref() else {
            return Ok(None);
        };
        if item.components().get(custom::removal::NO_USE).is_some() {
            return Ok(None);
        }
        if self.unavailable.contains(&item.id) && item.components().get(custom::USE).is_none() {
            return Err(invalid("unsupported consume event item"));
        }
        if !self.supported.contains_key(&item.id) && item.components().get(custom::USE).is_none() {
            return Ok(None);
        }
        let mut active = self
            .start_with_brewing(hand, item, 0, creative, brewing)
            .ok_or_else(|| invalid("invalid consume event substitute"))?;
        active.remaining = 0;
        active
            .finish(stack, creative)
            .map(Some)
            .ok_or_else(|| invalid("consume event substitute no longer matches"))
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Consumed {
    pub chorus: bool,
    pub ominous: Option<OminousBottle>,
    pub effects: Vec<Effect>,
    pub(crate) listeners: Vec<Listener>,
    operation: Option<Operation>,
    pub(crate) steps: Vec<custom::Step>,
    pub food: bool,
    pub nutrition: i32,
    pub saturation: f32,
    pub animation: Animation,
    pub sound: String,
    pub has_particles: bool,
    /// Extra container to give to the player. If the consumed item was the
    /// last one, its container has already replaced it in the hand.
    pub remainder: Option<Item>,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum Listener {
    Potion(usize),
    Stew(usize),
    Omen,
    Food,
}

impl Listener {
    pub(crate) fn effect_count(self) -> usize {
        match self {
            Self::Potion(count) | Self::Stew(count) => count,
            Self::Omen => 1,
            Self::Food => 0,
        }
    }
}

pub(crate) enum UseEffects {
    Apply(Vec<Effect>),
    Remove(Vec<String>),
    Clear,
}

impl Consumed {
    /// Drain effects scheduled before the FoodProperties listener.
    pub fn before_food(&mut self, active: &mut ActiveEffects) -> io::Result<Vec<Event>> {
        let Some(food) = self.listeners.iter().position(|listener| *listener == Listener::Food) else {
            return Ok(Vec::new());
        };
        let count: usize = self.listeners.drain(..food).map(Listener::effect_count).sum();
        active.drink(&self.effects.drain(..count).collect::<Vec<_>>())
    }

    /// Draw once per ApplyStatusEffectsConsumeEffect, even for a guaranteed
    /// application. A listener veto of any one effect never rerolls the rest.
    pub(crate) fn take_effects(&mut self, random: &mut impl RandomSource) -> UseEffects {
        match self.operation.take() {
            Some(Operation::Apply {
                probability,
                effects,
            }) => UseEffects::Apply(if random.next_float() < probability {
                effects
            } else {
                Vec::new()
            }),
            Some(Operation::Clear) => UseEffects::Clear,
            Some(Operation::Remove { effects }) => UseEffects::Remove(effects),
            None => UseEffects::Apply(std::mem::take(&mut self.effects)),
        }
    }

    pub fn apply_effects(
        mut self,
        active: &mut ActiveEffects,
        random: &mut impl RandomSource,
    ) -> io::Result<Vec<Event>> {
        let mut events = active.drink(&std::mem::take(&mut self.effects))?;
        events.extend(match self.take_effects(random) {
            UseEffects::Apply(effects) => active.drink(&effects)?,
            UseEffects::Clear => active.clear(),
            UseEffects::Remove(effects) => effects
                .iter()
                .filter_map(|name| active.remove(Kind::lookup(name)?))
                .collect(),
        });
        for step in self.steps {
            match step {
                custom::Step::Apply(effects, chance) => {
                    if random.next_float() < chance {
                        for effect in effects {
                            events.extend(active.give(effect.kind, effect.current())?);
                        }
                    }
                }
                custom::Step::Remove(kinds) => {
                    events.extend(kinds.into_iter().filter_map(|kind| active.remove(kind)));
                }
                custom::Step::Clear => events.extend(active.clear()),
                // The live owner handles these non-status operations.
                custom::Step::Sound(_) | custom::Step::Teleport(..) => (),
            }
        }
        Ok(events)
    }
}

// A tagged enum buffers the field before deserializing it. With
// serde_json/arbitrary_precision decimal tokens can then arrive as a
// Number map, while direct f32 fields would use the JSON float parser.
fn probability<'de, D: serde::Deserializer<'de>>(input: D) -> Result<f32, D::Error> {
    let number = serde_json::Number::deserialize(input)?;
    number.as_str().parse().map_err(serde::de::Error::custom)
}

#[derive(Clone, Debug, Deserialize, PartialEq)]
#[serde(tag = "action", rename_all = "lowercase", deny_unknown_fields)]
enum Operation {
    Apply {
        #[serde(deserialize_with = "probability")]
        probability: f32,
        effects: Vec<Effect>,
    },
    Clear,
    Remove {
        effects: Vec<String>,
    },
}

impl Operation {
    fn valid(&self, registry: &RegistrySnapshot) -> bool {
        let known = |id: &str| {
            Kind::lookup(id).is_some() && registry.id("minecraft:mob_effect", id).is_some()
        };
        match self {
            Self::Clear => true,
            Self::Remove { effects } => {
                (1..=16).contains(&effects.len()) && effects.iter().all(|name| known(name))
            }
            Self::Apply {
                probability,
                effects,
            } => {
                (0.0..=1.0).contains(probability)
                    && (1..=16).contains(&effects.len())
                    && effects.iter().all(|e| {
                        known(&e.effect) && !e.instant && (1..=72000).contains(&e.duration)
                    })
            }
        }
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum UseTick {
    Cancelled,
    /// Emit consumption audio and, when enabled, five item particles.
    Using {
        emit: bool,
    },
    Complete,
}

#[derive(Debug)]
pub struct ActiveUse {
    stew: Vec<StewEffect>,
    listeners: Vec<Listener>,
    effects: Vec<Effect>,
    hand: Hand,
    id: String,
    components: crate::nbt::Compound,
    entry: Consumable,
    initial_ticks: i32,
    remaining: i32,
    cancelled: bool,
}

impl ActiveUse {
    /// LivingEntity refreshes the active stack on each tick when its item
    /// type still matches. A component change affects the resulting food,
    /// potion, effects and container without restarting the use timer.
    pub(crate) fn refresh_stack(
        &mut self,
        table: &Consumables,
        item: &Item,
        brewing: Option<&Brewing>,
    ) {
        if self.cancelled || self.id != item.id || self.components == *item.components() {
            return;
        }
        // Hunger was already checked on startUsingItem. Keep the original
        // duration for Paper's wall-clock deadline, even for a faster item.
        let Some(mut updated) = table.start_with_brewing(self.hand, item, 0, false, brewing) else {
            self.cancel();
            return;
        };
        updated.remaining = self.remaining;
        updated.initial_ticks = self.initial_ticks;
        *self = updated;
    }

    pub(crate) fn elapsed_for(&self, item: &Item) -> Option<i32> {
        (item.id == self.id).then_some(self.entry.ticks.saturating_sub(self.remaining))
    }

    pub fn hand(&self) -> Hand {
        self.hand
    }
    pub(crate) fn set_remaining(&mut self, ticks: i32) {
        self.remaining = ticks.clamp(0, self.entry.ticks);
        self.initial_ticks = self.remaining;
    }

    pub fn remaining(&self) -> i32 {
        self.remaining
    }
    pub fn consumable(&self) -> &Consumable {
        &self.entry
    }
    pub fn animation(&self) -> Animation {
        self.entry.animation
    }

    /// Paper retracts client-predicted effects on a consume event veto.
    /// The server's own active effects are preserved and sent afterwards.
    pub fn veto_removal(&self) -> Option<Kind> {
        self.veto_removals().next()
    }

    pub(crate) fn veto_removals(&self) -> impl Iterator<Item = Kind> + '_ {
        self.listeners.iter().flat_map(|listener| {
            let omen = (*listener == Listener::Omen).then_some(Kind::BadOmen);
            let stew = if matches!(listener, Listener::Stew(_)) {
                self.stew.as_slice()
            } else {
                &[]
            };
            omen.into_iter().chain(stew.iter().map(|effect| effect.kind))
        })
    }

    pub fn cancel(&mut self) {
        self.cancelled = true;
        self.remaining = 0;
    }

    /// Protocol 777 action codes for RELEASE_USE_ITEM and
    /// SWAP_ITEM_WITH_OFFHAND. Other actions revalidate on the next tick.
    pub fn on_action(&mut self, code: i32) -> bool {
        if matches!(code, 6 | 7) {
            self.cancel();
        }
        self.cancelled
    }

    fn matches(&self, current: Option<&Item>) -> bool {
        !self.cancelled
            && current.is_some_and(|item| {
                item.id == self.id
                    && item.components() == &self.components
                    && self.entry.accepts(item)
            })
    }

    pub fn tick_hand(&mut self, hand: Hand, current: Option<&Item>) -> UseTick {
        if hand != self.hand {
            self.cancel();
        }
        self.tick(current)
    }

    /// Advance one game tick with no wall-clock lag compensation.
    pub fn tick(&mut self, current: Option<&Item>) -> UseTick {
        self.tick_with_elapsed(current, Duration::ZERO)
    }

    /// Paper additionally completes FOOD after strictly more than the total
    /// duration plus one 50 ms tick has elapsed since use started.
    pub fn tick_with_elapsed(&mut self, current: Option<&Item>, elapsed: Duration) -> UseTick {
        if !self.matches(current) {
            self.cancel();
            return UseTick::Cancelled;
        }
        if self.remaining == 0 {
            return UseTick::Complete;
        }
        let emit = self.entry.should_emit(self.remaining);
        self.remaining -= 1;
        let timeout = Duration::from_millis((self.initial_ticks as u64 + 1) * 50);
        if self.remaining == 0 || self.entry.food && elapsed > timeout {
            self.remaining = 0;
            UseTick::Complete
        } else {
            UseTick::Using { emit }
        }
    }

    /// Consuming this token prevents a duplicate payout. Check the current
    /// stack again at completion, allowing a changed count of the same item.
    pub fn finish(self, stack: &mut Option<Item>, creative: bool) -> Option<Consumed> {
        if self.remaining != 0 || !self.matches(stack.as_ref()) {
            return None;
        }
        let mut extra = None;
        if !creative {
            let held = stack.as_mut()?;
            held.count -= 1;
            if held.count == 0 {
                *stack = self.entry.remainder;
            } else {
                extra = self.entry.remainder;
            }
        }
        Some(Consumed {
            chorus: self.id == chorus::CHORUS_FRUIT && self.components.get(custom::USE).is_none(),
            ominous: self
                .entry
                .ominous
                .filter(|_| self.components.get(custom::USE).is_none()),
            listeners: self.listeners,
            effects: self.effects,
            operation: self.entry.operation,
            steps: self.entry.steps,
            food: self.entry.food,
            nutrition: self.entry.nutrition,
            saturation: self.entry.saturation,
            animation: self.entry.animation,
            sound: self.entry.sound,
            has_particles: self.entry.has_particles,
            remainder: extra,
        })
    }
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Dump {
    format: u32,
    protocol: u32,
    data_version: u32,
    entries: Vec<Entry>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Entry {
    id: String,
    ticks: i32,
    animation: Animation,
    sound: String,
    particles: bool,
    nutrition: Option<i32>,
    saturation: Option<f32>,
    can_always_eat: Option<bool>,
    remainder: Option<Remainder>,
    unsupported: bool,
    operation: Option<Operation>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Remainder {
    id: String,
    count: u8,
}

impl Consumables {
    pub fn load(path: impl AsRef<Path>, registry: &RegistrySnapshot) -> io::Result<Self> {
        const LIMIT: u64 = 1024 * 1024;
        let mut bytes = Vec::new();
        File::open(path)?.take(LIMIT + 1).read_to_end(&mut bytes)?;
        if bytes.len() as u64 > LIMIT {
            return Err(invalid("oversized consumption snapshot"));
        }
        let dump: Dump = serde_json::from_slice(&bytes)?;
        if dump.format != 2
            || dump.protocol != registry.protocol_version()
            || dump.data_version != registry.data_version()
        {
            return Err(invalid("incompatible consumption snapshot"));
        }
        let mut supported = HashMap::new();
        let mut chorus = None;
        let mut unavailable = Vec::new();
        let mut seen = HashSet::new();
        let meta = |name: &str| {
            registry
                .id("minecraft:item", name)
                .and_then(|id| registry.item_metadata(id))
                .filter(|_| name != "minecraft:air")
                .ok_or_else(|| invalid("unknown consumable or remainder item"))
        };
        for entry in dump.entries {
            let item = meta(&entry.id)?;
            if !seen.insert(entry.id.clone())
                || !(0..=72000).contains(&entry.ticks)
                || entry.sound.is_empty()
                || entry
                    .operation
                    .as_ref()
                    .is_some_and(|op| !op.valid(registry) || entry.id == "minecraft:potion")
            {
                return Err(invalid("duplicate or invalid consumable"));
            }
            let (food, nutrition, saturation, can_always_eat) =
                match (entry.nutrition, entry.saturation, entry.can_always_eat) {
                    (None, None, None) => (false, 0, 0., false),
                    (Some(n), Some(s), Some(always)) if n >= 0 && s.is_finite() && s >= 0. => {
                        (true, n, s, always)
                    }
                    _ => return Err(invalid("invalid consumable food properties")),
                };
            let remainder = if let Some(excess) = entry.remainder {
                let info = meta(&excess.id)?;
                if !info.enabled || excess.count > info.max_stack_size {
                    return Err(invalid("invalid use remainder"));
                }
                Some(Item::new(&excess.id, excess.count)?)
            } else {
                None
            };
            let mut consumable = Consumable {
                ominous: None,
                ticks: entry.ticks,
                animation: entry.animation,
                sound: entry.sound,
                has_particles: entry.particles,
                food,
                nutrition,
                saturation,
                can_always_eat,
                remainder,
                max_stack: item.max_stack_size,
                operation: entry.operation,
                steps: Vec::new(),
            };
            // Format 2 marks non-status actions as unsupported. Only the
            // pinned default fruit has a separate random teleport handler.
            if entry.id == chorus::CHORUS_FRUIT && item.enabled {
                if !food
                    || !can_always_eat
                    || consumable.operation.is_some()
                    || consumable.ticks != 32
                {
                    return Err(invalid("unexpected chorus fruit components"));
                }
                chorus = Some(std::sync::Arc::new(chorus::Chorus::new(registry)?));
                supported.insert(entry.id, consumable);
            } else if entry.id == ominous::OMINOUS_BOTTLE && item.enabled {
                // Format 2 cannot express a stack listener followed by a
                // sound. Never fall through to a no-op drink or a custom
                // replacement action for this item.
                if !entry.unsupported {
                    return Err(invalid("missing ominous bottle listener"));
                }
                consumable.ominous = Some(OminousBottle::new(registry, &consumable)?);
                supported.insert(entry.id, consumable);
            } else if entry.unsupported || !item.enabled {
                unavailable.push(entry.id);
            } else {
                supported.insert(entry.id, consumable);
            }
        }
        if supported.is_empty() {
            return Err(invalid("empty consumption snapshot"));
        }
        Ok(Self {
            chorus,
            supported,
            unavailable,
        })
    }
}

#[test]
fn lane_b_food_dispatches_all_present_listeners_in_order() -> io::Result<()> {
    let registry = RegistrySnapshot::load(crate::registry::VANILLA_SNAPSHOT)?;
    let consumables = Consumables::load(VANILLA_CONSUMABLES, &registry)?;
    let mut stack = Item::new("minecraft:apple", 1)?;
    stack.set_ominous_amplifier(2)?;
    stack.set_stew_effects(vec![StewEffect::new("minecraft:night_vision", 100).unwrap()]);
    let mut potion = drink::Bottle::default();
    potion.effects.push(crate::effects::Instance::visible(Kind::Speed, 100, 0));
    stack.set_use_component(crate::brewing::CONTENTS, potion.fields());
    stack.set_potion_scale(0.5);
    let active = consumables.start(Hand::Main, &stack, 19, false).unwrap();
    assert_eq!(active.listeners, [Listener::Omen, Listener::Stew(1), Listener::Potion(1), Listener::Food]);
    assert_eq!(active.effects[0].effect, Kind::BadOmen.name());
    assert_eq!(active.effects[0].amplifier, 2);
    assert_eq!(active.effects[0].duration, 120_000);
    assert_eq!(active.effects[1].effect, Kind::NightVision.name());
    assert_eq!(active.effects[2].effect, Kind::Speed.name());
    assert_eq!(active.effects[2].duration, 50);
    assert!(active.entry.ominous.is_none());
    assert!(consumables.start(Hand::Main, &stack, 20, false).is_none());

    let mut patched = Item::new("minecraft:apple", 1)?;
    patched.set_ominous_amplifier(2)?;
    patched.set_use_component(custom::FOOD, [
        ("nutrition", crate::nbt::Tag::Int(2)),
        ("saturation", crate::nbt::Tag::Float(1.0f32.to_bits())),
    ].into_iter().collect());
    patched.set_stew_effects(vec![StewEffect::new("minecraft:night_vision", 100).unwrap()]);
    let active = consumables.start(Hand::Main, &patched, 19, false).unwrap();
    assert_eq!(active.listeners, [Listener::Omen, Listener::Food, Listener::Stew(1)]);

    let mut bottle = Item::new(ominous::OMINOUS_BOTTLE, 1)?;
    bottle.remove_use_component(custom::removal::NO_OMINOUS_AMPLIFIER, false);
    let active = consumables.start(Hand::Main, &bottle, 20, false).unwrap();
    assert!(active.effects.is_empty());
    assert!(active.entry.ominous.is_some());
    Ok(())
}
