//! Trial configuration holders and inline encounter definitions.
use super::*;

#[derive(Clone, Debug, PartialEq, Eq)]
struct Potential {
    id: &'static str,
    baby: bool,
    size: u8,
    equipment: bool,
    data: Tag,
}

impl Potential {
    fn parse(data: &Tag) -> Option<Self> {
        let id = egg_kind(data)?.id();
        let Tag::Compound(fields) = data else { return None };
        let Tag::Compound(entity) = fields.get("entity")? else { return None };
        let baby = match entity.get("IsBaby") {
            None => false,
            Some(&Tag::Byte(flag)) if matches!(flag, 0 | 1) => flag == 1,
            _ => return None,
        };
        let size = match entity.get("Size") {
            None => 0,
            Some(Tag::Byte(n)) if (0..=126).contains(n) => *n as u8,
            Some(Tag::Int(n)) if (0..=126).contains(n) => *n as u8,
            _ => return None,
        };
        // Only expose fields handled by the encounter runtime on the wire.
        if entity.len() != 1 + usize::from(entity.get("IsBaby").is_some())
            + usize::from(entity.get("Size").is_some())
        {
            return None;
        }
        let equipment = fields.get("equipment").is_some();
        if fields.len() != 1 + usize::from(equipment) {
            return None;
        }
        if equipment {
            let named = Profile { id, baby, ..Profile::DEFAULT };
            if named.data(size, true) != *data {
                return None;
            }
        }
        Some(Self { id, baby, size, equipment, data: data.clone() })
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
struct Weighted<T> {
    total: i32,
    entries: Vec<(i32, T)>,
}

impl<T> Weighted<T> {
    fn parse(tag: Option<&Tag>, parse: impl Fn(&Tag) -> Option<T>) -> Option<Self> {
        let mut result = Self { total: 0, entries: Vec::new() };
        let Some(tag) = tag else { return Some(result) };
        let Tag::List(entries) = tag else { return None };
        for entry in entries {
            let Tag::Compound(fields) = entry else { return None };
            let weight = match fields.get("weight") {
                None => 1,
                Some(&Tag::Int(n)) if n > 0 => n,
                _ => return None,
            };
            result.total = result.total.checked_add(weight)?;
            result.entries.push((result.total, parse(fields.get("data")?)?));
        }
        Some(result)
    }

    fn draw(&self, random: &mut impl crate::random::RandomSource) -> Option<usize> {
        if self.total == 0 {
            return None;
        }
        let draw = random.next_bounded(self.total);
        Some(self.entries.partition_point(|(end, _)| *end <= draw))
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
struct Inline {
    // Preserve exact IEEE values while keeping saved trial comparisons reflexive.
    counts: [u32; 4],
    interval: i64,
    range: i32,
    mobs: Weighted<Potential>,
    loot: Option<Weighted<String>>,
}

fn table(tag: &Tag) -> Option<String> {
    let Tag::String(name) = tag else { return None };
    Some(crate::data_worldgen_loot::Identifier::parse(&name.to_string_lossy()).ok()?.to_string())
}

impl Inline {
    fn parse(fields: &Compound) -> Option<Self> {
        let count = |key: &str, default: f32| {
            let n = match fields.get(key) {
                None => default,
                Some(&Tag::Float(bits)) => f32::from_bits(bits),
                Some(&Tag::Double(bits)) => f64::from_bits(bits) as f32,
                Some(&Tag::Int(n)) => n as f32,
                _ => return None,
            };
            (n.is_finite() && n >= 0.).then_some(n.to_bits())
        };
        let int = |key: &str, default| match fields.get(key) {
            None => Some(default),
            Some(&Tag::Int(n)) if n >= 0 => Some(n),
            _ => None,
        };
        let range = int("spawn_range", 4)?;
        let mobs = Weighted::parse(fields.get("spawn_potentials"), Potential::parse)?;
        if !(1..=128).contains(&range) || mobs.entries.len() > 256 {
            return None;
        }
        Some(Self {
            counts: [
                count("total_mobs", 6.)?,
                count("simultaneous_mobs", 2.)?,
                count("total_mobs_added_per_player", 2.)?,
                count("simultaneous_mobs_added_per_player", 1.)?,
            ],
            interval: i64::from(int("ticks_between_spawn", 40)?),
            range,
            mobs,
            loot: match fields.get("loot_tables_to_eject") {
                None => None,
                tag => Some(Weighted::parse(tag, table)?),
            },
        })
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Profile {
    pub id: &'static str,
    family: &'static str,
    inline: [Option<Arc<Inline>>; 2],
    retargeted: bool,
    baby: bool,
}

#[derive(Clone, Copy)]
pub(crate) struct Config {
    pub total: i32,
    pub simultaneous: i32,
    pub interval: i64,
}

impl Profile {
    /// TrialSpawnerConfig.DEFAULT with no entity chosen yet.
    pub(crate) const DEFAULT: Self = Self {
        id: "",
        family: "default",
        inline: [None, None],
        retargeted: false,
        baby: false,
    };

    /// SpawnEggItem retargets only the spawned entity. Counts and timing
    /// stay with the configuration family; Java's retained data replaces
    /// any chamber-specific baby flag or slime size.
    pub(crate) fn retarget(&self, kind: crate::mobs::Kind) -> Self {
        Self {
            id: kind.id(),
            inline: self.inline.clone(),
            retargeted: true,
            family: self.family,
            baby: false,
        }
    }

    pub(super) fn parse(fields: &Compound) -> Option<Self> {
        let mut inline = [None, None];
        let mut named = None;
        for (index, key, suffix) in [
            (0, "normal_config", "/normal"),
            (1, "ominous_config", "/ominous"),
        ] {
            match fields.get(key) {
                None => {}
                Some(Tag::Compound(config)) => inline[index] = Some(Arc::new(Inline::parse(config)?)),
                Some(Tag::String(holder)) => {
                    let name = holder.to_string_lossy();
                    let path = name.strip_prefix("minecraft:trial_chamber/")?.strip_suffix(suffix)?;
                    if named.as_deref().is_some_and(|other| other != path) {
                        return None;
                    }
                    named = Some(path.to_owned());
                }
                _ => return None,
            }
        }
        let Some(path) = named.as_deref() else {
            let id = inline[0].as_ref().and_then(|c| c.mobs.entries.first())
                .map_or("", |(_, mob)| mob.id);
            return Some(Self { id, inline, ..Self::DEFAULT });
        };
        if fields.get("normal_config").is_none() || fields.get("ominous_config").is_none() {
            return None;
        }
        let (family, id) = match path {
            "breeze" => ("breeze", "minecraft:breeze"),
            "melee/husk" => ("melee", "minecraft:husk"),
            "melee/spider" => ("melee", "minecraft:spider"),
            "melee/zombie" => ("melee", "minecraft:zombie"),
            "small_melee/baby_zombie" => ("baby", "minecraft:zombie"),
            "small_melee/cave_spider" => ("small", "minecraft:cave_spider"),
            "small_melee/silverfish" => ("small", "minecraft:silverfish"),
            "small_melee/slime" => ("small", "minecraft:slime"),
            _ => {
                let (speed, monster) = path.split_once('/')?;
                let speed = match speed {
                    "ranged" => "ranged",
                    "slow_ranged" => "slow",
                    _ => return None,
                };
                let id = match monster {
                    "poison_skeleton" => "minecraft:bogged",
                    "skeleton" => "minecraft:skeleton",
                    "stray" => "minecraft:stray",
                    _ => return None,
                };
                (speed, id)
            }
        };
        Some(Self {
            family,
            id,
            baby: family == "baby",
            inline,
            retargeted: false,
        })
    }

    fn inline(&self, ominous: bool) -> Option<&Inline> {
        self.inline[usize::from(ominous)].as_deref()
    }

    pub(crate) fn config(&self, ominous: bool, additional: usize) -> Config {
        if let Some(config) = self.inline(ominous) {
            let [total, cap, per, extra] = config.counts.map(f32::from_bits);
            return Config {
                total: (total + per * additional as f32).floor() as i32,
                simultaneous: (cap + extra * additional as f32).floor() as i32,
                interval: config.interval,
            };
        }
        // Every multiplier is a multiple of 1/2. Java floors after adding
        // the contributions from all additional players.
        let (total, simultaneous, per, twice_cap, interval) = match self.family {
            "default" => (6, 2, 2, 2, 40),
            "breeze" if ominous => (4, 2, 1, 1, 20),
            "breeze" => (2, 1, 1, 1, 20),
            "baby" => (6, 2, 2, 1, 20),
            "slow" => (6, 4, 2, 4, 160),
            "small" if ominous => (12, 4, 2, 1, 20),
            _ if ominous && self.id == "minecraft:spider" => (12, 4, 2, 1, 20),
            _ => (6, 3, 2, 1, 20),
        };
        let extra = additional as i32;
        Config {
            total: total + per * extra,
            simultaneous: simultaneous + twice_cap * extra / 2,
            interval,
        }
    }

    pub(crate) fn spawn_range(&self, ominous: bool) -> f64 {
        self.inline(ominous).map_or(4., |config| f64::from(config.range))
    }

    pub(crate) fn choose(&self, ominous: bool, random: &mut impl crate::random::RandomSource) -> u8 {
        if !self.retargeted && let Some(config) = self.inline(ominous) {
            return config.mobs.draw(random).unwrap_or(0) as u8;
        }
        if self.id == "minecraft:slime" {
            if random.next_bounded(4) < 3 { 1 } else { 2 }
        } else {
            random.next_bounded(1);
            0
        }
    }

    pub(crate) fn baby(&self) -> bool {
        self.baby
    }

    fn potential(&self, variant: u8, ominous: bool) -> Option<&Potential> {
        if self.retargeted {
            return None;
        }
        Some(&self.inline(ominous)?.mobs.entries.get(usize::from(variant))?.1)
    }

    pub(crate) fn selected(&self, variant: u8, ominous: bool) -> (&'static str, bool, u8, bool) {
        match self.potential(variant, ominous) {
            Some(mob) => (mob.id, mob.baby, mob.size, mob.equipment),
            None => (self.id, self.baby(), variant, ominous),
        }
    }

    pub(super) fn find(&self, data: &Tag, ominous: bool) -> Option<u8> {
        if !self.retargeted && let Some(config) = self.inline(ominous)
            && !config.mobs.entries.is_empty()
        {
            return config.mobs.entries.iter().position(|(_, mob)| mob.data == *data)
                .map(|index| index as u8);
        }
        let mut choices = if self.id == "minecraft:slime" { 1..=2 } else { 0..=0 };
        choices.find(|&v| *data == self.data(v, ominous))
    }

    pub(crate) fn reward(&self, ominous: bool, random: &mut impl crate::random::RandomSource) -> Option<String> {
        if let Some(loot) = self.inline(ominous).and_then(|config| config.loot.as_ref()) {
            return Some(loot.entries[loot.draw(random)?].1.clone());
        }
        let key = if ominous { random.next_bounded(10) < 3 } else { random.next_bounded(2) == 1 };
        Some(reward(ominous, key).to_owned())
    }

    pub(super) fn saved_reward(&self, ominous: bool, tag: &Tag) -> Option<String> {
        let name = table(tag)?;
        let valid = match self.inline(ominous).and_then(|config| config.loot.as_ref()) {
            Some(loot) => loot.entries.iter().any(|(_, key)| *key == name),
            None => name == reward(ominous, false) || name == reward(ominous, true),
        };
        valid.then_some(name)
    }

    pub(super) fn data(&self, variant: u8, ominous: bool) -> Tag {
        if let Some(mob) = self.potential(variant, ominous) {
            return mob.data.clone();
        }
        let mut entity = Compound::new();
        if !self.id.is_empty() {
            entity.insert("id", Tag::String(self.id.into()));
        }
        if self.baby {
            entity.insert("IsBaby", Tag::Byte(1));
        }
        if self.id == "minecraft:slime" {
            entity.insert("Size", Tag::Byte(variant as i8));
        }
        let mut result = Compound::new();
        result.insert("entity", Tag::Compound(entity));
        if ominous {
            let table = match self.id {
                "minecraft:zombie" | "minecraft:husk" => {
                    Some("minecraft:equipment/trial_chamber_melee")
                }
                "minecraft:skeleton" | "minecraft:bogged" | "minecraft:stray" => {
                    Some("minecraft:equipment/trial_chamber_ranged")
                }
                _ => None,
            };
            if let Some(table) = table {
                let mut equipment = Compound::new();
                equipment.insert("loot_table", Tag::String(table.into()));
                equipment.insert("slot_drop_chances", Tag::Float(0));
                result.insert("equipment", Tag::Compound(equipment));
            }
        }
        Tag::Compound(result)
    }
}

pub(crate) fn reward(ominous: bool, key: bool) -> &'static str {
    match (ominous, key) {
        (false, true) => "minecraft:spawners/trial_chamber/key",
        (false, false) => "minecraft:spawners/trial_chamber/consumables",
        (true, true) => "minecraft:spawners/ominous/trial_chamber/key",
        (true, false) => "minecraft:spawners/ominous/trial_chamber/consumables",
    }
}

#[test]
fn inline_trial_selects_weighted_entities_and_preserves_configuration() {
    let potential = |id: &str, weight| {
        let entity = Tag::Compound([("id", Tag::String(id.into()))].into_iter().collect());
        let data = Tag::Compound([("entity", entity)].into_iter().collect());
        Tag::Compound([("weight", Tag::Int(weight)), ("data", data)].into_iter().collect())
    };
    let mut normal = Compound::new();
    normal.insert("total_mobs", Tag::Float(3.5f32.to_bits()));
    normal.insert("total_mobs_added_per_player", Tag::Float(1.5f32.to_bits()));
    normal.insert("ticks_between_spawn", Tag::Int(15));
    normal.insert("spawn_range", Tag::Int(7));
    normal.insert("loot_tables_to_eject", Tag::List(vec![Tag::Compound(
        [("weight", Tag::Int(3)), ("data", Tag::String("demo:reward".into()))]
            .into_iter().collect(),
    )]));
    normal.insert("spawn_potentials", Tag::List(vec![
        potential("minecraft:pig", 1), potential("minecraft:husk", 3),
    ]));
    let mut ominous = Compound::new();
    ominous.insert("total_mobs", Tag::Int(9));
    let mut fields = Compound::new();
    fields.insert("id", Tag::String(ID.into()));
    for key in ["x", "y", "z"] {
        fields.insert(key, Tag::Int(0));
    }
    fields.insert("normal_config", Tag::Compound(normal));
    fields.insert("ominous_config", Tag::Compound(ominous));
    let block = BlockState::new(ID);
    let mut trial = Trial::parse(&block, &fields).unwrap();
    assert_eq!(trial.profile.config(false, 1).total, 5);
    assert_eq!(trial.profile.config(false, 1).interval, 15);
    assert_eq!(trial.profile.config(true, 0).total, 9);
    assert_eq!(trial.profile.spawn_range(false), 7.);
    assert_eq!(trial.profile.selected(1, false).0, "minecraft:husk");
    let mut random = crate::random::LegacyRandomSource::new(123);
    trial.loot = trial.profile.reward(false, &mut random);
    assert_eq!(trial.loot.as_deref(), Some("demo:reward"));
    let mut drawn = [false; 2];
    for _ in 0..64 {
        drawn[usize::from(trial.profile.choose(false, &mut random))] = true;
    }
    assert_eq!(drawn, [true, true]);
    trial.spawn = Some(1);
    trial.write(&mut fields);
    assert_eq!(Trial::parse(&block, &fields).unwrap(), trial);
    let Some(Tag::Compound(config)) = fields.get_mut("normal_config") else { unreachable!() };
    config.insert("total_mobs", Tag::Float(f32::NAN.to_bits()));
    assert!(Trial::parse(&block, &fields).is_none());
}
