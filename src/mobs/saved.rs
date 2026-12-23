mod allay;
mod bee;
mod effects;
mod happy_ghast;
mod horse;
mod nautilus;
mod nether;
mod overlay;
mod villager;
mod wildlife;
mod wolf;

use super::{ChickenVariant, Kind, Mob, SpawnOrigin};
use crate::auxiliary::EntityRecord;
use crate::entity_animals_variants::cow::MushroomVariant;
use crate::nbt::{Compound, Tag};
use crate::protocol::invalid;
use std::io;
use std::sync::Arc;

pub(crate) use overlay::ExtraNbt;
pub(super) use overlay::{matches_brain, matches_managed};

// Preserve explicit slot overrides separately from species-specific gear.
// An empty compound means the underlying generated slot was cleared.
const OVERRIDES: &str = "Rustolia.EquipmentOverrides";
const WAVE_LEADER: &str = "Rustolia.RaidWaveLeader";
pub(super) const SLOTS: [&str; 6] = ["mainhand", "offhand", "feet", "legs", "chest", "head"];

const LAST_PLAYER: &str = "last_hurt_by_player";
const MEMORY_TIME: &str = "last_hurt_by_player_memory_time";
const PAPER_SPAWNER: &str = "Paper.FromMobSpawner";
const SPAWN_REASON: &str = "Paper.SpawnReason";
const CANVAS_SPAWNER: &str = "from_spawner";

// Shulker.setRawPeekAmount(0) installs this permanent attribute. A
// newly created sentry also has Peek=0 but has not yet acquired it.
fn vex_chances() -> Tag {
    Tag::Compound([("mainhand", Tag::Float(0))].into_iter().collect())
}

// Some species use legacy drop markers while decoding their equipment.
// Supply just those markers to their codecs and retain the original
// probabilities independently of the species-specific state.
fn equipment_preset(mob: &Mob, tag: &Compound) -> Option<Compound> {
    let kind = mob.kind;
    if kind.rolls_gear() || kind == Kind::WitherSkeleton {
        return None;
    }
    let original = tag.get("drop_chances");
    let equipment = match tag.get("equipment") {
        Some(Tag::Compound(slots)) => Some(slots),
        _ => None,
    };
    let marked = |name| {
        matches!(original, Some(Tag::Compound(slots))
        if slots.get(name).and_then(super::equipment::DropChances::probability) == Some(2.))
    };
    let markers: &[&str] = match kind {
        Kind::Piglin | Kind::ZombifiedPiglin => &SLOTS,
        Kind::Wolf | Kind::HappyGhast => &["body"],
        Kind::Fox | Kind::Panda | Kind::Dolphin => &["mainhand"],
        _ if kind.horse_family() || kind.nautilus() => &["body", "saddle"],
        _ => &[],
    };
    let preset = match kind {
        Kind::Vex => Some(vex_chances()),
        Kind::Pillager | Kind::Vindicator | Kind::Evoker | Kind::Illusioner => {
            mob.captain_chances()
        }
        Kind::Pig | Kind::Strider
            if marked("saddle") || equipment.is_some_and(|slots| slots.get("saddle").is_some()) =>
        {
            Some(saddle_slot(Tag::Float(2f32.to_bits())))
        }
        Kind::CopperGolem => {
            let slots: Compound = ["mainhand", "saddle"]
                .into_iter()
                .filter(|name| equipment.is_some_and(|slots| slots.get(name).is_some()))
                .map(|name| (name, Tag::Float(2f32.to_bits())))
                .collect();
            (!slots.is_empty()).then_some(Tag::Compound(slots))
        }
        _ => {
            let slots: Compound = markers
                .iter()
                .copied()
                .filter(|name| {
                    marked(name)
                        && (!matches!(
                            kind,
                            Kind::Piglin | Kind::ZombifiedPiglin | Kind::Fox | Kind::Panda
                        ) || equipment.is_some_and(|slots| slots.get(name).is_some()))
                })
                .map(|name| (name, Tag::Float(2f32.to_bits())))
                .collect();
            (!slots.is_empty()).then_some(Tag::Compound(slots))
        }
    };
    if original == preset.as_ref() {
        return None;
    }
    let mut projected = tag.clone();
    match preset {
        Some(marker) => {
            projected.insert("drop_chances", marker);
        }
        None => {
            projected.remove("drop_chances");
        }
    }
    Some(projected)
}

fn hand_equipment(item: &crate::player_data::Item) -> Tag {
    Tag::Compound([("mainhand", item.compound(None))].into_iter().collect())
}

fn saddle_slot(value: Tag) -> Tag {
    Tag::Compound([("saddle", value)].into_iter().collect())
}

fn player_credit(tag: &Compound, mob: [u8; 16]) -> io::Result<Option<([u8; 16], u8)>> {
    let (parts, ticks) = match (tag.get(LAST_PLAYER), tag.get(MEMORY_TIME)) {
        (None, None) => return Ok(None),
        (Some(Tag::IntArray(parts)), Some(&Tag::Int(ticks @ 0..=100))) => (parts, ticks),
        _ => return Err(invalid("invalid last player hit record")),
    };
    let uuid = player_uuid(parts, mob)?;
    // LivingEntity can hold a reference for one tick after credit expires.
    Ok((ticks > 0).then_some((uuid, ticks as u8)))
}

// EntityReference.store writes UUIDUtil.CODEC, including offline UUIDs.
fn player_uuid(parts: &[i32], mob: [u8; 16]) -> io::Result<[u8; 16]> {
    if parts.len() != 4 {
        return Err(invalid("invalid mob player reference"));
    }
    let mut uuid = [0; 16];
    for (chunk, value) in uuid.as_chunks_mut::<4>().0.iter_mut().zip(parts) {
        *chunk = value.to_be_bytes();
    }
    if uuid == [0; 16] || uuid == mob {
        return Err(invalid("invalid mob player UUID"));
    }
    Ok(uuid)
}

fn player_tag(uuid: [u8; 16]) -> Tag {
    Tag::IntArray(
        uuid.as_chunks::<4>()
            .0
            .iter()
            .copied()
            .map(i32::from_be_bytes)
            .collect(),
    )
}

impl super::Leash {
    pub(crate) fn read(value: &Tag, uuid: [u8; 16]) -> io::Result<Self> {
        Ok(match value {
            Tag::Compound(link) => {
                let Some(Tag::IntArray(parts)) = link.get("UUID") else {
                    return Err(invalid("missing leash holder UUID"));
                };
                super::Leash::new(player_uuid(parts, uuid)?, None)
            }
            Tag::IntArray(parts) => {
                let [x, y, z]: [i32; 3] = parts
                    .as_slice()
                    .try_into()
                    .map_err(|_| invalid("invalid leash position"))?;
                if !(-30_000_000..30_000_000).contains(&x)
                    || !(-30_000_000..30_000_000).contains(&z)
                    || !(-64..320).contains(&y)
                {
                    return Err(invalid("leash fence outside build area"));
                }
                super::Leash {
                    post: Some([x, y, z]),
                    ..super::Leash::new([0; 16], None)
                }
            }
            _ => return Err(invalid("unsupported leash holder")),
        })
    }

    pub(crate) fn save(self, tag: &mut Compound) {
        tag.insert(
            "leash",
            match self.post {
                Some(pos) => Tag::IntArray(pos.to_vec()),
                None => Tag::Compound([("UUID", player_tag(self.uuid))].into_iter().collect()),
            },
        );
    }
}

const ANIMAL_TAGS: [&str; 5] = ["Age", "ForcedAge", "AgeLocked", "InLove", "LoveCause"];

#[test]
fn imported_animal_ages_and_love_round_trip_then_tick() -> io::Result<()> {
    let cow = Mob::new(1, Kind::Cow, Default::default(), false)?;
    for (age, forced, love, locked, next_age, next_love) in [
        (12_000, -500, 120, true, 11_999, 0),
        (-48_000, 0, 120, false, -47_999, 0),
        (-1, 0, 120, false, 0, 0),
        (0, i32::MIN, 120, true, 0, 119),
        (i32::MIN, i32::MAX, i32::MIN, false, i32::MIN + 1, 0),
        (i32::MAX, i32::MIN, 0, false, i32::MAX - 1, 0),
    ] {
        let mut tag = cow.save();
        tag.insert("Age", Tag::Int(age));
        tag.insert("ForcedAge", Tag::Int(forced));
        tag.insert("InLove", Tag::Int(love));
        tag.insert("AgeLocked", Tag::Byte(locked.into()));
        tag.insert("LoveCause", player_tag([3; 16]));
        let mut loaded = Mob::load(1, &tag)?;
        let saved = loaded.save();
        for key in ANIMAL_TAGS {
            assert_eq!(saved.get(key), tag.get(key), "{key}");
        }
        loaded.age_tick();
        assert_eq!((loaded.age, loaded.in_love), (next_age, next_love));
        assert_eq!(loaded.love_cause, Some([3; 16]));
    }
    let mut cow = cow;
    cow.age = -20;
    cow.forced_age = i32::MAX;
    cow.age_up(1, true);
    assert_eq!(cow.age, i32::MIN + 19);
    assert!(cow.baby());
    assert_eq!(Mob::load(1, &cow.save())?.forced_age, i32::MIN + 19);
    Ok(())
}

impl Mob {
    // Older checkpoints omit these fields. Keep imported state until the
    // age and love ticks advance it.
    fn load_animal(&mut self, tag: &Compound) -> io::Result<()> {
        let integer = |key| match tag.get(key) {
            None => Ok(0),
            Some(&Tag::Int(n)) => Ok(n),
            _ => Err(invalid("invalid farm animal integer")),
        };
        self.age = integer("Age")?;
        self.forced_age = integer("ForcedAge")?;
        // EntityEnterLoveModeEvent accepts any signed tick count.
        self.in_love = integer("InLove")?;
        self.age_locked = match tag.get("AgeLocked") {
            None | Some(Tag::Byte(0)) => false,
            Some(Tag::Byte(1)) => true,
            _ => return Err(invalid("invalid age lock")),
        };
        self.love_cause = match tag.get("LoveCause") {
            None => None,
            Some(Tag::IntArray(parts)) => Some(player_uuid(parts, self.uuid)?),
            _ => return Err(invalid("invalid animal love cause")),
        };
        Ok(())
    }

    pub(crate) fn load_attributes(tag: &Compound) -> io::Result<crate::attributes::Attributes> {
        let load = |tag| crate::attributes::Attributes::load(tag, false);
        let Some(Tag::List(entries)) = tag.get("attributes") else {
            return load(tag);
        };
        let entries = entries
            .iter()
            .map(|entry| {
                let Tag::Compound(fields) = entry else {
                    return entry.clone();
                };
                let mut managed = overlay::project(fields, &["id", "base", "modifiers"]);
                if let Some(Tag::List(modifiers)) = fields.get("modifiers") {
                    let modifiers = modifiers
                        .iter()
                        .map(|modifier| match modifier {
                            Tag::Compound(fields) => Tag::Compound(overlay::project(
                                fields,
                                &["id", "amount", "operation"],
                            )),
                            _ => modifier.clone(),
                        })
                        .collect();
                    managed.insert("modifiers", Tag::List(modifiers));
                }
                Tag::Compound(managed)
            })
            .collect();
        load(&[("attributes", Tag::List(entries))].into_iter().collect())
    }

    /// The CustomName value to save or send: the original text component
    /// while the name is unchanged, otherwise a literal string.
    pub(crate) fn name_tag(&self) -> Option<Tag> {
        let name = self.custom_name.as_deref()?;
        match &self.custom_name_component {
            Some((plain, component)) if plain == name => Some(component.clone()),
            _ => Some(Tag::String(name.into())),
        }
    }

    // Sheep and shulkers share the Color byte. Reserve the zero-initialized
    // slot for an undyed new shulker, with dyes stored one-based.
    pub(crate) fn shulker_color(&self) -> u8 {
        debug_assert_eq!(self.kind, Kind::Shulker);
        self.wool_color.checked_sub(1).unwrap_or(16)
    }

    pub(crate) fn set_shulker_color(&mut self, color: u8) {
        debug_assert_eq!(self.kind, Kind::Shulker);
        self.wool_color = if color < 16 { color + 1 } else { 0 };
    }

    /// Restore a standalone living mob and retain fields outside its codec.
    pub fn load(id: i32, tag: &Compound) -> io::Result<Self> {
        let original = tag;
        let drop_chances = super::equipment::DropChances::load(tag)?;
        let managed_stacks = overlay::equipment(tag);
        let tag = managed_stacks.as_ref().unwrap_or(tag);
        let detached = super::protection::separate(tag)?;
        let tag = detached.as_ref().map_or(tag, |(base, _)| base);
        let animal_fields = ANIMAL_TAGS
            .iter()
            .filter(|key| tag.get(key).is_some())
            .count();
        let record = EntityRecord::read(tag)?;
        let conversion = Kind::from_id(&record.id).and_then(Kind::conversion);
        let equine = Kind::from_id(&record.id).is_some_and(Kind::horse_family);
        let extra_keys = if equine {
            horse::KEYS
        } else if Kind::from_id(&record.id).is_some_and(Kind::nautilus) {
            &["Owner", "Sitting", "Brain", "home_pos", "home_radius"]
        } else if record.id == "minecraft:warden" {
            &["anger", "listener", "Brain"]
        } else if record.id == "minecraft:ravager" {
            &["AttackTick", "StunTick", "RoarTick"]
        } else if record.id == "minecraft:wolf" || record.id == "minecraft:cat" {
            wolf::KEYS
        } else if matches!(
            record.id.as_str(),
            "minecraft:cow" | "minecraft:pig" | "minecraft:chicken"
        ) {
            &["sound_variant"]
        } else if record.id == "minecraft:pillager" {
            &["Patrolling", "patrol_target", "Inventory"]
        } else if record.id == "minecraft:vex" {
            &["bound_pos", "life_ticks", "owner"]
        } else if record.id == "minecraft:mannequin" {
            super::mannequin::Mannequin::FIELDS
        } else if record.id == "minecraft:blaze" {
            &["home_pos", "home_radius"]
        } else if matches!(
            record.id.as_str(),
            "minecraft:evoker" | "minecraft:illusioner"
        ) {
            &["SpellTicks"]
        } else if record.id == "minecraft:wither" {
            &["Invul"]
        } else if record.id == "minecraft:ghast" {
            &["ExplosionPower"]
        } else if record.id == "minecraft:happy_ghast" {
            &["still_timeout", "home_radius", "home_pos"]
        } else if record.id == "minecraft:allay" {
            &["Brain", "Inventory", "DuplicationCooldown", "listener"]
        } else if record.id == "minecraft:creaking" {
            &["home_pos"]
        } else if record.id == "minecraft:turtle" {
            &["home_pos", "has_egg"]
        } else if record.id == "minecraft:bat" {
            &["BatFlags"]
        } else if record.id == "minecraft:parrot" {
            &["Variant", "Owner", "Sitting"]
        } else if record.id == "minecraft:rabbit" {
            &["RabbitType", "MoreCarrotTicks"]
        } else if record.id == "minecraft:fox" {
            &["Type", "Trusted", "Sleeping", "Sitting", "Crouching"]
        } else if record.id == "minecraft:panda" {
            &["MainGene", "HiddenGene"]
        } else if record.id == "minecraft:ocelot" {
            &["Trusting"]
        } else if record.id == "minecraft:armadillo" {
            &["state", "scute_time", "Brain"]
        } else if record.id == "minecraft:goat" {
            &["IsScreamingGoat", "HasLeftHorn", "HasRightHorn", "Brain"]
        } else if record.id == "minecraft:piglin" {
            &[
                "Brain",
                "IsImmuneToZombification",
                "TimeInOverworld",
                "CannotHunt",
                "Inventory",
                "Bukkit.BarterList",
                "Bukkit.InterestList",
            ]
        } else if record.id == "minecraft:piglin_brute" {
            &["Brain", "IsImmuneToZombification", "TimeInOverworld"]
        } else if record.id == "minecraft:hoglin" {
            &[
                "Brain",
                "IsImmuneToZombification",
                "TimeInOverworld",
                "CannotBeHunted",
                "home_pos",
                "home_radius",
            ]
        } else if record.id == "minecraft:zoglin" {
            &["Brain"]
        } else if record.id == "minecraft:phantom" {
            &[
                "size",
                "anchor_pos",
                "Paper.SpawningEntity",
                "Paper.ShouldBurnInDay",
            ]
        } else if record.id == "minecraft:dolphin" {
            &["GotFish", "Moistness"]
        } else if record.id == "minecraft:glow_squid" {
            &["DarkTicksRemaining"]
        } else if record.id == "minecraft:frog" {
            &["Brain"]
        } else if let Some(kind) =
            Kind::from_id(&record.id).filter(|k| k.fish() || *k == Kind::Axolotl)
        {
            super::Fish::keys(kind)
        } else if record.id == "minecraft:elder_guardian" {
            &["home_radius", "home_pos"]
        } else if record.id == "minecraft:iron_golem" {
            &["PlayerCreated"]
        } else if record.id == "minecraft:snow_golem" {
            &["Pumpkin"]
        } else if record.id == "minecraft:mooshroom" {
            &["Type"]
        } else if record.id == "minecraft:sulfur_cube" {
            &["fuse", "from_bucket", "pickup_timer"]
        } else if record.id == "minecraft:copper_golem" {
            &["weather_state", "next_weather_age"]
        } else if record.id == "minecraft:zombie_villager" {
            villager::ZOMBIE_KEYS
        } else if record.id == "minecraft:wandering_trader" {
            &["DespawnDelay", "wander_target", "home_pos", "Offers"]
        } else if record.id == "minecraft:villager" {
            villager::KEYS
        } else if record.id == "minecraft:bee" {
            bee::KEYS
        } else {
            &[]
        };
        let managed = [
            "id",
            "UUID",
            "Pos",
            "Motion",
            "Rotation",
            "OnGround",
            "Health",
            "HurtTime",
            "Spigot.ticksLived",
            "PersistenceRequired",
            "CanPickUpLoot",
            OVERRIDES,
            "Tags",
            "Air",
            "TicksFrozen",
            "Paper.FreezeLock",
            "Fire",
            "Glowing",
            "locator_bar_icon",
            "Invisible",
            "invulnerableTime",
            "CustomName",
            "CustomNameVisible",
            "Johnny",
            "NoAI",
            "Silent",
            "NoGravity",
            "Invulnerable",
            "fall_distance",
            "Lifetime",
            "anger_end_time",
            "angry_at",
            "AttachFace",
            "Peek",
            "attributes",
            "Size",
            "wasOnGround",
            "IsChickenJockey",
            "EggLayTime",
            "variant",
            "Color",
            "Sheared",
            "sheared",
            "drop_chances",
            "equipment",
            "LeftHanded",
            "IsBaby",
            "Paper.FromNetherPortal",
            "PortalCooldown",
            "Bukkit.Aware",
            "Bukkit.persist",
            "RaidId",
            "Wave",
            "PatrolLeader",
            WAVE_LEADER,
            "CanJoinRaid",
            "carriedBlockState",
            "leash",
            "BukkitValues",
            effects::ACTIVE,
            effects::ABSORPTION,
            crate::effects::ActiveEffects::INDEPENDENT_ABSORPTION,
            PAPER_SPAWNER,
            SPAWN_REASON,
            CANVAS_SPAWNER,
            LAST_PLAYER,
            MEMORY_TIME,
        ];
        if id <= 0
            || tag.get("Passengers").is_some()
            || !matches!(tag.get("BukkitValues"), None | Some(Tag::Compound(_)))
            || !matches!(tag.get("OnGround"), Some(Tag::Byte(0 | 1)))
            || !matches!(tag.get("Glowing"), None | Some(Tag::Byte(0 | 1)))
            || !matches!(tag.get("TicksFrozen"), None | Some(Tag::Int(0..)))
            || !matches!(tag.get("Paper.FreezeLock"), None | Some(Tag::Byte(0 | 1)))
            || !matches!(tag.get("Spigot.ticksLived"), None | Some(Tag::Int(_)))
        {
            return Err(invalid("invalid standalone mob record"));
        }
        let kind = match (record.id.as_str(), tag.get("Size"), tag.get("wasOnGround")) {
            ("minecraft:slime", Some(&Tag::Int(size @ 0..=127)), Some(Tag::Byte(0 | 1))) => {
                Kind::Slime(size as u8 + 1)
            }
            ("minecraft:magma_cube", Some(&Tag::Int(size @ 0..=127)), Some(Tag::Byte(0 | 1))) => {
                Kind::MagmaCube(size as u8 + 1)
            }
            ("minecraft:slime" | "minecraft:magma_cube", _, _) => {
                return Err(invalid("invalid cube data"));
            }
            (
                "minecraft:sulfur_cube",
                None | Some(Tag::Int(0..=126)),
                None | Some(Tag::Byte(0 | 1)),
            ) => Kind::SulfurCube,
            ("minecraft:stray", None, None) => Kind::Stray,
            ("minecraft:bogged", None, None) => Kind::Bogged,
            ("minecraft:parched", None, None) => Kind::Parched,
            ("minecraft:strider", None, None) => Kind::Strider,
            ("minecraft:phantom", None, None) => match tag.get("size") {
                None => Kind::Phantom(0),
                Some(&Tag::Int(size @ 0..=64)) => Kind::Phantom(size as u8),
                _ => return Err(invalid("invalid phantom size")),
            },
            ("minecraft:shulker", None, None) => Kind::Shulker,
            (_, None, None) => {
                Kind::from_id(&record.id).ok_or_else(|| invalid("unsupported mob kind"))?
            }
            _ => return Err(invalid("invalid slime data")),
        };
        let uuid = record.uuid;
        let Some(&Tag::Float(bits)) = tag.get("Health") else {
            return Err(invalid("missing mob health"));
        };
        let health = f32::from_bits(bits);
        let mut effects = effects::read(tag)?;
        effects.load_absorption(tag, true)?;
        if matches!(kind, Kind::Slime(_)) && effects.get(crate::effects::Kind::Oozing).is_some() {
            return Err(invalid("slimes are immune to oozing"));
        }
        let Some(&Tag::Short(hurt_ticks @ 0..)) = tag.get("HurtTime") else {
            return Err(invalid("invalid mob hurt time"));
        };
        let persistent = match tag.get("PersistenceRequired") {
            Some(Tag::Byte(1)) => true,
            Some(Tag::Byte(0)) => false,
            _ => return Err(invalid("invalid mob persistence flag")),
        };
        // Entity and LivingEntity keep separate Paper and Canvas flags.
        // Our standalone spawns set both together and must not discard a
        // conflicting collidability flag on a save/load cycle.
        let from_spawner = match (tag.get(PAPER_SPAWNER), tag.get(CANVAS_SPAWNER)) {
            (None, None) => false,
            (Some(&Tag::Byte(value @ 0..=1)), None) | (None, Some(&Tag::Byte(value @ 0..=1))) => {
                value != 0
            }
            (Some(&Tag::Byte(value @ 0..=1)), Some(&Tag::Byte(other))) if value == other => {
                value != 0
            }
            _ => return Err(invalid("invalid mob spawner origin")),
        };
        let mut portal = false;
        let mut trial_spawned = false;
        let mut opaque_spawn_origin = false;
        let spawn_origin = match tag.get(SPAWN_REASON) {
            Some(Tag::String(name))
                if *name == "TRIAL_SPAWNER" && from_spawner && persistent && kind.hostile() =>
            {
                // An encounter mob is persistent and outside the natural cap.
                trial_spawned = true;
                None
            }
            Some(Tag::String(name))
                if *name == "NETHER_PORTAL" && !from_spawner && kind == Kind::ZombifiedPiglin =>
            {
                // Paper counts only NATURAL and CHUNK_GEN for the ordinary mob cap.
                portal = true;
                None
            }
            None => None,
            Some(Tag::String(name)) if *name == "SPAWNER_EGG" && !from_spawner => {
                Some(SpawnOrigin::SpawnerEgg)
            }
            Some(Tag::String(name)) if *name == "DISPENSE_EGG" && !from_spawner => {
                Some(SpawnOrigin::DispenseEgg)
            }
            Some(Tag::String(name))
                if *name == "BUCKET"
                    && (kind.fish() || matches!(kind, Kind::Axolotl | Kind::SulfurCube))
                    && !from_spawner =>
            {
                Some(SpawnOrigin::Bucket)
            }
            Some(Tag::String(name))
                if *name == "EGG"
                    && matches!(kind, Kind::Tadpole | Kind::Turtle)
                    && !from_spawner =>
            {
                Some(SpawnOrigin::Egg)
            }
            Some(Tag::String(name))
                if *name == "METAMORPHOSIS" && kind == Kind::Frog && !from_spawner =>
            {
                Some(SpawnOrigin::Metamorphosis)
            }
            Some(Tag::String(name))
                if *name == "DUPLICATION" && kind == Kind::Allay && persistent && !from_spawner =>
            {
                Some(SpawnOrigin::Duplication)
            }
            Some(Tag::String(name))
                if *name == "REHYDRATION" && kind == Kind::HappyGhast && !from_spawner =>
            {
                Some(SpawnOrigin::Rehydration)
            }
            Some(Tag::String(name))
                if *name == "LIGHTNING" && kind == Kind::SkeletonHorse && !from_spawner =>
            {
                Some(SpawnOrigin::Lightning)
            }
            Some(Tag::String(name))
                if *name == "TRAP" && kind == Kind::Skeleton && !from_spawner =>
            {
                Some(SpawnOrigin::Trap)
            }
            Some(Tag::String(name))
                if *name == "JOCKEY"
                    && matches!(
                        kind,
                        Kind::SkeletonHorse
                            | Kind::Skeleton
                            | Kind::Strider
                            | Kind::ZombifiedPiglin
                    )
                    && !from_spawner =>
            {
                Some(SpawnOrigin::Jockey)
            }
            Some(Tag::String(name))
                if *name == "MOUNT" && kind == Kind::Chicken && !from_spawner =>
            {
                Some(SpawnOrigin::Mount)
            }
            Some(Tag::String(name))
                if *name == "SHOULDER_ENTITY" && kind == Kind::Parrot && !from_spawner =>
            {
                Some(SpawnOrigin::ShoulderEntity)
            }
            Some(Tag::String(name)) if *name == "RAID" && kind.raider() && !from_spawner => {
                Some(SpawnOrigin::Raid)
            }
            Some(Tag::String(name))
                if *name == "PATROL" && kind == Kind::Pillager && !from_spawner =>
            {
                Some(SpawnOrigin::Patrol)
            }
            Some(Tag::String(name))
                if *name == "VILLAGE_INVASION" && kind == Kind::Zombie && !from_spawner =>
            {
                Some(SpawnOrigin::VillageInvasion)
            }
            Some(Tag::String(name))
                if *name == "REINFORCEMENTS" && kind.zombie() && !from_spawner =>
            {
                Some(SpawnOrigin::Reinforcements)
            }
            Some(Tag::String(name))
                if *name == "CHUNK_GEN"
                    && (kind.farm_animal()
                        || matches!(
                            kind,
                            Kind::Villager
                                | Kind::ZombieVillager
                                | Kind::IronGolem
                                | Kind::Allay
                                | Kind::Parrot
                                | Kind::Piglin
                                | Kind::PiglinBrute
                        ))
                    && !from_spawner =>
            {
                Some(SpawnOrigin::ChunkGen)
            }
            Some(Tag::String(name))
                if *name == "NATURAL"
                    && !from_spawner
                    && (kind.farm_animal()
                        || kind.aquatic()
                        || matches!(
                            kind,
                            Kind::Enderman
                                | Kind::WanderingTrader
                                | Kind::Cat
                                | Kind::Bat
                                | Kind::Parrot
                                | Kind::Piglin
                                | Kind::Phantom(_)
                                | Kind::Spider
                                | Kind::CaveSpider
                                | Kind::Creeper
                                | Kind::Zombie
                                | Kind::ZombieVillager
                                | Kind::Drowned
                                | Kind::Husk
                                | Kind::Stray
                                | Kind::Bogged
                                | Kind::Parched
                                | Kind::Witch
                                | Kind::Slime(_)
                                | Kind::SulfurCube
                                | Kind::Blaze
                                | Kind::Ghast
                                | Kind::Guardian
                                | Kind::WitherSkeleton
                                | Kind::Skeleton
                                | Kind::Warden
                                | Kind::Pillager
                                | Kind::MagmaCube(_)
                                | Kind::ZombifiedPiglin
                        )) =>
            {
                Some(SpawnOrigin::Natural)
            }
            Some(Tag::String(_))
                if matches!(kind, Kind::Mooshroom | Kind::Sniffer | Kind::SulfurCube) =>
            {
                opaque_spawn_origin = true;
                None
            }
            _ => return Err(invalid("unsupported natural spawn origin")),
        };
        let air = match tag.get("Air") {
            None => kind.air_supply(),
            Some(&Tag::Short(value @ -19..)) if value <= kind.air_supply() => value,
            _ => return Err(invalid("invalid mob air supply")),
        };
        let fire_ticks = match tag.get("Fire") {
            None => 0,
            Some(&Tag::Short(value @ -1..)) => value,
            _ => return Err(invalid("invalid mob fire time")),
        };
        let fall_distance = record.state.fall_distance;
        if fall_distance < 0. {
            return Err(invalid("negative mob fall distance"));
        }
        let mut pose = record.pose;
        pose.motion = pose.loaded_motion();
        let mut mob = Self::with_uuid(id, uuid, kind, pose, persistent);
        // Cross-dimension transfers use this codec even for entities that
        // never enter a world checkpoint. PersistenceRequired controls despawn.
        mob.save_entity = record.persist;
        mob.persistent_data = crate::auxiliary::PersistentData::read(tag, "BukkitValues");
        if let Some(wither) = &mut mob.wither {
            wither.invulnerable = match tag.get("Invul") {
                None => 0,
                Some(Tag::Int(ticks)) => *ticks,
                _ => return Err(invalid("invalid wither invulnerability time")),
            };
        }
        if kind == Kind::Ghast {
            mob.brain.ghast.power = match tag.get("ExplosionPower") {
                None => 1,
                Some(Tag::Byte(power)) => *power,
                _ => return Err(invalid("invalid ghast explosion power")),
            };
        }
        let flag = |key| match tag.get(key) {
            Some(Tag::Byte(1)) => Ok(true),
            None | Some(Tag::Byte(0)) => Ok(false),
            _ => Err(invalid("invalid mob flag")),
        };
        let mut name_component = None;
        mob.custom_name = match tag.get("CustomName") {
            Some(Tag::String(name)) if crate::anvil::valid_name(name) => {
                Some(name.to_string_lossy())
            }
            // Text components may also be stored as compounds. Keep the
            // compound for saves and the network, and a plain-text label
            // for the name-based mob logic.
            Some(Tag::Compound(parts)) => {
                let plain = match parts.get("text").or_else(|| parts.get("translate")) {
                    Some(Tag::String(text)) => text.to_string_lossy(),
                    _ => String::new(),
                };
                name_component = Some((plain.clone(), Tag::Compound(parts.clone())));
                Some(plain)
            }
            None => None,
            _ => return Err(invalid("invalid mob name")),
        };
        mob.custom_name_component = name_component;
        mob.name_visible = flag("CustomNameVisible")?;
        if kind == Kind::Vindicator {
            // Vindicator.readAdditionalSaveData reads the independent
            // Johnny flag after Entity has restored the display name.
            mob.brain.johnny = flag("Johnny")?;
        } else if tag.get("Johnny").is_some() {
            return Err(invalid("Johnny flag on non-vindicator"));
        }
        mob.no_ai = flag("NoAI")?;
        mob.silent = flag("Silent")?;
        mob.no_gravity = flag("NoGravity")?;
        mob.invulnerable = flag("Invulnerable")?;
        mob.invisible_tag = flag("Invisible")?;
        mob.damage_cooldown = match tag.get("invulnerableTime") {
            None => 0,
            Some(&Tag::Int(ticks @ 0..=20)) => ticks as u8,
            _ => return Err(invalid("invalid mob invulnerable time")),
        };
        if kind.fish() || kind == Kind::Axolotl {
            mob.fish.load(kind, tag)?;
        }
        if let Some(phantom) = &mut mob.phantom {
            phantom.anchor = match tag.get("anchor_pos") {
                Some(Tag::IntArray(v)) if v.len() == 3 => Some([v[0], v[1], v[2]]),
                None => None,
                _ => return Err(invalid("invalid phantom anchor")),
            };
            phantom.spawning_entity = match tag.get("Paper.SpawningEntity") {
                Some(Tag::IntArray(parts)) => Some(player_uuid(parts, uuid)?),
                None => None,
                _ => return Err(invalid("invalid phantom spawning entity")),
            };
            phantom.burn_in_day = match tag.get("Paper.ShouldBurnInDay") {
                None | Some(Tag::Byte(1)) => true,
                Some(Tag::Byte(0)) => false,
                _ => return Err(invalid("invalid phantom sunburn flag")),
            };
        }
        if kind == Kind::Bat {
            mob.bat_flags = match tag.get("BatFlags") {
                Some(Tag::Byte(value)) => *value,
                None => 0,
                _ => return Err(invalid("invalid bat flags")),
            };
        }
        if kind == Kind::Creaking {
            mob.creaking_home = match tag.get("home_pos") {
                None => None,
                Some(Tag::IntArray(v)) if v.len() == 3 => Some([v[0], v[1], v[2]]),
                _ => return Err(invalid("invalid creaking heart position")),
            };
        }
        if let Some(turtle) = &mut mob.turtle {
            turtle.has_egg = match tag.get("has_egg") {
                None | Some(Tag::Byte(0)) => false,
                Some(Tag::Byte(1)) => true,
                _ => return Err(invalid("invalid turtle egg flag")),
            };
            if let Some(value) = tag.get("home_pos") {
                match value {
                    Tag::IntArray(xyz)
                        if xyz.len() == 3 && xyz.iter().all(|n| n.unsigned_abs() < 30_000_000) =>
                    {
                        turtle.home = [xyz[0], xyz[1], xyz[2]]
                    }
                    _ => return Err(invalid("invalid turtle home")),
                }
            }
        }
        mob.can_pick_up = match tag.get("CanPickUpLoot") {
            Some(Tag::Byte(value @ 0..=1)) => *value != 0,
            None => mob.dolphin.is_some(),
            _ => return Err(invalid("invalid mob item pickup flag")),
        };
        if let Some(dolphin) = &mut mob.dolphin {
            dolphin.can_pick_up = mob.can_pick_up;
            dolphin.got_fish = match tag.get("GotFish") {
                None | Some(Tag::Byte(0)) => false,
                Some(Tag::Byte(1)) => true,
                _ => return Err(invalid("invalid dolphin fish flag")),
            };
            dolphin.moistness = match tag.get("Moistness") {
                Some(&Tag::Int(n)) => n,
                None => 2400,
                _ => return Err(invalid("invalid dolphin moisture")),
            };
        }
        if let Some(frog) = &mut mob.frog {
            frog.load(tag)?;
        }
        if kind == Kind::GlowSquid
            && let Some(squid) = &mut mob.squid
        {
            squid.dark = match tag.get("DarkTicksRemaining") {
                Some(&Tag::Int(value @ 0..=100)) => value as u8,
                None => 0,
                _ => return Err(invalid("invalid glow squid dark ticks")),
            };
        }
        if kind.raider() {
            mob.brain.cannot_join_raid = match tag.get("CanJoinRaid") {
                Some(Tag::Byte(b @ (0 | 1))) => *b == 0,
                None => kind == Kind::Witch && matches!(spawn_origin, Some(SpawnOrigin::Natural)),
                _ => return Err(invalid("invalid CanJoinRaid flag")),
            };
            let leader = match tag.get("PatrolLeader") {
                Some(Tag::Byte(1)) if !matches!(kind, Kind::Witch | Kind::Ravager) => true,
                None | Some(Tag::Byte(0)) => false,
                _ => return Err(invalid("invalid raid leader")),
            };
            mob.brain.patrol_leader = leader;
            mob.brain.raid = match (tag.get("RaidId"), tag.get("Wave")) {
                (Some(Tag::Int(id @ 1..)), Some(Tag::Int(wave @ 0..=8))) => {
                    Some(super::RaidMember {
                        id: *id,
                        wave: *wave,
                        leader: match tag.get(WAVE_LEADER) {
                            None => leader,
                            Some(Tag::Byte(0)) if leader => false,
                            _ => return Err(invalid("invalid wave leader flag")),
                        },
                    })
                }
                (None, None | Some(Tag::Int(0..=8))) if tag.get(WAVE_LEADER).is_none() => None,
                _ => return Err(invalid("invalid raid membership")),
            };
        } else if ["RaidId", "Wave", "PatrolLeader", "CanJoinRaid", WAVE_LEADER]
            .iter()
            .any(|k| tag.get(k).is_some())
        {
            return Err(invalid("raid fields on non-raider"));
        }
        if matches!(kind, Kind::Pillager | Kind::Vindicator)
            && let Some(Tag::Compound(slots)) = tag.get("equipment")
            && let Some(Tag::Compound(main)) = slots.get("mainhand")
        {
            let item = crate::player_data::Item::parse(main)?;
            let key = if kind == Kind::Pillager {
                "quick_charge"
            } else {
                "sharpness"
            };
            mob.brain.raid_enchant = item.enchantment(key);
            if mob.brain.raid_enchant > 2 {
                return Err(invalid("unsupported illager enchantment level"));
            }
        }
        if let Some(warden) = &mut mob.warden {
            warden.load(tag)?;
        }
        if let Some(ravager) = &mut mob.ravager {
            ravager.load(tag)?;
        }
        mob.trial_spawned = trial_spawned;
        mob.portal_cooldown = match tag.get("PortalCooldown") {
            Some(Tag::Int(value)) => *value,
            None => 0,
            _ => return Err(invalid("invalid mob portal cooldown")),
        };
        if portal {
            if !matches!(tag.get("Paper.FromNetherPortal"), Some(Tag::Byte(1)))
                || !matches!(tag.get("PortalCooldown"), Some(Tag::Int(0..=300)))
            {
                return Err(invalid("invalid portal piglin origin"));
            }
            mob.brain.piglin.portal = true;
        } else if tag.get("Paper.FromNetherPortal").is_some() {
            return Err(invalid("unexpected portal piglin data"));
        }
        mob.brain.unaware = match tag.get("Bukkit.Aware") {
            Some(Tag::Byte(0)) => true,
            Some(Tag::Byte(1)) => false,
            None if !portal => false,
            _ => return Err(invalid("invalid mob awareness")),
        };
        if matches!(
            kind,
            Kind::Enderman
                | Kind::ZombifiedPiglin
                | Kind::Wolf
                | Kind::PolarBear
                | Kind::Bee
                | Kind::IronGolem
        ) {
            let Some(&Tag::Long(until)) = tag.get("anger_end_time") else {
                return Err(invalid("missing neutral mob anger timestamp"));
            };
            let target = match tag.get("angry_at") {
                None => None,
                Some(Tag::IntArray(parts)) => Some(player_uuid(parts, uuid)?),
                _ => return Err(invalid("invalid neutral mob target")),
            };
            if kind == Kind::Enderman {
                mob.brain.enderman.anger_end = until;
                mob.brain.enderman.angry_at = target;
            } else if kind == Kind::IronGolem {
                let Some(Tag::Byte(created @ (0 | 1))) = tag.get("PlayerCreated") else {
                    return Err(invalid("invalid golem origin"));
                };
                mob.golem.player_created = *created == 1;
                mob.golem.anger_end = until;
                mob.golem.angry_at = target;
            } else if matches!(kind, Kind::Wolf | Kind::PolarBear) {
                mob.wolf.anger_end = until;
                mob.wolf.angry_at = target;
            } else if kind == Kind::Bee {
                mob.bee.anger_end = until;
                mob.bee.angry_at = target;
                mob.load_bee(tag)?;
            } else {
                mob.brain.piglin.anger_end = until;
                mob.brain.piglin.angry_at = target;
            }
        } else if tag.get("angry_at").is_some() || tag.get("anger_end_time").is_some() {
            return Err(invalid("unexpected neutral mob anger"));
        }
        // Read the same four values that Creeper.addAdditionalSaveData
        // writes. Any non-negative fuse and explosion radius is valid, as
        // /summon and plugins may set them. The live swelling counter and
        // direction intentionally reset.
        if kind == Kind::Creeper {
            let (
                Some(&Tag::Byte(powered @ 0..=1)),
                Some(&Tag::Byte(ignited @ 0..=1)),
                Some(&Tag::Short(fuse @ 0..)),
                Some(&Tag::Byte(radius @ 0..)),
            ) = (
                tag.get("powered"),
                tag.get("ignited"),
                tag.get("Fuse"),
                tag.get("ExplosionRadius"),
            )
            else {
                return Err(invalid("unsupported creeper state"));
            };
            mob.powered = powered != 0;
            mob.ignited = ignited != 0;
            mob.fuse = i32::from(fuse);
            mob.explosion_radius = i32::from(radius);
        }
        if let Some(spec) = &conversion {
            if let Some(value) = tag.get(spec.affliction_tag) {
                let &Tag::Int(ticks) = value else {
                    return Err(invalid("invalid mob affliction time"));
                };
                if !(-1..=i32::from(spec.threshold)).contains(&ticks) {
                    return Err(invalid("invalid mob affliction time"));
                }
                mob.affliction_time = ticks as i16;
            }
            if let Some(value) = tag.get(spec.countdown_tag) {
                let &Tag::Int(ticks @ -1..=300) = value else {
                    return Err(invalid("invalid mob conversion time"));
                };
                mob.conversion_time = u16::try_from(ticks).ok();
            }
        }
        if let Some(value) = tag.get("Lifetime") {
            let (Kind::Endermite, &Tag::Int(life @ 0..2400)) = (kind, value) else {
                return Err(invalid("invalid endermite lifetime"));
            };
            mob.endermite_life = life as u16;
        }
        if kind == Kind::ElderGuardian {
            mob.brain.guardian.home = match (tag.get("home_radius"), tag.get("home_pos")) {
                (None, None) => None,
                (Some(Tag::Int(16)), Some(Tag::IntArray(xyz)))
                    if xyz.len() == 3 && xyz.iter().all(|v| v.unsigned_abs() < 30_000_000) =>
                {
                    Some([xyz[0], xyz[1], xyz[2]])
                }
                _ => return Err(invalid("invalid elder guardian home")),
            };
        }
        if kind == Kind::Tadpole {
            mob.age = match tag.get("Age") {
                Some(&Tag::Int(age @ 0..=23999)) => age,
                None => 0,
                _ => return Err(invalid("invalid tadpole age")),
            };
            mob.age_locked = match tag.get("AgeLocked") {
                Some(Tag::Byte(1)) => true,
                Some(Tag::Byte(0)) | None => false,
                _ => return Err(invalid("invalid tadpole age lock")),
            };
            if tag.get("InLove").is_some()
                || tag.get("LoveCause").is_some()
                || tag.get("ForcedAge").is_some()
            {
                return Err(invalid("invalid tadpole love or age fields"));
            }
        } else if animal_fields > 0 {
            if !kind.farm_animal()
                && !kind.ageable_nonbreeding()
                && !matches!(kind, Kind::Villager | Kind::Parrot)
            {
                return Err(invalid("unexpected farm animal fields"));
            }
            mob.load_animal(tag)?;
            if kind == Kind::Parrot && (mob.age != 0 || mob.forced_age != 0) {
                return Err(invalid("unexpected parrot age fields"));
            }
            if kind == Kind::CamelHusk && mob.age < 0 {
                return Err(invalid("camel husks cannot be babies"));
            }
            if kind == Kind::Frog && mob.age < 0 {
                return Err(invalid("frogs cannot be babies"));
            }
            if (kind == Kind::Villager || kind.ageable_nonbreeding())
                && (tag.get("InLove").is_some() || tag.get("LoveCause").is_some())
            {
                return Err(invalid("unexpected age or love fields"));
            }
        }
        if matches!(kind, Kind::Villager | Kind::ZombieVillager) {
            mob.load_villager(tag)?;
        } else if kind == Kind::WanderingTrader {
            mob.trader.delay = match tag.get("DespawnDelay") {
                Some(&Tag::Int(n)) => n,
                None => 0,
                _ => return Err(invalid("invalid trader despawn timer")),
            };
            mob.trader.target = villager::location(tag.get("wander_target"))?;
            mob.trader.home = villager::location(tag.get("home_pos"))?;
            mob.villager.trades = villager::load_trades(tag)?;
        }
        if let Some(value) = tag.get("leash") {
            if !kind.supports_lead() {
                return Err(invalid("unsupported mob leash"));
            }
            mob.leash = Some(super::Leash::read(value, mob.uuid)?);
        }
        mob.gear.left = match tag.get("LeftHanded") {
            Some(Tag::Byte(v @ (0 | 1)))
                if kind.finalize_equipment()
                    || kind == Kind::Strider
                    || kind.nether()
                    || kind.wild_group()
                    || matches!(kind, Kind::Phantom(_) | Kind::Parrot) =>
            {
                *v == 1
            }
            None => false,
            _ => return Err(invalid("invalid mob handedness")),
        };
        mob.baby_zombie = match tag.get("IsBaby") {
            Some(Tag::Byte(v @ (0 | 1))) if kind.zombie() => *v == 1,
            Some(Tag::Byte(v @ (0 | 1))) if matches!(kind, Kind::Piglin | Kind::Zoglin) => {
                mob.nether.as_mut().unwrap().baby = *v == 1;
                false
            }
            None => false,
            _ => return Err(invalid("invalid zombie baby flag")),
        };
        if matches!(kind, Kind::Blaze | Kind::Hoglin) {
            mob.home_restriction = match tag.get("home_radius") {
                None | Some(Tag::Int(-1)) => None,
                Some(&Tag::Int(radius @ 0..)) => Some((
                    villager::location(tag.get("home_pos"))?.unwrap_or([0; 3]),
                    radius,
                )),
                _ => return Err(invalid("invalid mob home radius")),
            };
        }
        if kind == Kind::Mannequin {
            mob.mannequin = Some(super::mannequin::Mannequin::load(tag)?);
        }
        if matches!(kind, Kind::Evoker | Kind::Illusioner) {
            mob.brain.casting.ticks = match tag.get("SpellTicks") {
                Some(&Tag::Int(ticks @ 0..=100)) => ticks,
                None if kind == Kind::Illusioner => 0,
                _ => return Err(invalid("invalid illager spell ticks")),
            };
        }
        let equipment_preset = equipment_preset(&mob, tag);
        let equipment_tag = equipment_preset.as_ref().unwrap_or(tag);
        if kind == Kind::Vex {
            let vex = &mut mob.brain.vex;
            if let Some(owner) = tag.get("owner") {
                let Tag::IntArray(parts) = owner else {
                    return Err(invalid("invalid vex owner"));
                };
                vex.owner = Some(player_uuid(parts, mob.uuid)?);
            }
            if let Some(bound) = tag.get("bound_pos") {
                vex.origin = Some(
                    villager::location(Some(bound))?
                        .ok_or_else(|| invalid("missing vex origin"))?,
                );
            }
            if let Some(ticks) = tag.get("life_ticks") {
                let &Tag::Int(remaining @ 1..=2380) = ticks else {
                    return Err(invalid("invalid vex lifetime"));
                };
                vex.life = Some(remaining);
            }
            if tag.get("equipment") != mob.equipment().as_ref()
                || equipment_tag.get("drop_chances") != Some(&vex_chances())
            {
                return Err(invalid("invalid vex equipment"));
            }
        } else if kind == Kind::Pillager {
            mob.load_pillager(equipment_tag)?;
        } else if kind == Kind::Illusioner {
            mob.brain.bow.unarmed = tag.get("equipment").is_none();
            if tag.get("equipment") != mob.equipment().as_ref()
                || equipment_tag.get("drop_chances") != mob.captain_chances().as_ref()
            {
                return Err(invalid("unsupported illusioner equipment"));
            }
        } else if matches!(kind, Kind::Vindicator | Kind::Evoker) {
            if tag.get("equipment") != mob.equipment().as_ref()
                || equipment_tag.get("drop_chances") != mob.captain_chances().as_ref()
            {
                return Err(invalid("unsupported illager equipment"));
            }
        } else if kind == Kind::Witch {
            // Vanilla keeps the equipped stack, but usingTime and the
            // transient drinking modifier restart inactive after load.
            if let Some(Tag::Compound(slots)) = tag.get("equipment")
                && let Some(Tag::Compound(fields)) = slots.get("mainhand")
            {
                let item = crate::player_data::Item::parse(fields)?;
                if item.id == "minecraft:air" || !crate::menu::supported(&item) {
                    return Err(invalid("invalid witch main hand"));
                }
                mob.brain.witch.get_or_insert_default().potion = Some(Box::new(item));
            }
            if tag.get("equipment") != mob.equipment().as_ref()
                || equipment_tag.get("drop_chances").is_some()
            {
                return Err(invalid("unsupported witch equipment"));
            }
        } else if kind == Kind::Allay {
            mob.load_allay(equipment_tag)?;
        } else if kind.horse_family() {
            mob.load_horse(equipment_tag)?;
        } else if kind.nautilus() {
            mob.load_nautilus(equipment_tag)?;
        } else if kind == Kind::Parrot {
            mob.parrot_variant = match tag.get("Variant") {
                Some(&Tag::Int(value @ 0..=4)) => value as u8,
                None => 0,
                _ => return Err(invalid("invalid parrot variant")),
            };
            mob.wolf.owner = match tag.get("Owner") {
                Some(Tag::IntArray(parts)) => Some(player_uuid(parts, mob.uuid)?),
                None => None,
                _ => return Err(invalid("invalid parrot owner")),
            };
            mob.wolf.sitting = match tag.get("Sitting") {
                Some(Tag::Byte(1)) => true,
                None | Some(Tag::Byte(0)) => false,
                _ => return Err(invalid("invalid parrot sit order")),
            };
            mob.wolf.seated = mob.wolf.sitting;
            if tag.get("equipment").is_some() || equipment_tag.get("drop_chances").is_some() {
                return Err(invalid("unexpected parrot gear"));
            }
        } else if kind == Kind::CopperGolem {
            mob.load_copper(equipment_tag)?;
        } else if matches!(kind, Kind::Fox | Kind::Panda | Kind::Dolphin) {
            mob.load_wild(equipment_tag)?;
        } else if let Some(armadillo) = &mut mob.armadillo {
            armadillo.load(tag)?;
        } else if let Some(goat) = &mut mob.goat {
            goat.load(tag)?;
        } else if kind == Kind::Ocelot {
            mob.cat.trusting = match tag.get("Trusting") {
                Some(Tag::Byte(1)) => true,
                None | Some(Tag::Byte(0)) => false,
                _ => return Err(invalid("invalid ocelot trust flag")),
            };
        } else if kind == Kind::Rabbit {
            mob.rabbit.variant = match tag.get("RabbitType") {
                Some(&Tag::Int(n @ (0..=5 | 99))) => n as u8,
                None => 0,
                _ => return Err(invalid("invalid rabbit type")),
            };
            mob.rabbit.carrot_ticks = match tag.get("MoreCarrotTicks") {
                Some(&Tag::Int(n)) => n,
                None => 0,
                _ => return Err(invalid("invalid rabbit carrot cooldown")),
            };
            if tag.get("equipment").is_some() || equipment_tag.get("drop_chances").is_some() {
                return Err(invalid("unexpected rabbit gear"));
            }
        } else if matches!(kind, Kind::Wolf | Kind::Cat) {
            mob.load_pet(equipment_tag)?;
        } else if kind == Kind::HappyGhast {
            mob.load_happy_ghast(equipment_tag)?;
        } else if kind.nether() {
            mob.load_nether(equipment_tag)?;
        } else if kind == Kind::ZombifiedPiglin {
            let saved = tag.get("equipment");
            let item =
                |name| crate::player_data::Item::new(name, 1).map(|item| hand_equipment(&item));
            mob.brain.piglin.spear = saved == Some(&item("minecraft:golden_spear")?);
            if equipment_tag.get("drop_chances").is_some()
                || !mob.brain.piglin.spear && saved != Some(&item("minecraft:golden_sword")?)
            {
                mob.load_nether(equipment_tag)?;
            }
        } else if kind.rolls_gear() || kind == Kind::WitherSkeleton {
            mob.load_gear(tag)?;
            if kind == Kind::WitherSkeleton && effects.get(crate::effects::Kind::Wither).is_some() {
                return Err(invalid("wither skeletons are immune to wither"));
            }
        } else if kind == Kind::SulfurCube {
            if let Some(equipment) = tag.get("equipment") {
                let Tag::Compound(slots) = equipment else {
                    return Err(invalid("invalid sulfur cube equipment"));
                };
                if let Some(Tag::Compound(body)) = slots.get("body") {
                    let item = crate::player_data::Item::parse(body)?;
                    if item.count != 1 {
                        return Err(invalid("invalid sulfur cube body item count"));
                    }
                    mob.mouth = Some(Box::new(item));
                }
            }
        } else if tag.get("equipment").is_some() || equipment_tag.get("drop_chances").is_some() {
            // Only plain player-equipped saddles are supported on mounts.
            if !matches!(kind, Kind::Pig | Kind::Strider)
                || mob.baby()
                || equipment_tag.get("drop_chances")
                    != Some(&saddle_slot(Tag::Float(2f32.to_bits())))
            {
                return Err(invalid("invalid mob equipment drop chance"));
            }
            mob.saddle_drop = true;
            if let Some(saved) = tag.get("equipment") {
                let item = crate::player_data::Item::new("minecraft:saddle", 1)?;
                if saved != &saddle_slot(item.compound(None)) {
                    return Err(invalid("unsupported mob equipment"));
                }
                mob.saddle = Some(item);
            }
        }
        if !matches!(
            kind,
            Kind::Wolf | Kind::Cat | Kind::Frog | Kind::ZombieNautilus
        ) && let Some(variant) = tag.get("variant")
        {
            let (Kind::Chicken | Kind::Cow | Kind::Pig, Tag::String(name)) = (kind, variant) else {
                return Err(invalid("unexpected mob variant"));
            };
            let found = ChickenVariant::ALL
                .into_iter()
                .find(|v| *name == v.id())
                .ok_or_else(|| invalid("invalid mob variant"))?;
            if kind == Kind::Chicken {
                mob.chicken_variant = found;
            } else {
                mob.land_variant = found;
            }
        }
        let sounds = kind.farm_sounds();
        if !sounds.is_empty()
            && let Some(value) = tag.get("sound_variant")
        {
            let Tag::String(name) = value else {
                return Err(invalid("invalid farm animal sound variant"));
            };
            mob.sound_variant = sounds
                .iter()
                .copied()
                .find(|id| *name == *id)
                .ok_or_else(|| invalid("invalid farm animal sound variant"))?;
        }
        if kind == Kind::Mooshroom {
            mob.mooshroom_variant = match tag.get("Type") {
                None => MushroomVariant::Red,
                Some(Tag::String(name)) => {
                    MushroomVariant::from_serialized_name(&name.to_string_lossy())
                        .ok_or_else(|| invalid("invalid mooshroom type"))?
                }
                _ => return Err(invalid("invalid mooshroom type")),
            };
        }
        if let Some(cube) = &mut mob.sulfur_cube {
            if let Some(Tag::Int(size)) = tag.get("Size") {
                cube.size = match size {
                    0 => 1,
                    1 => 2,
                    _ => return Err(invalid("invalid sulfur cube size")),
                };
            }
            if let Some(Tag::Int(timer)) = tag.get("pickup_timer") {
                cube.pickup_timer = (*timer).clamp(0, 100) as u8;
            }
            cube.fuse = match tag.get("fuse") {
                None => -1,
                Some(&Tag::Int(fuse)) => fuse,
                _ => return Err(invalid("invalid sulfur cube fuse")),
            };
            cube.from_bucket = match tag.get("from_bucket") {
                None | Some(Tag::Byte(0)) => false,
                Some(Tag::Byte(1)) => true,
                _ => return Err(invalid("invalid sulfur cube bucket flag")),
            };
        }
        if let Some(jockey) = tag.get("IsChickenJockey") {
            mob.chicken_jockey = match (kind, jockey) {
                (Kind::Chicken, Tag::Byte(value @ (0 | 1))) => *value != 0,
                _ => return Err(invalid("invalid chicken jockey flag")),
            };
        }
        if let Some(egg) = tag.get("EggLayTime") {
            match (kind, egg) {
                (Kind::Chicken, &Tag::Int(ticks @ 1..=11999)) => mob.egg_time = ticks,
                _ => return Err(invalid("invalid egg lay timer")),
            }
        }
        if kind == Kind::Shulker {
            let (Some(&Tag::Byte(face @ 0..=5)), Some(&Tag::Byte(peek @ 0..=100))) =
                (tag.get("AttachFace"), tag.get("Peek"))
            else {
                return Err(invalid("invalid shulker metadata"));
            };
            let [x, y, z] = mob.pose.pos;
            if x - x.floor() != 0.5
                || y.fract() != 0.
                || z - z.floor() != 0.5
                || mob.pose.motion != [0.; 3]
            {
                return Err(invalid("invalid shulker pose"));
            }
            mob.brain.shulker_face = face as u8;
            mob.brain.peek = peek as u8;
            mob.attributes = Self::load_attributes(tag)?;
            mob.brain.covered = mob.attributes.take_covered()?;
            if mob.brain.covered && peek != 0 {
                return Err(invalid("covered shulker cannot peek"));
            }
        } else if tag.get("AttachFace").is_some() || tag.get("Peek").is_some() {
            return Err(invalid("unexpected shulker fields"));
        } else if !kind.horse_family() {
            mob.attributes = Self::load_attributes(tag)?;
        }
        if mob
            .attributes
            .keys()
            .any(|key| mob.native_attribute(key).is_none())
        {
            return Err(invalid("mob does not support this attribute"));
        }
        mob.attributes.cap_absorption(&mut effects);
        if !(health > 0. && health <= mob.attributes.max_health(mob.base_health(), &effects)) {
            return Err(invalid("invalid living mob health"));
        }
        // Older standalone sheep have neither tag. Sheep.readAdditionalSaveData
        // defaults each field independently to white and unsheared.
        if let Some(color) = tag.get("Color") {
            match (kind, color) {
                (Kind::Shulker, &Tag::Byte(value @ 0..=16)) => mob.set_shulker_color(value as u8),
                (Kind::Sheep, &Tag::Byte(value @ 0..=15)) => mob.wool_color = value as u8,
                _ => return Err(invalid("invalid entity dye color")),
            }
        }
        if kind == Kind::SnowGolem {
            mob.sheared = match tag.get("Pumpkin") {
                None | Some(Tag::Byte(1)) => false,
                Some(Tag::Byte(0)) => true,
                _ => return Err(invalid("invalid snow golem pumpkin")),
            };
        }
        if let Some(value) = tag.get("sheared") {
            match (kind, value) {
                (Kind::Bogged, &Tag::Byte(value @ 0..=1)) => mob.sheared = value == 1,
                _ => return Err(invalid("invalid bogged sheared flag")),
            }
        }
        if let Some(sheared) = tag.get("Sheared") {
            match (kind, sheared) {
                (Kind::Sheep, &Tag::Byte(value @ 0..=1)) => mob.sheared = value == 1,
                _ => return Err(invalid("invalid sheep sheared flag")),
            }
        }
        // BlockState.CODEC writes a plain registry name for the default state
        // and a {Name, Properties} compound otherwise. Accept both spellings.
        if let Some(block) = tag.get("carriedBlockState") {
            let state = match block {
                Tag::String(name) => crate::chunk::BlockState::new(name.clone()),
                Tag::Compound(fields) => crate::chunk::BlockState::from_nbt(fields.clone())
                    .map_err(|_| invalid("unsupported carried block state"))?,
                _ => return Err(invalid("unsupported carried block state")),
            };
            if kind != Kind::Enderman || !super::carried::holdable(&state.name().to_string_lossy())
            {
                return Err(invalid("invalid carried block"));
            }
            mob.carried_block = Some(state);
        }
        mob.brain.was_on_ground = matches!(tag.get("wasOnGround"), Some(Tag::Byte(1)));
        if let Some((_, hands)) = &detached {
            mob.install_protectors(hands.clone())?;
        }
        let mut mob = Self {
            health,
            air,
            scoreboard_tags: crate::auxiliary::EntityTags::read(tag),
            waypoint: crate::protocol::waypoint::Icon::load(tag)?,
            glowing_tag: record.state.glowing,
            frozen: record.state.ticks_frozen,
            freeze_locked: record.freeze_locked,
            fire_ticks,
            fall_distance,
            ticks: record.ticks_lived,
            hurt_ticks: i32::from(hurt_ticks),
            kill_credit: player_credit(tag, uuid)?,
            effects,
            spawn_origin,
            from_spawner,
            ..mob
        };
        if let Some(value) = tag.get(OVERRIDES) {
            let Tag::Compound(slots) = value else {
                return Err(invalid("invalid equipment overrides"));
            };
            let equipment = mob.plugin_equipment.get_or_insert_with(Default::default);
            for (name, stack) in slots.iter() {
                let Some(slot) = SLOTS.iter().position(|&key| *name == key) else {
                    return Err(invalid("invalid equipment override slot"));
                };
                let Tag::Compound(fields) = stack else {
                    return Err(invalid("invalid equipment stack"));
                };
                equipment[slot] = Some(if fields.is_empty() {
                    None
                } else {
                    Some(crate::player_data::Item::parse(fields)?)
                });
            }
        }
        let is_managed = |key: &crate::nbt::NbtString| {
            if opaque_spawn_origin && *key == SPAWN_REASON {
                return false;
            }
            managed
                .iter()
                .chain(extra_keys)
                .chain(&ANIMAL_TAGS)
                .any(|name| *key == *name)
                || conversion
                    .as_ref()
                    .is_some_and(|spec| *key == spec.affliction_tag || *key == spec.countdown_tag)
                || (kind == Kind::Creeper
                    && ["powered", "ignited", "Fuse", "ExplosionRadius"]
                        .into_iter()
                        .any(|name| *key == name))
        };
        mob.drop_chances = drop_chances;
        let canonical = mob.save_managed();
        mob.extra_nbt = ExtraNbt::read(original, &canonical, is_managed).map(Arc::new);
        Ok(mob)
    }

    pub(crate) fn retain_command_runtime(&mut self, previous: &Self, old: &Compound, data: &Compound) {
        let loaded = std::mem::replace(&mut self.brain, previous.brain.clone());
        self.brain.unaware = loaded.unaware;
        self.brain.cannot_join_raid = loaded.cannot_join_raid;
        self.brain.patrol_leader = loaded.patrol_leader;
        self.brain.raid = loaded.raid;
        self.brain.raid_enchant = loaded.raid_enchant;
        self.brain.bow.unarmed = loaded.bow.unarmed;
        self.brain.casting.ticks = loaded.casting.ticks;
        self.brain.enderman.anger_end = loaded.enderman.anger_end;
        self.brain.enderman.angry_at = loaded.enderman.angry_at;
        self.brain.ghast.power = loaded.ghast.power;
        self.brain.ghast.home = loaded.ghast.home;
        self.brain.ghast.still = loaded.ghast.still;
        self.brain.guardian.home = loaded.guardian.home;
        self.brain.peek = loaded.peek;
        self.brain.covered = loaded.covered;
        self.brain.shulker_face = loaded.shulker_face;
        self.brain.piglin.anger_end = loaded.piglin.anger_end;
        self.brain.piglin.angry_at = loaded.piglin.angry_at;
        self.brain.piglin.portal = loaded.piglin.portal;
        self.brain.piglin.spear = loaded.piglin.spear;
        self.brain.vex = loaded.vex;
        if old.get("equipment") != data.get("equipment") && self.kind == Kind::Witch {
            self.brain.witch.get_or_insert_default().potion = loaded.witch.and_then(|witch| witch.potion);
        }
        let last_pose_tick = self.camel.last_pose_tick;
        self.camel = previous.camel.clone();
        self.camel.last_pose_tick = last_pose_tick;
        self.villager.trades.customer.clone_from(&previous.villager.trades.customer);
        if self.villager.trades.offers == previous.villager.trades.offers {
            self.villager.trades.offers.clone_from(&previous.villager.trades.offers);
        }
        if self.brain.johnny && !loaded.johnny
            && let Some(prey) = self.brain.johnny_prey.take()
            && self.brain.prey == Some(prey)
        {
            self.brain.prey = None;
            self.brain.pursuing = false;
            self.brain.target = None;
            self.brain.path.clear();
        }
        self.brain.johnny = loaded.johnny;
        if previous.no_ai != self.no_ai || previous.pose.pos != self.pose.pos {
            self.brain.target = None;
            self.brain.path.clear();
        }
        if previous.pose.rotation != self.pose.rotation {
            self.brain.head_yaw = self.pose.rotation[0];
            self.brain.body_yaw = self.pose.rotation[0];
        }
        self.brain.was_on_ground = self.pose.grounded;
        self.brain.impulse_revision = self.brain.impulse_revision.wrapping_add(1);
        self.plugin_teleports = previous.plugin_teleports.wrapping_add(u32::from(
            previous.pose.pos != self.pose.pos || previous.pose.rotation != self.pose.rotation,
        ));
        self.name_revision = previous.name_revision.wrapping_add(u32::from(
            previous.name_tag() != self.name_tag(),
        ));
        self.waypoint.revision = previous.waypoint.revision.wrapping_add(u64::from(
            old.get("locator_bar_icon") != data.get("locator_bar_icon"),
        ));
        if old.get("attributes") == data.get("attributes") {
            self.attributes = previous.attributes.clone();
            self.transient_modifiers = previous.transient_modifiers.clone();
        }
        self.attributes.cap_absorption(&mut self.effects);
        self.baby_speed = previous.baby_speed;
        self.damage_sequence = previous.damage_sequence;
        self.last_damage = previous.last_damage;
        self.max_damage_ticks = previous.max_damage_ticks;
        self.direct_hit = previous.direct_hit;
        self.damage_type = previous.damage_type;
        self.attacker = previous.attacker;
        self.damage_projectile = previous.damage_projectile;
        if old.get(LAST_PLAYER) == data.get(LAST_PLAYER)
            && old.get(MEMORY_TIME) == data.get(MEMORY_TIME)
        {
            self.kill_credit = previous.kill_credit;
        }
    }

    /// The world validates the live pose and filters dying mobs before saving.
    pub fn save(&self) -> Compound {
        let mut tag = if self.transient_modifiers.is_empty() {
            self.save_managed()
        } else {
            let mut saved = self.clone();
            saved.attributes = self.transient_modifiers.permanent(&self.attributes);
            saved.health = saved.health.min(saved.max_health());
            saved.save_managed()
        };
        if let Some(extra) = &self.extra_nbt {
            extra.apply(&mut tag);
        }
        tag
    }

    fn save_managed(&self) -> Compound {
        let mut tag = EntityRecord::create(self.kind.id(), self.uuid, self.pose)
            .expect("validated mob pose and type");
        self.scoreboard_tags.write(&mut tag);
        self.persistent_data.write(&mut tag, "BukkitValues");
        self.waypoint.save(&mut tag);
        tag.insert("Health", Tag::Float(self.health.to_bits()));
        effects::write(&self.effects, &mut tag);
        self.effects.save_absorption(&mut tag, true);
        if !self.kind.horse_family() && !(self.kind == Kind::Shulker && self.brain.covered) {
            self.attributes.save(&mut tag);
        }
        if let Some(name) = self.name_tag() {
            tag.insert("CustomName", name);
        }
        if self.kind == Kind::Vindicator && self.brain.johnny {
            tag.insert("Johnny", Tag::Byte(1));
        }
        for (key, flag) in [
            ("NoAI", self.no_ai),
            ("Silent", self.silent),
            ("NoGravity", self.no_gravity),
            ("Invulnerable", self.invulnerable),
            ("Invisible", self.invisible_tag),
            ("CustomNameVisible", self.name_visible),
        ] {
            if flag {
                tag.insert(key, Tag::Byte(1));
            }
        }
        if self.kind.fish() || self.kind == Kind::Axolotl {
            self.fish.save(self.kind, &mut tag);
        }
        if let (Kind::Phantom(size), Some(phantom)) = (self.kind, &self.phantom) {
            tag.insert("size", Tag::Int(i32::from(size)));
            if let Some(anchor) = phantom.anchor {
                tag.insert("anchor_pos", Tag::IntArray(anchor.to_vec()));
            }
            if let Some(id) = phantom.spawning_entity {
                tag.insert("Paper.SpawningEntity", player_tag(id));
            }
            tag.insert(
                "Paper.ShouldBurnInDay",
                Tag::Byte(phantom.burn_in_day.into()),
            );
        }
        if self.kind == Kind::Bat {
            tag.insert("BatFlags", Tag::Byte(self.bat_flags));
        }
        if let Some(wither) = &self.wither {
            tag.insert("Invul", Tag::Int(wither.invulnerable));
        }
        if self.kind == Kind::Ghast {
            tag.insert("ExplosionPower", Tag::Byte(self.brain.ghast.power));
        }
        if let Some(state) = &self.nether {
            state.save(&mut tag, self.kind);
        }
        if let Some(turtle) = &self.turtle {
            tag.insert("home_pos", Tag::IntArray(turtle.home.to_vec()));
            tag.insert("has_egg", Tag::Byte(turtle.has_egg.into()));
        }
        if let Some(dolphin) = &self.dolphin {
            tag.insert("GotFish", Tag::Byte(dolphin.got_fish.into()));
            tag.insert("CanPickUpLoot", Tag::Byte(dolphin.can_pick_up.into()));
            tag.insert("Moistness", Tag::Int(dolphin.moistness));
        }
        if let Some(frog) = &self.frog {
            frog.save(&mut tag);
        }
        if self.kind == Kind::Tadpole {
            tag.insert("Age", Tag::Int(self.age));
            tag.insert("AgeLocked", Tag::Byte(self.age_locked.into()));
        }
        if self.kind == Kind::GlowSquid
            && let Some(squid) = &self.squid
        {
            tag.insert("DarkTicksRemaining", Tag::Int(squid.dark.into()));
        }
        if let Some(block) = &self.carried_block {
            tag.insert("carriedBlockState", block.clone().into_tag());
        }
        // LivingEntity persists hurtTime. The hit-immunity window is saved
        // as well so a reload cannot reopen it.
        tag.insert("HurtTime", Tag::Short(self.hurt_ticks as i16));
        if self.damage_cooldown > 0 {
            tag.insert(
                "invulnerableTime",
                Tag::Int(i32::from(self.damage_cooldown)),
            );
        }
        tag.insert("Spigot.ticksLived", Tag::Int(self.ticks));
        if !self.save_entity {
            tag.insert("Bukkit.persist", Tag::Byte(0));
        }
        tag.insert("PersistenceRequired", Tag::Byte(self.persistent.into()));
        if self.dolphin.is_none() && self.can_pick_up {
            tag.insert("CanPickUpLoot", Tag::Byte(1));
        }
        if let Some(equipment) = self.plugin_equipment.as_deref() {
            let mut slots = Compound::new();
            for (name, slot) in SLOTS.into_iter().zip(equipment) {
                if let Some(stack) = slot {
                    slots.insert(
                        name,
                        stack.as_ref().map_or_else(
                            || Tag::Compound(Compound::new()),
                            |item| item.compound(None),
                        ),
                    );
                }
            }
            tag.insert(OVERRIDES, Tag::Compound(slots));
        }
        if self.brain.piglin.portal {
            tag.insert(SPAWN_REASON, Tag::String("NETHER_PORTAL".into()));
            tag.insert("Paper.FromNetherPortal", Tag::Byte(1));
        }
        if self.brain.piglin.portal || self.brain.unaware {
            tag.insert("Bukkit.Aware", Tag::Byte((!self.brain.unaware).into()));
        }
        if self.brain.piglin.portal || self.portal_cooldown != 0 {
            tag.insert("PortalCooldown", Tag::Int(self.portal_cooldown));
        }
        if let Some(origin) = self.spawn_origin {
            let reason = match origin {
                SpawnOrigin::Natural => "NATURAL",
                SpawnOrigin::Mount => "MOUNT",
                SpawnOrigin::Lightning => "LIGHTNING",
                SpawnOrigin::Trap => "TRAP",
                SpawnOrigin::Jockey => "JOCKEY",
                SpawnOrigin::ShoulderEntity => "SHOULDER_ENTITY",
                SpawnOrigin::Bucket => "BUCKET",
                SpawnOrigin::Egg => "EGG",
                SpawnOrigin::SpawnerEgg => "SPAWNER_EGG",
                SpawnOrigin::DispenseEgg => "DISPENSE_EGG",
                SpawnOrigin::Metamorphosis => "METAMORPHOSIS",
                SpawnOrigin::Duplication => "DUPLICATION",
                SpawnOrigin::Rehydration => "REHYDRATION",
                SpawnOrigin::ChunkGen => "CHUNK_GEN",
                SpawnOrigin::Patrol => "PATROL",
                SpawnOrigin::Raid => "RAID",
                SpawnOrigin::VillageInvasion => "VILLAGE_INVASION",
                SpawnOrigin::Reinforcements => "REINFORCEMENTS",
            };
            tag.insert(SPAWN_REASON, Tag::String(reason.into()));
        }
        if self.kind.raider() {
            tag.insert("Wave", Tag::Int(self.brain.raid.map_or(0, |r| r.wave)));
            tag.insert(
                "CanJoinRaid",
                Tag::Byte((!self.brain.cannot_join_raid).into()),
            );
            tag.insert("PatrolLeader", Tag::Byte(self.captain().into()));
            if let Some(member) = self.brain.raid {
                tag.insert("RaidId", Tag::Int(member.id));
                if self.captain() && !member.leader {
                    tag.insert(WAVE_LEADER, Tag::Byte(0));
                }
            }
        }
        if let Some(chances) = self.gear_chances() {
            tag.insert("drop_chances", chances);
        }
        if let Some(chances) = self.captain_chances() {
            tag.insert("drop_chances", chances);
        }
        if let Some(pillager) = &self.pillager {
            pillager.save(&mut tag);
        }
        if self.trial_spawned {
            tag.insert(SPAWN_REASON, Tag::String("TRIAL_SPAWNER".into()));
        }
        if self.from_spawner {
            tag.insert(PAPER_SPAWNER, Tag::Byte(1));
            tag.insert(CANVAS_SPAWNER, Tag::Byte(1));
        }
        if !self.kind.horse_family()
            && !self.kind.nautilus()
            && self.copper.is_none()
            && self.saddle_drop
        {
            tag.insert("drop_chances", saddle_slot(Tag::Float(2f32.to_bits())));
        }
        if self.baby_zombie {
            tag.insert("IsBaby", Tag::Byte(1));
        }
        if let Some(link) = self.leash {
            link.save(&mut tag);
        }
        if self.gear.left {
            tag.insert("LeftHanded", Tag::Byte(1));
        }
        if self.kind.horse_family() {
            self.save_horse(&mut tag);
        } else if self.kind.nautilus() {
            self.save_nautilus(&mut tag);
        } else if self.kind == Kind::CopperGolem {
            self.save_copper(&mut tag);
        } else if matches!(self.kind, Kind::Fox | Kind::Panda | Kind::Dolphin) {
            self.save_wild(&mut tag);
        } else if let Some(armadillo) = &self.armadillo {
            armadillo.save(&mut tag);
        } else if let Some(goat) = &self.goat {
            goat.save(&mut tag);
        } else if self.kind == Kind::Ocelot {
            tag.insert("Trusting", Tag::Byte(self.cat.trusting.into()));
        } else if self.kind == Kind::PolarBear {
            tag.insert("anger_end_time", Tag::Long(self.wolf.anger_end));
            if let Some(id) = self.wolf.angry_at {
                tag.insert("angry_at", player_tag(id));
            }
        } else if self.kind == Kind::Rabbit {
            tag.insert("RabbitType", Tag::Int(self.rabbit.variant.into()));
            tag.insert("MoreCarrotTicks", Tag::Int(self.rabbit.carrot_ticks));
        } else if self.kind == Kind::Parrot {
            tag.insert("Variant", Tag::Int(self.parrot_variant.into()));
            tag.insert("Sitting", Tag::Byte(self.wolf.sitting.into()));
            if let Some(owner) = self.wolf.owner {
                tag.insert("Owner", player_tag(owner));
            }
        } else if matches!(self.kind, Kind::Wolf | Kind::Cat) {
            self.save_pet(&mut tag);
        } else if self.kind == Kind::HappyGhast {
            self.save_happy_ghast(&mut tag);
        } else if let Some(equipment) = self.equipment() {
            tag.insert("equipment", equipment);
        } else if let Some(item) = &self.saddle {
            tag.insert("equipment", saddle_slot(item.compound(None)));
        }
        if self.kind == Kind::Vex {
            let vex = &self.brain.vex;
            if let Some(uuid) = vex.owner {
                tag.insert("owner", player_tag(uuid));
            }
            if let Some(pos) = vex.origin {
                tag.insert("bound_pos", Tag::IntArray(pos.to_vec()));
            }
            if let Some(remaining) = vex.life {
                tag.insert("life_ticks", Tag::Int(remaining));
            }
            tag.insert("drop_chances", vex_chances());
        }
        if matches!(self.kind, Kind::Evoker | Kind::Illusioner) {
            tag.insert("SpellTicks", Tag::Int(self.brain.casting.ticks));
        }
        if let Some((pos, radius)) = self.home_restriction {
            tag.insert("home_pos", Tag::IntArray(pos.to_vec()));
            tag.insert("home_radius", Tag::Int(radius));
        }
        if let Some(mannequin) = &self.mannequin {
            mannequin.save(&mut tag);
        } else if self.kind == Kind::Allay {
            self.save_allay(&mut tag);
        }
        if self.kind == Kind::Bee {
            self.save_bee(&mut tag);
        }
        if self.kind == Kind::Creeper {
            tag.insert("powered", Tag::Byte(self.powered.into()));
            tag.insert("ignited", Tag::Byte(self.ignited.into()));
            tag.insert("Fuse", Tag::Short(self.fuse as i16));
            tag.insert("ExplosionRadius", Tag::Byte(self.explosion_radius as i8));
        }
        if matches!(self.kind, Kind::Villager | Kind::ZombieVillager) {
            self.save_villager(&mut tag);
        } else if self.kind == Kind::WanderingTrader {
            tag.insert("DespawnDelay", Tag::Int(self.trader.delay));
            if let Some(pos) = self.trader.target {
                tag.insert("wander_target", Tag::IntArray(pos.to_vec()));
            }
            if let Some(pos) = self.trader.home {
                tag.insert("home_pos", Tag::IntArray(pos.to_vec()));
            }
            self.villager.trades.save(&mut tag);
            tag.remove("LastRestock");
            tag.remove("RestocksToday");
        }
        if self.kind == Kind::Villager || self.kind.ageable_nonbreeding() {
            tag.insert("Age", Tag::Int(self.age));
            tag.insert("ForcedAge", Tag::Int(self.forced_age));
            tag.insert("AgeLocked", Tag::Byte(self.age_locked.into()));
        }
        if self.kind.farm_animal() || self.kind == Kind::Parrot {
            tag.insert("Age", Tag::Int(self.age));
            tag.insert("ForcedAge", Tag::Int(self.forced_age));
            tag.insert("AgeLocked", Tag::Byte(self.age_locked.into()));
            tag.insert("InLove", Tag::Int(self.in_love));
            if let Some(uuid) = self.love_cause {
                tag.insert("LoveCause", player_tag(uuid));
            }
        }
        if let Some(cube) = self.sulfur_cube {
            if let Some(body) = self.sulfur_body_item() {
                tag.insert(
                    "equipment",
                    Tag::Compound([("body", body.compound(None))].into_iter().collect()),
                );
                tag.insert(
                    "drop_chances",
                    Tag::Compound([("body", Tag::Float(2f32.to_bits()))].into_iter().collect()),
                );
            }
            tag.insert("pickup_timer", Tag::Int(i32::from(cube.pickup_timer)));
            tag.insert("fuse", Tag::Int(cube.fuse));
            tag.insert("from_bucket", Tag::Byte(cube.from_bucket.into()));
        }
        if let Some(size) = self
            .kind
            .cube_size()
            .or(self.sulfur_cube.map(|cube| cube.size))
        {
            tag.insert("Size", Tag::Int(i32::from(size) - 1));
            tag.insert("wasOnGround", Tag::Byte(self.brain.was_on_ground.into()));
        }
        if let Some(spec) = self.kind.conversion() {
            // The contact flags are transient. ConversionTracker saves only
            // the countdown and the time spent continuously afflicted.
            let time = if self.afflicted() {
                i32::from(self.affliction_time)
            } else {
                -1
            };
            tag.insert(spec.affliction_tag, Tag::Int(time));
            tag.insert(
                spec.countdown_tag,
                Tag::Int(self.conversion_time.map_or(-1, i32::from)),
            );
        }
        if self.kind == Kind::Shulker {
            tag.insert("AttachFace", Tag::Byte(self.brain.shulker_face as i8));
            tag.insert("Peek", Tag::Byte(self.brain.peek as i8));
            tag.insert("Color", Tag::Byte(self.shulker_color() as i8));
            if self.brain.covered {
                self.attributes.save_covered(&mut tag);
            }
        }
        if self.kind == Kind::ElderGuardian
            && let Some(pos) = self.brain.guardian.home
        {
            tag.insert("home_radius", Tag::Int(16));
            tag.insert("home_pos", Tag::IntArray(pos.to_vec()));
        }
        if let Some(warden) = &self.warden {
            warden.save(&mut tag);
        }
        if let Some(ravager) = &self.ravager {
            ravager.save(&mut tag);
        }
        if self.kind == Kind::IronGolem {
            tag.insert("PlayerCreated", Tag::Byte(self.golem.player_created.into()));
            tag.insert("anger_end_time", Tag::Long(self.golem.anger_end));
            if let Some(id) = self.golem.angry_at {
                tag.insert("angry_at", player_tag(id));
            }
        }
        if self.kind == Kind::ZombifiedPiglin {
            tag.insert("anger_end_time", Tag::Long(self.brain.piglin.anger_end));
            if let Some(uuid) = self.brain.piglin.angry_at {
                tag.insert("angry_at", player_tag(uuid));
            }
        }
        if self.kind == Kind::Enderman {
            tag.insert("anger_end_time", Tag::Long(self.brain.enderman.anger_end));
            if let Some(uuid) = self.brain.enderman.angry_at {
                tag.insert("angry_at", player_tag(uuid));
            }
        }
        if let Some(home) = self.creaking_home {
            tag.insert("home_pos", Tag::IntArray(home.to_vec()));
        }
        if self.kind == Kind::Endermite {
            tag.insert("Lifetime", Tag::Int(i32::from(self.endermite_life)));
        }
        if self.kind == Kind::Chicken {
            tag.insert("EggLayTime", Tag::Int(self.egg_time));
            tag.insert("IsChickenJockey", Tag::Byte(self.chicken_jockey.into()));
            tag.insert("variant", Tag::String(self.chicken_variant.id().into()));
        }
        if matches!(self.kind, Kind::Cow | Kind::Pig) {
            tag.insert("variant", Tag::String(self.land_variant.id().into()));
        }
        if !self.kind.farm_sounds().is_empty() {
            tag.insert("sound_variant", Tag::String(self.sound_variant.into()));
        }
        if self.kind == Kind::Mooshroom {
            tag.insert(
                "Type",
                Tag::String(self.mooshroom_variant.serialized_name().into()),
            );
        }
        if self.kind == Kind::Sheep {
            tag.insert("Sheared", Tag::Byte(self.sheared.into()));
            tag.insert("Color", Tag::Byte(self.wool_color as i8));
        } else if self.kind == Kind::Bogged {
            tag.insert("sheared", Tag::Byte(self.sheared.into()));
        } else if self.kind == Kind::SnowGolem {
            tag.insert("Pumpkin", Tag::Byte((!self.sheared).into()));
        }
        if self.glowing_tag {
            tag.insert("Glowing", Tag::Byte(1));
        }
        if self.frozen > 0 {
            tag.insert("TicksFrozen", Tag::Int(self.frozen));
        }
        if self.freeze_locked {
            tag.insert("Paper.FreezeLock", Tag::Byte(1));
        }
        if self.air != self.kind.air_supply() {
            tag.insert("Air", Tag::Short(self.air));
        }
        if self.fire_ticks != 0 {
            tag.insert("Fire", Tag::Short(self.fire_ticks));
        }
        if self.fall_distance != 0. {
            tag.insert("fall_distance", Tag::Double(self.fall_distance.to_bits()));
        }
        if let Some((uuid, ticks)) = self.kill_credit {
            tag.insert(LAST_PLAYER, player_tag(uuid));
            tag.insert(MEMORY_TIME, Tag::Int(i32::from(ticks)));
        }
        self.save_protectors(&mut tag);
        if let Some(chances) = &self.drop_chances {
            chances.save(&mut tag);
        }
        tag
    }
}

#[test]
fn final_living_entities_round_trip() -> io::Result<()> {
    for (id, kind, data) in [
        (
            "minecraft:mooshroom",
            Kind::Mooshroom,
            r#"{Type:"red",Age:-20}"#,
        ),
        (
            "minecraft:mooshroom",
            Kind::Mooshroom,
            r#"{Type:"brown",Age:-24000,AgeLocked:1b}"#,
        ),
        (
            "minecraft:sniffer",
            Kind::Sniffer,
            "{Age:-48000,Brain:{memories:{}}}",
        ),
        (
            "minecraft:sulfur_cube",
            Kind::SulfurCube,
            "{Age:-20,Size:1,wasOnGround:1b,from_bucket:1b,fuse:40,pickup_timer:17}",
        ),
    ] {
        assert_eq!(Kind::from_id(id), Some(kind));
        let mut fields = Mob::new(1, kind, Default::default(), false)?.save();
        let data = crate::nbt::snbt::compound(data).map_err(io::Error::other)?;
        for (key, value) in data.iter() {
            fields.insert(key.clone(), value.clone());
        }
        let restored = Mob::load(2, &fields)?;
        assert_eq!(restored.kind, kind);
        assert_eq!(restored.save(), fields);
    }
    Ok(())
}

#[test]
fn frozen_mobs_keep_the_counter_and_paper_lock() -> io::Result<()> {
    let mut mob = Mob::new(7, Kind::Cow, Default::default(), false)?;
    let old = mob.save();
    assert!(old.get("TicksFrozen").is_none() && old.get("Paper.FreezeLock").is_none());
    assert_eq!(Mob::load(8, &old)?.frozen, 0);
    mob.frozen = 121;
    mob.freeze_locked = true;
    let mut data = mob.save();
    assert_eq!(data.get("TicksFrozen"), Some(&Tag::Int(121)));
    assert_eq!(data.get("Paper.FreezeLock"), Some(&Tag::Byte(1)));
    let restored = Mob::load(8, &data)?;
    assert!(restored.freeze_locked && restored.frozen == 121);
    assert_eq!(data, restored.save());
    data.insert("Paper.FreezeLock", Tag::Byte(2));
    assert!(Mob::load(8, &data).is_err());
    data.insert("Paper.FreezeLock", Tag::Byte(1));
    data.insert("TicksFrozen", Tag::Int(-1));
    assert!(Mob::load(8, &data).is_err());
    Ok(())
}

#[test]
fn opaque_mob_nbt_survives_live_field_updates() -> io::Result<()> {
    use crate::nbt::NbtString;

    let mut mob = Mob::new(1, Kind::Villager, Default::default(), true)?;
    mob.villager.ai.golem_ttl = 20;
    mob.custom_name = Some("Before".into());
    let mut fields = mob.save();
    let opaque_key = NbtString::from_utf16(&[0xd800, 0]);
    let opaque = Tag::List(vec![Tag::Compound(
        [("value", Tag::LongArray(vec![i64::MIN, 42]))]
            .into_iter()
            .collect(),
    )]);
    fields.insert(opaque_key.clone(), opaque.clone());
    let Some(Tag::Compound(data)) = fields.get_mut("VillagerData") else {
        panic!("missing villager data");
    };
    data.insert("mod:job_data", Tag::ByteArray(vec![255, 0, 1]));
    let Some(Tag::Compound(brain)) = fields.get_mut("Brain") else {
        panic!("missing villager brain");
    };
    let Some(Tag::Compound(memories)) = brain.get_mut("memories") else {
        panic!("missing villager memories");
    };
    memories.insert("mod:unmodeled_memory", opaque);
    let Some(Tag::Compound(detection)) = memories.get_mut("minecraft:golem_detected_recently")
    else {
        panic!("missing golem memory");
    };
    detection.insert("mod:memory_data", Tag::Int(42));
    fields.insert(
        "Offers",
        crate::nbt::snbt::compound(
            r#"{Offers:{Recipes:[{buy:{id:"minecraft:wheat",count:20},sell:{id:"minecraft:emerald",count:1},modExtra:42}],modExtra:"trade data"}}"#,
        )
        .unwrap()
        .remove("Offers")
        .unwrap(),
    );

    let mut restored = Mob::load(2, &fields)?;
    assert!(restored.extra_nbt.is_some());
    assert_eq!(restored.save(), fields);
    restored.health = 12.;
    restored.pose.pos[0] = 2.;
    restored.custom_name = None;
    restored.villager.level = 3;
    restored.villager.ai.golem_ttl = 10;
    restored
        .villager
        .trades
        .offers
        .as_mut()
        .map(Arc::make_mut)
        .unwrap()[0]
        .uses = 1;

    let saved = restored.save();
    assert_eq!(
        saved.get_utf16(opaque_key.as_utf16()),
        fields.get_utf16(opaque_key.as_utf16())
    );
    for (path, key, original) in [
        (
            &["VillagerData"][..],
            "mod:job_data",
            Tag::ByteArray(vec![255, 0, 1]),
        ),
        (
            &["Brain", "memories", "minecraft:golem_detected_recently"],
            "mod:memory_data",
            Tag::Int(42),
        ),
        (&["Offers"], "modExtra", Tag::String("trade data".into())),
    ] {
        let mut compound = &saved;
        for step in path {
            let Some(Tag::Compound(nested)) = compound.get(step) else {
                panic!("missing {step}");
            };
            compound = nested;
        }
        assert_eq!(compound.get(key), Some(&original));
    }
    let Some(Tag::Compound(offers)) = saved.get("Offers") else {
        panic!("missing trades");
    };
    let Some(Tag::List(rows)) = offers.get("Recipes") else {
        panic!("missing recipes");
    };
    let [Tag::Compound(recipe)] = rows.as_slice() else {
        panic!("expected one trade recipe");
    };
    assert_eq!(recipe.get("modExtra"), Some(&Tag::Int(42)));
    let reloaded = Mob::load(4, &saved)?;
    assert_eq!(reloaded.health, 12.);
    assert_eq!(reloaded.pose.pos[0], 2.);
    assert!(reloaded.custom_name.is_none());
    assert_eq!(reloaded.villager.level, 3);
    assert_eq!(reloaded.villager.ai.golem_ttl, 10);
    assert_eq!(reloaded.villager.trades.offers.as_ref().unwrap()[0].uses, 1);
    assert_eq!(reloaded.save(), saved);

    for (key, value) in [
        ("OnGround", Tag::Byte(2)),
        ("Health", Tag::Float(f32::NAN.to_bits())),
        ("BukkitValues", Tag::Int(1)),
        ("VillagerData", Tag::String("invalid".into())),
        ("Offers", Tag::List(vec![])),
    ] {
        let mut invalid = saved.clone();
        invalid.insert(key, value);
        assert!(Mob::load(5, &invalid).is_err(), "{key}");
    }
    Ok(())
}

impl Mob {
    /// Preserve opaque fields from a Java record alongside another live entity codec.
    pub(crate) fn apply_saved_extras(
        original: &Compound,
        projection: &Compound,
        fields: &mut Compound,
    ) {
        if let Some(extra) = ExtraNbt::read(original, projection, |_| false) {
            extra.apply(fields);
        }
    }
}

#[test]
fn wave_4b_species_round_trip_ids_dimensions_and_attributes() -> io::Result<()> {
    use crate::attributes::Key;
    use crate::entity_core::EntityTypeIds;
    for (kind, entity_type, protocol_id, name, health, dimensions, speed) in [
        (
            Kind::Giant,
            EntityTypeIds::GIANT,
            60,
            "minecraft:giant",
            100.,
            [3.6f32, 12.],
            0.5,
        ),
        (
            Kind::Illusioner,
            EntityTypeIds::ILLUSIONER,
            69,
            "minecraft:illusioner",
            32.,
            [0.6, 1.95],
            0.5,
        ),
        (
            Kind::Mannequin,
            EntityTypeIds::MANNEQUIN,
            84,
            "minecraft:mannequin",
            20.,
            [0.6, 1.8],
            0.7,
        ),
    ] {
        assert_eq!(Kind::from_id(name), Some(kind));
        assert_eq!(kind.id(), name);
        assert_eq!(entity_type.key(), name);
        assert_eq!(entity_type.id(), protocol_id);
        assert_eq!(kind.max_health(), health);
        assert_eq!(kind.dimensions(), dimensions.map(f64::from));
        assert_eq!(kind.speed(), speed);
        let mob = Mob::new(1, kind, crate::auxiliary::EntityPose::default(), false)?;
        let saved = mob.save();
        let loaded = Mob::load(1, &saved)?;
        assert_eq!(loaded.kind, kind);
        assert_eq!(loaded.health, health);
        assert_eq!(loaded.save(), saved);
        assert_eq!(loaded.kind.hostile(), kind != Kind::Mannequin);
        if kind == Kind::Giant {
            assert_eq!(loaded.melee_damage(), 50.);
            assert!(loaded.native_attribute(Key::Camera).is_some());
        }
        if kind == Kind::Illusioner {
            assert_eq!(loaded.follow_range(), 18.);
            assert!(loaded.armed_archer());
        }
    }
    Ok(())
}

#[test]
fn blaze_and_hoglin_restore_home_restrictions() -> io::Result<()> {
    for kind in [Kind::Blaze, Kind::Hoglin] {
        let mut mob = Mob::new(1, kind, crate::auxiliary::EntityPose::default(), false)?;
        mob.home_restriction = Some(([12, 65, -8], 6));
        let saved = mob.save();
        let loaded = Mob::load(1, &saved)?;
        assert_eq!(loaded.home_restriction, mob.home_restriction);
        assert_eq!(loaded.save(), saved);
    }
    Ok(())
}

#[test]
fn native_farm_animal_checkpoint_round_trips_and_defaults_sound() -> io::Result<()> {
    use crate::nbt::{Limits, read_file, write_file};

    for (kind, sounds) in [
        (Kind::Cow, &["minecraft:classic", "minecraft:moody"][..]),
        (
            Kind::Pig,
            &["minecraft:big", "minecraft:classic", "minecraft:mini"][..],
        ),
        (Kind::Chicken, &["minecraft:classic", "minecraft:picky"][..]),
    ] {
        let mut mob = Mob::new(1, kind, Default::default(), false)?;
        if kind == Kind::Chicken {
            mob.chicken_variant = ChickenVariant::Cold;
        } else {
            mob.land_variant = ChickenVariant::Cold;
        }
        for &sound in sounds {
            mob.sound_variant = sound;
            let saved = mob.save();
            assert_eq!(
                saved.get("variant"),
                Some(&Tag::String("minecraft:cold".into()))
            );
            assert_eq!(saved.get("sound_variant"), Some(&Tag::String(sound.into())));
            let bytes = write_file(&saved).map_err(io::Error::other)?;
            let decoded = read_file(&bytes, Limits::default()).map_err(io::Error::other)?;
            let restored = Mob::load(2, &decoded)?;
            assert_eq!(restored.sound_variant, sound);
            assert_eq!(restored.save(), saved);
        }
        let mut legacy = mob.save();
        legacy.remove("sound_variant");
        assert_eq!(Mob::load(2, &legacy)?.sound_variant, "minecraft:classic");
        legacy.remove("variant");
        let restored = Mob::load(2, &legacy)?;
        assert_eq!(restored.chicken_variant, ChickenVariant::Temperate);
        assert_eq!(restored.land_variant, ChickenVariant::Temperate);
    }
    Ok(())
}
