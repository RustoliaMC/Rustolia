//! AttributeInstance.Packed and permanent modifiers. Runtime equipment,
//! abilities and potion modifiers are supplied by the live entity only.
mod passives;
mod saved;

use crate::effects::{ActiveEffects, Kind};
use crate::protocol::{invalid, put_string, put_varint};
use crate::registry::RegistrySnapshot;
use std::{borrow::Cow, io, sync::Arc};

pub(crate) const REGISTRY: &str = "minecraft:attribute";
pub(crate) const OPERATIONS: [&str; 3] =
    ["add_value", "add_multiplied_base", "add_multiplied_total"];

pub(crate) fn identifier(raw: &str) -> Option<String> {
    let (namespace, path) = raw.split_once(':').unwrap_or(("minecraft", raw));
    let namespace = if namespace.is_empty() {
        "minecraft"
    } else {
        namespace
    };
    let valid =
        |b: u8| b.is_ascii_lowercase() || b.is_ascii_digit() || matches!(b, b'.' | b'_' | b'-');
    if path.is_empty()
        || raw.len() > 1024
        || !namespace.bytes().all(valid)
        || !path.bytes().all(|b| valid(b) || b == b'/')
    {
        return None;
    }
    Some(format!("{namespace}:{path}"))
}

macro_rules! keys {
    ($($k:ident => ($id:literal,$en:literal,$min:expr,$max:expr)),+ $(,)?) => {
        #[derive(Debug,Clone,Copy,PartialEq,Eq)]
        pub(crate) enum Key { $($k),+ }
        impl Key {
            const ALL: [Self; [$(Self::$k),+].len()] = [$(Self::$k),+];
            pub(crate) fn parse(s:&str)->Option<Self>{
                Some(match s.strip_prefix("minecraft:").unwrap_or(s){
                    $($id=>Self::$k,)+
                    _=>return None,
                })
            }
            pub(crate) fn id(self)->&'static str{match self {$(Self::$k=>concat!("minecraft:",$id),)+}}
            pub(crate) fn label(self)->&'static str{match self {$(Self::$k=>$en,)+}}
            fn clamp(self,value:f64)->f64{
                let (min,max)=match self{$(Self::$k=>($min,$max),)+};
                if value.is_nan(){min}else{value.clamp(min,max)}
            }
        }
    };
}

keys! {
    MaxHealth=>("max_health","Max Health",1.,1024.),
    MaxAbsorption=>("max_absorption","Max Absorption",0.,2048.),
    MovementSpeed=>("movement_speed","Speed",0.,1024.),
    FlyingSpeed=>("flying_speed","Flying Speed",0.,1024.),
    Follow=>("follow_range","Mob Follow Range",0.,2048.),
    Tempt=>("tempt_range","Temptation Range",0.,2048.),
    Reinforcement=>("spawn_reinforcements","Zombie Reinforcements",0.,1.),
    AttackDamage=>("attack_damage","Attack Damage",0.,2048.),
    AttackSpeed=>("attack_speed","Attack Speed",0.,1024.),
    Armor=>("armor","Armor",0.,30.),
    Toughness=>("armor_toughness","Armor Toughness",0.,20.),
    BlockRange=>("block_interaction_range","Block Interaction Range",0.,64.),
    EntityRange=>("entity_interaction_range","Entity Interaction Range",0.,64.),
    BreakSpeed=>("block_break_speed","Block Break Speed",0.,1024.),
    Efficiency=>("mining_efficiency","Mining Efficiency",0.,1024.),
    Submerged=>("submerged_mining_speed","Submerged Mining Speed",0.,20.),
    Luck=>("luck","Luck",-1024.,1024.),
    FallDamage=>("fall_damage_multiplier","Fall Damage Multiplier",0.,100.),
    SafeFall=>("safe_fall_distance","Safe Fall Distance",-1024.,1024.),
    Jump=>("jump_strength","Jump Strength",0.,32.),
    Gravity=>("gravity","Gravity",-1.,1.),
    Scale=>("scale","Scale",0.0625,16.),
    Step=>("step_height","Step Height",0.,10.),
    Knockback=>("attack_knockback","Attack Knockback",0.,5.),
    Resistance=>("knockback_resistance","Knockback Resistance",-2.,1.),
    Explosion=>("explosion_knockback_resistance","Explosion Knockback Resistance",0.,1.),
    Sweep=>("sweeping_damage_ratio","Sweeping Damage Ratio",0.,1.),
    Burning=>("burning_time","Burning Time",0.,1024.),
    Oxygen=>("oxygen_bonus","Oxygen Bonus",0.,1024.),
    Water=>("water_movement_efficiency","Water Movement Efficiency",0.,1.),
    Movement=>("movement_efficiency","Movement Efficiency",0.,1.),
    Sneaking=>("sneaking_speed","Sneaking Speed",0.,1.),
    Drag=>("air_drag_modifier","Air Drag Modifier",0.,2048.),
    Friction=>("friction_modifier","Friction Modifier",0.,2048.),
    Bounce=>("bounciness","Bounciness",0.,1.),
    Camera=>("camera_distance","Camera Distance",0.,32.),
    NameDistance=>("name_tag_distance","attribute.name.name_tag_distance",0.,512.),
    ScoreDistance=>("below_name_distance","Name Tag Score Distance",0.,512.),
    Transmit=>("waypoint_transmit_range","Waypoint Transmit Range",0.,6.0e7),
    Receive=>("waypoint_receive_range","Waypoint Receive Range",0.,6.0e7),
}

impl Key {
    pub(crate) fn player(self) -> bool {
        !matches!(
            self,
            Self::Follow | Self::Tempt | Self::FlyingSpeed | Self::Reinforcement
        )
    }
    pub(crate) fn mob(self) -> bool {
        !matches!(
            self,
            Self::AttackSpeed
                | Self::BlockRange
                | Self::BreakSpeed
                | Self::Efficiency
                | Self::Submerged
                | Self::Luck
                | Self::Sweep
                | Self::Sneaking
                | Self::Receive
        )
    }
    fn syncable(self) -> bool {
        !matches!(
            self,
            Self::Knockback
                | Self::Resistance
                | Self::AttackDamage
                | Self::Transmit
                | Self::Receive
                | Self::Follow
                | Self::Tempt
                | Self::Reinforcement
        )
    }
}

#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Modifier {
    pub id: String,
    pub amount: f64,
    pub op: u8,
}

#[derive(Debug, Clone)]
struct Entry {
    key: Key,
    base: f64,
    modifiers: Vec<Modifier>,
}

#[derive(Debug, Default, Clone)]
pub(crate) struct Attributes(
    Option<Arc<Vec<Entry>>>,
    // Equipment is never serialized with the permanent entries.
    Option<Arc<Vec<(Key, Vec<Modifier>)>>>,
);

pub(crate) struct Native {
    pub base: f64,
    transient: Vec<(Cow<'static, str>, f64, u8)>,
}

impl Native {
    pub fn new(base: f64) -> Self {
        Self {
            base,
            transient: Vec::new(),
        }
    }
    pub fn add(&mut self, id: &'static str, amount: f64, op: u8) {
        self.transient.push((Cow::Borrowed(id), amount, op));
    }

    pub(crate) fn add_equipment(&mut self, id: Cow<'static, str>, amount: f64, op: u8) {
        self.transient.retain(|(name, _, _)| *name != id);
        self.transient.push((id, amount, op));
    }
    pub fn effect(&mut self, key: Key, effects: &ActiveEffects) {
        let mut insert = |id, kind, amount, op| {
            let level = effects.level(kind);
            if level > 0 {
                self.add(id, f64::from(level) * amount, op)
            }
        };
        match key {
            Key::MaxHealth => insert("minecraft:effect.health_boost", Kind::HealthBoost, 4., 0),
            Key::MaxAbsorption => insert("minecraft:effect.absorption", Kind::Absorption, 4., 0),
            Key::Transmit => insert(
                "minecraft:effect.waypoint_transmit_range_hide",
                Kind::Invisibility,
                -1.,
                2,
            ),
            Key::SafeFall => insert("minecraft:effect.jump_boost", Kind::JumpBoost, 1., 0),
            Key::MovementSpeed => {
                insert("minecraft:effect.speed", Kind::Speed, f64::from(0.2f32), 2);
                insert(
                    "minecraft:effect.slowness",
                    Kind::Slowness,
                    f64::from(-0.15f32),
                    2,
                );
            }
            Key::AttackSpeed => {
                insert("minecraft:effect.haste", Kind::Haste, f64::from(0.1f32), 2);
                insert(
                    "minecraft:effect.mining_fatigue",
                    Kind::MiningFatigue,
                    f64::from(-0.1f32),
                    2,
                );
            }
            Key::AttackDamage => {
                insert("minecraft:effect.strength", Kind::Strength, 3., 0);
                insert("minecraft:effect.weakness", Kind::Weakness, -4., 0);
            }
            Key::Luck => {
                insert("minecraft:effect.luck", Kind::Luck, 1., 0);
                insert("minecraft:effect.unluck", Kind::Unluck, -1., 0);
            }
            _ => {}
        }
    }
    pub fn equipment(&mut self, key: Key, stats: crate::armor::ArmorStats) {
        let index = match key {
            Key::Toughness => 1,
            Key::Resistance => 2,
            _ => 0,
        };
        for (id, stats) in crate::armor::MODIFIER_IDS.into_iter().zip(stats.modifiers) {
            if let Some(amounts) = stats
                && (index != 2 || amounts[index] != 0.)
            {
                self.add(id, amounts[index], 0)
            }
        }
    }
}

impl Attributes {
    pub fn empty(&self) -> bool {
        self.0.is_none() && self.1.is_none()
    }
    pub(crate) fn scale(&self) -> f32 {
        if !self.has(Key::Scale) {
            return 1.;
        }
        self.value(Key::Scale, &Native::new(1.)) as f32
    }
    fn entry(&self, key: Key) -> Option<&Entry> {
        self.0.as_ref()?.iter().find(|v| v.key == key)
    }
    pub fn has(&self, key: Key) -> bool {
        self.entry(key).is_some() || self.enchanted(key).is_some()
    }
    pub(crate) fn keys(&self) -> impl Iterator<Item = Key> + '_ {
        self.0
            .iter()
            .flat_map(|entries| entries.iter().map(|e| e.key))
            .chain(
                self.1
                    .iter()
                    .flat_map(|entries| entries.iter().map(|e| e.0))
                    .filter(|&key| self.entry(key).is_none()),
            )
    }
    pub fn base(&self, key: Key, default: f64) -> f64 {
        self.entry(key).map_or(default, |e| e.base)
    }
    fn edit(&mut self, key: Key, default: f64) -> &mut Entry {
        let list = Arc::make_mut(self.0.get_or_insert_with(Arc::default));
        if let Some(index) = list.iter().position(|e| e.key == key) {
            return &mut list[index];
        }
        list.push(Entry {
            key,
            base: default,
            modifiers: Vec::new(),
        });
        list.last_mut().unwrap()
    }
    pub fn set(&mut self, key: Key, value: f64) {
        self.edit(key, value).base = value;
    }
    pub fn add(&mut self, key: Key, base: f64, modifier: Modifier) -> bool {
        let entry = self.edit(key, base);
        if entry.modifiers.len() >= 64 || entry.modifiers.iter().any(|m| m.id == modifier.id) {
            return false;
        }
        entry.modifiers.push(modifier);
        true
    }
    pub fn remove(&mut self, key: Key, id: &str) -> bool {
        if self.entry(key).is_none() {
            return false;
        }
        let entry = self.edit(key, 0.);
        let before = entry.modifiers.len();
        entry.modifiers.retain(|m| m.id != id);
        before != entry.modifiers.len()
    }

    pub(crate) fn modifiers<'a>(
        &'a self,
        key: Key,
        native: &'a Native,
    ) -> impl Iterator<Item = (&'a str, f64, u8)> + Clone {
        let permanent = self.entry(key).map_or(&[][..], |e| e.modifiers.as_slice());
        let enchanted = self.enchanted(key);
        permanent
            .iter()
            .chain(
                enchanted
                    .into_iter()
                    .flatten()
                    .filter(move |m| !permanent.iter().any(|p| p.id == m.id)),
            )
            .map(|m| (m.id.as_str(), m.amount, m.op))
            .chain(
                native
                    .transient
                    .iter()
                    .map(|(id, n, op)| (id.as_ref(), *n, *op))
                    .filter(move |(id, _, _)| {
                        !permanent.iter().any(|m| m.id == *id)
                            && !enchanted.is_some_and(|mods| {
                                id.starts_with("minecraft:enchantment.")
                                    || mods.iter().any(|m| m.id == *id)
                            })
                    }),
            )
    }
    pub fn names(&self, key: Key, native: &Native) -> Vec<String> {
        self.modifiers(key, native)
            .map(|(id, _, _)| id.to_owned())
            .collect()
    }
    pub fn amount(&self, key: Key, native: &Native, id: &str) -> Option<f64> {
        self.modifiers(key, native)
            .find_map(|(name, n, _)| (name == id).then_some(n))
    }
    pub fn value(&self, key: Key, native: &Native) -> f64 {
        let mut base = self.base(key, native.base);
        let mods = self.modifiers(key, native);
        for (_, n, _) in mods.clone().filter(|m| m.2 == 0) {
            base += n;
        }
        let mut value = base;
        for (_, n, _) in mods.clone().filter(|m| m.2 == 1) {
            value += base * n;
        }
        for (_, n, _) in mods.filter(|m| m.2 == 2) {
            value *= 1. + n;
        }
        key.clamp(value)
    }
    pub fn max_health(&self, default: f32, effects: &ActiveEffects) -> f32 {
        if !self.has(Key::MaxHealth) {
            return effects.max_health(default);
        }
        let mut native = Native::new(f64::from(default));
        native.effect(Key::MaxHealth, effects);
        self.value(Key::MaxHealth, &native) as f32
    }

    pub(crate) fn absorption_limit(&self, effects: &ActiveEffects) -> f32 {
        if !self.has(Key::MaxAbsorption) {
            return 2048.;
        }
        let mut native = Native::new(0.);
        native.effect(Key::MaxAbsorption, effects);
        self.value(Key::MaxAbsorption, &native) as f32
    }

    pub(crate) fn cap_absorption(&self, effects: &mut ActiveEffects) {
        if effects.absorption() > 0. {
            effects.limit_absorption(self.absorption_limit(effects));
        }
    }

    pub fn apply_armor(&self, stats: &mut crate::armor::ArmorStats, base: f64) {
        for (key, amount) in [(Key::Armor, base), (Key::Toughness, 0.)] {
            if !self.has(key) {
                continue;
            }
            let mut native = Native::new(amount);
            native.equipment(key, *stats);
            let value = self.value(key, &native);
            if key == Key::Armor {
                stats.armor = value as i32
            } else {
                stats.toughness = value as f32
            }
        }
    }

    /// Only materialized attributes are sent. Retaining an entry when
    /// its final modifier is removed makes the reset observable to peers.
    pub fn packet(
        &self,
        id: i32,
        registry: &RegistrySnapshot,
        mut native: impl FnMut(Key) -> Native,
    ) -> io::Result<Option<Vec<u8>>> {
        self.write_packet(id, registry, self.keys(), &mut native, None)
    }

    pub(crate) fn player_delta(
        &self,
        id: i32,
        registry: &RegistrySnapshot,
        mut native: impl FnMut(Key) -> Native,
        max_health: f32,
        equipment_keys: &[Key],
    ) -> io::Result<Option<Vec<u8>>> {
        let keys = self
            .keys()
            .chain(equipment_keys.iter().copied().filter(|&key| !self.has(key)));
        self.write_packet(id, registry, keys, &mut native, Some(max_health))
    }

    pub(crate) fn player_snapshot(
        &self,
        id: i32,
        registry: &RegistrySnapshot,
        mut native: impl FnMut(Key) -> Native,
        max_health: f32,
    ) -> io::Result<Vec<u8>> {
        let keys = Key::ALL.into_iter().filter(|key| key.player());
        Ok(self
            .write_packet(id, registry, keys, &mut native, Some(max_health))?
            .expect("player has syncable attributes"))
    }

    fn write_packet(
        &self,
        id: i32,
        registry: &RegistrySnapshot,
        keys: impl Iterator<Item = Key>,
        native: &mut impl FnMut(Key) -> Native,
        max_health: Option<f32>,
    ) -> io::Result<Option<Vec<u8>>> {
        let mut body = crate::drops::wire::header(id);
        let at = body.len();
        body.push(0);
        for key in keys.filter(|key| key.syncable()) {
            let attribute = registry
                .id(REGISTRY, key.id())
                .ok_or_else(|| invalid("Missing attribute"))?;
            put_varint(&mut body, attribute as usize);
            body[at] += 1;
            if key == Key::MaxHealth
                && let Some(max) = max_health
            {
                // CraftPlayer injects the scaled value with no modifiers.
                body.extend(f64::from(max).to_be_bytes());
                body.push(0);
                continue;
            }
            let live = native(key);
            body.extend(self.base(key, live.base).to_be_bytes());
            let mods = self.modifiers(key, &live);
            put_varint(&mut body, mods.clone().count());
            for (key, value, op) in mods {
                put_string(&mut body, key);
                body.extend(value.to_be_bytes());
                body.push(op);
            }
        }
        Ok((body[at] != 0).then_some(body))
    }
}
