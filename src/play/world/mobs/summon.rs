//! /summon imports supported standalone entity data into a fresh identity.
//! The command decides the type and position. In particular an explicit {}
//! skips finalizeSpawn, including jockey, variant and equipment rolls.
mod data;
mod identity;
pub(super) mod objects;

use super::store::JavaTree;
use super::*;
use crate::auxiliary::EntityRecord;
use crate::nbt::{Compound, Tag};
use crate::player_data::{Item, StandAppearance};
use crate::thrown::{Kind as Projectile, Thrown};

pub(in crate::play) enum SummonOutcome {
    Spawned(i32),
    Cancelled(i32),
}

impl SummonOutcome {
    pub(in crate::play) fn spawned(self) -> Option<i32> {
        match self {
            Self::Spawned(id) => Some(id),
            Self::Cancelled(_) => None,
        }
    }

    fn command_id(self) -> i32 {
        match self {
            Self::Spawned(id) | Self::Cancelled(id) => id,
        }
    }
}

pub(super) fn number(value: &Tag) -> io::Result<f64> {
    let value = match *value {
        Tag::Byte(n) => f64::from(n),
        Tag::Short(n) => f64::from(n),
        Tag::Int(n) => f64::from(n),
        Tag::Long(n) => n as f64,
        Tag::Float(bits) => f64::from(f32::from_bits(bits)),
        Tag::Double(bits) => f64::from_bits(bits),
        _ => return Err(invalid("expected numeric entity field")),
    };
    if !value.is_finite() {
        return Err(invalid("non-finite entity field"));
    }
    Ok(value)
}

fn vector<const N: usize>(fields: &mut Compound, key: &str) -> io::Result<[f64; N]> {
    let mut out = [0.; N];
    if let Some(tag) = fields.remove(key) {
        let Tag::List(values) = tag else {
            return Err(invalid("expected an entity vector"));
        };
        if values.len() != N {
            return Err(invalid("wrong entity vector length"));
        }
        for (n, value) in out.iter_mut().zip(&values) {
            *n = number(value)?;
        }
    }
    Ok(out)
}

fn flag(fields: &mut Compound, key: &str) -> io::Result<bool> {
    match fields.remove(key) {
        None | Some(Tag::Byte(0)) => Ok(false),
        Some(Tag::Byte(1)) => Ok(true),
        _ => Err(invalid("expected boolean entity flag")),
    }
}

fn pose(pos: [f64; 3], fields: &mut Compound) -> io::Result<EntityPose> {
    fields.remove("id");
    fields.remove("Pos");
    let [yaw, pitch] = vector(fields, "Rotation")?;
    let mut pose = EntityPose {
        pos,
        motion: vector(fields, "Motion")?,
        rotation: [yaw as f32 % 360., (pitch as f32).clamp(-90., 90.)],
        grounded: flag(fields, "OnGround")?,
    };
    pose.validate()?;
    pose.motion = pose.loaded_motion();
    Ok(pose)
}

fn hanging_defaults(fields: &mut Compound, pose: EntityPose, facing: &str, default: i8) {
    if fields.get("block_pos").is_none() {
        fields.insert(
            "block_pos",
            Tag::IntArray(pose.pos.map(|n| n.floor() as i32).to_vec()),
        );
    }
    if fields.get(facing).is_none() {
        fields.insert(facing, Tag::Byte(default));
    }
}

fn gear(fields: &mut Compound, registry: &RegistrySnapshot) -> io::Result<()> {
    let Some(value) = fields.get_mut("equipment") else {
        return Ok(());
    };
    let Tag::Compound(slots) = value else {
        return Err(invalid("invalid summoned equipment"));
    };
    let mut canonical = Compound::new();
    for (key, item) in slots.iter() {
        let Tag::Compound(raw) = item else {
            return Err(invalid("invalid summoned item"));
        };
        if !armor_stands::SLOTS
            .iter()
            .chain(["body", "saddle"].iter())
            .any(|name| *key == *name)
            || raw.iter().any(|(k, _)| {
                !matches!(k.to_string_lossy().as_str(), "id" | "count" | "components")
            })
        {
            return Err(invalid("unsupported summoned equipment"));
        }
        if raw.is_empty() {
            continue;
        }
        let item = objects::item(raw.clone(), registry)?;
        canonical.insert(key.clone(), item.compound(None));
    }
    if canonical.is_empty() {
        fields.remove("equipment");
    } else {
        *slots = canonical;
    }
    Ok(())
}

impl Simulation {
    pub(in crate::play::world) fn capture_template_entities(
        &self,
        key: ChunkPos,
        origin: [i32; 3],
        size: [i32; 3],
    ) -> Vec<(i32, [f64; 3], Compound)> {
        let inside = |pos: [f64; 3]| {
            (0..3).all(|axis| {
                (f64::from(origin[axis])..f64::from(origin[axis] + size[axis])).contains(&pos[axis])
            })
        };
        let mut entries: Vec<_> = self
            .state
            .lock()
            .unwrap()
            .by_chunk
            .get(&key)
            .into_iter()
            .flat_map(|group| group.iter())
            .filter(|mob| mob.health > 0. && inside(mob.pose.pos) && mob.pose.validate().is_ok())
            .map(|mob| (mob.id, mob.pose.pos, mob.save()))
            .collect();
        entries.extend(
            self.stands
                .lock()
                .unwrap()
                .get(&key)
                .into_iter()
                .flatten()
                .filter(|stand| inside(stand.pose.pos))
                .filter_map(|stand| Some((stand.id, stand.pose.pos, stand.save().ok()?))),
        );
        entries
    }

    /// The caller validates the destination and runs on its region owner.
    pub(in crate::play::world) fn place_template_entity(&self, pos: [f64; 3], mut nbt: Compound) {
        let Some(Tag::String(name)) = nbt.get("id") else {
            return;
        };
        let name = name.to_string_lossy();
        if self.registry.id("minecraft:entity_type", &name).is_none() {
            return;
        }
        let Ok(mut pose) = pose(pos, &mut nbt.clone()) else {
            return;
        };
        if let Some(Tag::List(rotation)) = nbt.get("Rotation")
            && let [Tag::Float(yaw), Tag::Float(pitch)] = rotation.as_slice()
        {
            pose.rotation = [*yaw, *pitch].map(f32::from_bits);
        }
        if name == armor_stands::ID {
            if let Ok(stand) = self.template_stand(pose, &nbt) {
                self.stands
                    .lock()
                    .unwrap()
                    .entry(pose.chunk())
                    .or_default()
                    .push(stand);
            }
            return;
        }
        let Some(kind) = Kind::from_id(&name) else {
            return;
        };
        let Ok(uuid) = identity::fresh() else { return };
        let Ok(record) = crate::auxiliary::EntityRecord::create(&name, uuid, pose) else {
            return;
        };
        for (key, value) in record.iter() {
            nbt.insert(key.clone(), value.clone());
        }
        let Ok(id) = self.allocate() else { return };
        let mob = Mob::load(id, &nbt).or_else(|_| {
            for key in ["id", "Pos", "Motion", "Rotation", "OnGround", "UUID"] {
                nbt.remove(key);
            }
            gear(&mut nbt, &self.registry)?;
            self.summon_mob(kind, pose, &nbt, None)
        });
        if let Ok(mut mob) = mob {
            mob.baby_speed = self.baby_zombie_movement_modifier;
            self.state.lock().unwrap().insert(mob);
        }
    }

    pub(super) fn template_stand(
        &self,
        pose: EntityPose,
        raw: &Compound,
    ) -> io::Result<ArmorStand> {
        // A template also stores generic entity fields, including the
        // original position and motion. Import only the supported stand
        // fields and use the same item and pose validation as /summon.
        let mut fields = Compound::new();
        for key in [
            "Tags",
            "Silent",
            "Glowing",
            "Invulnerable",
            "Health",
            "Fire",
            "CustomName",
            "equipment",
            "Invisible",
            "NoGravity",
            "CustomNameVisible",
            "Small",
            "ShowArms",
            "NoBasePlate",
            "Marker",
            "DisabledSlots",
            "Pose",
        ] {
            if let Some(value) = raw.get(key) {
                fields.insert(key, value.clone());
            }
        }
        gear(&mut fields, &self.registry)?;
        self.summon_stand(pose, fields)
    }

    fn summon_stand(&self, pose: EntityPose, fields: Compound) -> io::Result<ArmorStand> {
        let mut stand = ArmorStand::new(self.allocate()?, pose)?;
        self.load_stand(&mut stand, fields)?;
        Ok(stand)
    }

    fn load_stand(&self, stand: &mut ArmorStand, mut fields: Compound) -> io::Result<()> {
        stand.name = None;
        stand.name_component = None;
        stand.scoreboard_tags = crate::auxiliary::EntityTags::read(&fields);
        stand.waypoint = crate::protocol::waypoint::Icon::load(&fields)?;
        fields.remove("locator_bar_icon");
        fields.remove("Tags");
        stand.fire_ticks = 0;
        stand.health = 20.;
        stand.equipment = Default::default();
        stand.silent = flag(&mut fields, "Silent")?;
        stand.glowing = flag(&mut fields, "Glowing")?;
        stand.invulnerable = flag(&mut fields, "Invulnerable")?;
        if let Some(value) = fields.remove("Health") {
            stand.health = number(&value)?.min(20.) as f32;
            if stand.health <= 0.5 {
                return Err(invalid("invalid armor stand health"));
            }
        }
        if let Some(value) = fields.remove("Fire") {
            stand.fire_ticks = (number(&value)? as i16).max(0);
        }
        if let Some(name) = fields.remove("CustomName") {
            let (plain, name) = super::plugin_entities::decode_custom_name(&name)?;
            stand.name = Some(plain.clone());
            stand.name_component = Some((plain, name));
        }
        if let Some(Tag::Compound(mut equipment)) = fields.remove("equipment") {
            for (slot, key) in Arc::make_mut(&mut stand.equipment)
                .iter_mut()
                .zip(armor_stands::SLOTS)
            {
                if let Some(Tag::Compound(item)) = equipment.remove(key) {
                    *slot = Some(Item::parse(&item)?);
                }
            }
            if !equipment.is_empty() {
                return Err(invalid("invalid armor stand equipment slot"));
            }
        }
        fields.insert("id", Tag::String(armor_stands::ID.into()));
        stand.appearance = StandAppearance::parse(&fields, true)?;
        stand.validate(&self.registry)
    }

    fn summon_mob(
        &self,
        mut kind: Kind,
        mut pose: EntityPose,
        fields: &Compound,
        uuid: Option<[u8; 16]>,
    ) -> io::Result<Mob> {
        if !self.allowed(kind) {
            return Err(invalid("hostile mob unavailable on peaceful difficulty"));
        }
        if let Some(Tag::Int(size @ 0..=127)) = fields.get("Size") {
            let n = *size as u8 + 1;
            kind = match kind {
                Kind::Slime(_) => Kind::Slime(n),
                Kind::MagmaCube(_) => Kind::MagmaCube(n),
                Kind::SulfurCube => Kind::SulfurCube,
                _ => return Err(invalid("unexpected cube size")),
            };
        }
        if kind == Kind::Shulker {
            pose.pos = [
                pose.pos[0].floor() + 0.5,
                pose.pos[1].floor(),
                pose.pos[2].floor() + 0.5,
            ];
            pose.motion = [0.; 3];
        }
        let mut mob = Mob::new(self.allocate()?, kind, pose, kind == Kind::ElderGuardian)?;
        if let Some(cube) = &mut mob.sulfur_cube
            && let Some(&Tag::Int(size @ 0..=126)) = fields.get("Size")
        {
            cube.size = size as u8 + 1;
            mob.health = mob.max_health();
        }
        if matches!(
            kind,
            Kind::Villager | Kind::ZombieVillager | Kind::WanderingTrader
        ) {
            mob.villager.set_dimension(self.dimension)?;
        }
        // The living entity codec validates managed fields and retains opaque
        // user data alongside them.
        if let Some(uuid) = uuid {
            mob.uuid = uuid;
        }
        if fields.get("attributes").is_some() {
            mob.attributes = Mob::load_attributes(fields)?;
            if kind == Kind::Shulker && mob.attributes.take_covered()? {
                mob.brain.covered = true;
            }
            mob.health = mob.health.min(mob.max_health());
        }
        if kind == Kind::Illusioner {
            // Explicit entity data bypasses finalizeSpawn's bow.
            mob.brain.bow.unarmed = true;
        }
        let mut saved = mob.save();
        for (key, value) in fields.iter() {
            let tag = match key.to_string_lossy().as_str() {
                "BatFlags" if kind == Kind::Bat => Tag::Byte(number(value)? as i8),
                "ExplosionPower" if kind == Kind::Ghast => Tag::Byte(number(value)? as i8),
                "CanPickUpLoot" | "GotFish" if kind == Kind::Dolphin => {
                    Tag::Byte((number(value)? != 0.).into())
                }
                "Moistness" if kind == Kind::Dolphin => Tag::Int(number(value)? as i32),
                "still_timeout" | "home_radius" if kind == Kind::HappyGhast => {
                    Tag::Int(number(value)? as i32)
                }
                "home_pos" | "drop_chances" if kind == Kind::HappyGhast => value.clone(),
                "Invul" if kind == Kind::Wither => Tag::Int(number(value)? as i32),
                "Variant" if kind == Kind::Parrot => Tag::Int((number(value)? as i32).clamp(0, 4)),
                "Owner" | "Sitting" if kind == Kind::Parrot => value.clone(),
                "LastPoseTick" if kind.camel() => match value {
                    Tag::Long(_) => value.clone(),
                    _ => Tag::Long(number(value)? as i64),
                },
                "size" if matches!(kind, Kind::Phantom(_)) => {
                    Tag::Int((number(value)? as i32).clamp(0, 64))
                }
                "anchor_pos" | "Paper.SpawningEntity" | "Paper.ShouldBurnInDay"
                    if matches!(kind, Kind::Phantom(_)) =>
                {
                    value.clone()
                }
                "Health" => {
                    Tag::Float((number(value)?.min(f64::from(mob.max_health())) as f32).to_bits())
                }
                "Fire" | "Air" | "HurtTime" => Tag::Short(number(value)? as i16),
                _ => value.clone(),
            };
            saved.insert(key.clone(), tag);
        }
        let mut mob = Mob::load(mob.id, &saved)?;
        mob.baby_speed = self.baby_zombie_movement_modifier;
        if matches!(
            kind,
            Kind::Villager | Kind::ZombieVillager | Kind::WanderingTrader
        ) {
            mob.villager.set_dimension(self.dimension)?;
        }
        Ok(mob)
    }

    fn passenger(
        &self,
        pos: [f64; 3],
        fields: &mut Compound,
    ) -> io::Result<Option<(Mob, Option<[u8; 16]>)>> {
        let Some(passengers) = fields.remove("Passengers") else {
            return Ok(None);
        };
        let Tag::List(mut passengers) = passengers else {
            return Err(invalid("invalid summon passengers"));
        };
        if passengers.is_empty() {
            return Ok(None);
        }
        if passengers.len() != 1 {
            return Err(invalid("only one resident passenger supported"));
        }
        let Some(Tag::Compound(mut data)) = passengers.pop() else {
            return Err(invalid("invalid summon passenger"));
        };
        let Some(Tag::String(name)) = data.remove("id") else {
            return Err(invalid("missing passenger type"));
        };
        let kind = Kind::from_id(&name.to_string_lossy())
            .ok_or_else(|| invalid("unsupported passenger type"))?;
        let pose = pose(pos, &mut data)?;
        let uuid = identity::take(&mut data)?;
        gear(&mut data, &self.registry)?;
        let mob = self.summon_mob(kind, pose, &data, uuid)?;
        Ok(Some((mob, uuid)))
    }

    fn summon_tree_record(
        &self,
        name: &str,
        at: EntityPose,
        mut data: Compound,
        depth: usize,
        seen: &mut HashSet<[u8; 16]>,
    ) -> io::Result<Compound> {
        if depth >= 30 || seen.len() >= 16_384 || !JavaTree::supports(name) {
            return Err(invalid("unsupported summon tree"));
        }
        let uuid = identity::take(&mut data)?.map_or_else(identity::fresh, Ok)?;
        if !seen.insert(uuid) {
            return Err(invalid("duplicate UUID in summon tree"));
        }
        let seats = data.remove("Passengers");
        gear(&mut data, &self.registry)?;
        let mut record = if let Some(kind) = Kind::from_id(name) {
            self.summon_mob(kind, at, &data, Some(uuid))?.save()
        } else if let Some(vehicle) = objects::vehicle(name).filter(|_| !self.in_place_java) {
            objects::boat(self, vehicle, at, uuid, data)?.saved_vehicle()?
        } else {
            match name {
                "minecraft:falling_block" if data.get("BlockState").is_none() => {
                    data.insert("BlockState", Tag::String("minecraft:sand".into()));
                }
                "minecraft:ominous_item_spawner" => {
                    if let Some(Tag::Compound(item)) = data.get_mut("item") {
                        *item = match objects::item(item.clone(), &self.registry)?.compound(None) {
                            Tag::Compound(fields) => fields,
                            _ => unreachable!(),
                        };
                    }
                }
                "minecraft:item_frame" | "minecraft:glow_item_frame" => {
                    hanging_defaults(&mut data, at, "Facing", 3);
                }
                "minecraft:painting" => {
                    hanging_defaults(&mut data, at, "facing", 0);
                    if data.get("variant").is_none() {
                        data.insert("variant", Tag::String("minecraft:kebab".into()));
                    }
                }
                _ => {}
            }
            if let Some(item) = data.get_mut("Item")
                && let Tag::Compound(raw) = item
            {
                *item = objects::item(raw.clone(), &self.registry)?.compound(None);
            }
            let mut record = EntityRecord::create(name, uuid, at)?;
            for (key, value) in data.iter() {
                record.insert(key.clone(), value.clone());
            }
            record
        };
        if let Some(Tag::List(seats)) = seats {
            let mut riders = Vec::new();
            for tag in seats {
                let Tag::Compound(mut rider) = tag else {
                    return Err(invalid("invalid summon passenger"));
                };
                let Some(Tag::String(name)) = rider.remove("id") else {
                    return Err(invalid("missing passenger type"));
                };
                let rider_pose = pose(at.pos, &mut rider)?;
                let name = crate::commands::stopwatch_id(&name.to_string_lossy())
                    .ok_or_else(|| invalid("invalid passenger type"))?;
                let fields = self.summon_tree_record(&name, rider_pose, rider, depth + 1, seen)?;
                riders.push(Tag::Compound(fields));
            }
            record.insert("Passengers", Tag::List(riders));
        } else if seats.is_some() {
            return Err(invalid("invalid summon passengers"));
        }
        Ok(record)
    }

    fn summon_tree(
        &self,
        chunks: &Chunks,
        ground: Option<&ground::Ground>,
        name: &str,
        pose: EntityPose,
        fields: Compound,
    ) -> io::Result<i32> {
        if self.in_place_java {
            ground
                .ok_or_else(|| invalid("missing Java entity store"))?
                .activate_java_entities(self)?;
        }
        let mut uuids = HashSet::new();
        let fields = self.summon_tree_record(name, pose, fields, 0, &mut uuids)?;
        let mut tree = JavaTree::load(
            &fields,
            &self.registry,
            self.painting_variants.dimensions(),
            self.dimension,
        )?;
        let chunk = || chunks[&pose.chunk()].chunk.read().unwrap().clone();
        let (id, approved) = tree.prepare_summon(self, chunk)?;
        if !approved {
            return Ok(id);
        }
        let _publication = self.rewards.write().unwrap();
        if name == Cushion::KIND
            && self.cushions.lock().unwrap().values().any(|c| {
                let [x, y, z] = c.pose.pos;
                x.floor() == pose.pos[0].floor()
                    && z.floor() == pose.pos[2].floor()
                    && (y - pose.pos[1]).abs() < 0.25
            })
        {
            return Err(invalid("overlapping cushions"));
        }
        if uuids
            .into_iter()
            .any(|id| self.reserved(id) || ground.is_some_and(|g| g.has_identity(id)))
            || tree.frame_slot().is_some_and(|slot| {
                self.frames
                    .lock()
                    .unwrap()
                    .get(&slot)
                    .is_some_and(Option::is_some)
            })
        {
            return Err(invalid("duplicate mounted entity"));
        }
        tree.publish_assigned(self);
        Ok(id)
    }

    pub(in crate::play) fn summon_plugin(
        &self,
        chunks: &Chunks,
        ground: Option<&ground::Ground>,
        name: &str,
        pose: EntityPose,
        randomize: bool,
        uuid: Option<&str>,
    ) -> io::Result<SummonOutcome> {
        let mut fields = Compound::new();
        if let Some(uuid) = uuid {
            fields.insert("UUID", Tag::String(uuid.into()));
        }
        let Some(kind) = Kind::from_id(name).filter(|_| randomize) else {
            return self.summon_record(chunks, ground, name, pose, fields);
        };
        let uuid = identity::take(&mut fields)?;
        let key = pose.chunk();
        let chunk = || chunks[&key].chunk.read().unwrap().clone();
        let mut mob = self.finalize_plugin_mob(chunks, kind, pose)?;
        if let Some(uuid) = uuid {
            mob.uuid = uuid;
        }
        mob.pose.rotation = pose.rotation;
        [mob.brain.head_yaw, mob.brain.body_yaw] = [pose.rotation[0]; 2];
        let id = mob.id;
        if !self.approve_slime(&mob, SlimeSpawnReason::Command, chunk) {
            return Ok(SummonOutcome::Cancelled(id));
        }
        self.publish_summon(ground, uuid, None, || {
            farming::precipitation::with_level_random(|random| {
                self.insert_spawn(mob, chunk, random)
            })?;
            Ok(SummonOutcome::Spawned(id))
        })
    }

    fn finalize_plugin_mob(
        &self,
        chunks: &Chunks,
        kind: Kind,
        pose: EntityPose,
    ) -> io::Result<Mob> {
        if !self.allowed(kind) {
            return Err(invalid("hostile mob unavailable on peaceful difficulty"));
        }
        use crate::random::RandomSource;
        let base_rolls_already_drawn = kind.cube_size().is_some() || kind.finalize_equipment();
        let (follow_bonus, left_handed) = farming::precipitation::with_level_random(|random| {
            fn roll(random: &mut impl RandomSource, kind: Kind) -> (f64, bool) {
                if kind == Kind::Pillager {
                    random.next_float(); // Captain roll precedes Mob.finalizeSpawn.
                }
                (
                    random.triangle(0., 0.11485000000000001),
                    random.next_float() < 0.05,
                )
            }
            Ok(if base_rolls_already_drawn {
                // Equipment and cube sizing already consume these draws.
                roll(
                    &mut crate::play::world::farming::precipitation::WorkerRandom::from_state(
                        random.state(),
                    )
                    .expect("valid worker random state"),
                    kind,
                )
            } else {
                roll(random, kind)
            })
        })?;
        let mut mob = if kind.cube_size().is_some() {
            self.summon_cube(kind, pose.pos, false)?
        } else {
            let [x, y, z] = self.biome_cell(pose.pos.map(|value| value.floor() as i32));
            let biome = chunks
                .get(&ChunkPos::new(x >> 4, z >> 4))
                .and_then(|loaded| loaded.chunk.read().unwrap().biome(x, y, z).cloned())
                .map_or_else(
                    || "minecraft:plains".to_owned(),
                    |biome| biome.to_string_lossy(),
                );
            let variant_biome = kind.wild_group()
                || matches!(
                    kind,
                    Kind::Wolf
                        | Kind::Frog
                        | Kind::Villager
                        | Kind::ZombieVillager
                        | Kind::ZombieNautilus
                );
            let mut mob = self.prepare_summon(
                kind,
                pose.pos,
                variant_biome.then(|| biome.clone()),
                0,
                None,
            )?;
            if !kind.farm_sounds().is_empty() || kind == Kind::Sheep {
                farming::precipitation::with_level_random(|random| {
                    if kind == Kind::Sheep {
                        self.wild_variant(&mut mob, &biome, random)
                    } else {
                        self.finalize_farm_variants(&mut mob, &biome, random)
                    }
                })?;
            }
            mob
        };

        let follow = crate::attributes::Key::Follow;
        if let Some(attribute) = mob.native_attribute(follow) {
            mob.attributes.add(
                follow,
                attribute.base,
                crate::attributes::Modifier {
                    id: "minecraft:random_spawn_bonus".into(),
                    amount: follow_bonus,
                    op: 1,
                },
            );
        }
        mob.gear.left = left_handed;
        mob.pose.rotation = pose.rotation;
        [mob.brain.head_yaw, mob.brain.body_yaw] = [pose.rotation[0]; 2];
        Ok(mob)
    }

    pub(in crate::play) fn summon_record(
        &self,
        chunks: &Chunks,
        ground: Option<&ground::Ground>,
        name: &str,
        pose: EntityPose,
        mut fields: Compound,
    ) -> io::Result<SummonOutcome> {
        if matches!(
            name,
            "minecraft:end_crystal"
                | "minecraft:area_effect_cloud"
                | "minecraft:ominous_item_spawner"
                | Cushion::KIND
                | "minecraft:item_frame"
                | "minecraft:glow_item_frame"
                | "minecraft:falling_block"
                | tnt::ID
        ) || (objects::vehicle(name).is_some() || displays::DisplayKind::from_id(name).is_some())
            && fields.get("Passengers").is_some()
        {
            return self
                .summon_tree(chunks, ground, name, pose, fields)
                .map(SummonOutcome::Spawned);
        }
        let uuid = identity::take(&mut fields)?;
        let key = pose.chunk();
        if name == "minecraft:ender_dragon" {
            let runtime = self
                .dragon
                .upgrade()
                .ok_or_else(|| invalid("missing dragon runtime"))?;
            let id = self.dragon_id()?;
            let mut record =
                EntityRecord::create(name, uuid.map_or_else(identity::fresh, Ok)?, pose)?;
            for (key, value) in fields.iter() {
                record.insert(key.clone(), value.clone());
            }
            let actor =
                crate::play::world::dragon::Actor::independent(id, &record, &self.registry, false)?;
            return self.publish_summon(ground, uuid, None, || {
                runtime.insert(actor);
                Ok(SummonOutcome::Spawned(id))
            });
        }
        if displays::DisplayKind::from_id(name).is_some() {
            let actor = objects::display(
                self,
                name,
                pose,
                uuid.map_or_else(identity::fresh, Ok)?,
                fields,
            )?;
            return self.publish_summon(ground, uuid, None, || {
                let id = actor.id;
                self.insert_display(actor);
                Ok(SummonOutcome::Spawned(id))
            });
        }
        if matches!(name, "minecraft:item" | "minecraft:experience_orb") {
            let drops = ground.ok_or_else(|| invalid("item simulation unavailable"))?;
            return self.publish_summon(ground, uuid, None, || {
                objects::ground(
                    drops,
                    chunks,
                    name,
                    pose,
                    uuid.map_or_else(identity::fresh, Ok)?,
                    fields,
                )
                .map(SummonOutcome::Spawned)
            });
        }
        if name == armor_stands::ID {
            gear(&mut fields, &self.registry)?;
            let mut actor = self.summon_stand(pose, fields)?;
            if let Some(uuid) = uuid {
                actor.uuid = uuid;
            }
            return self.publish_summon(ground, uuid, None, || {
                let id = actor.id;
                self.stands
                    .lock()
                    .unwrap()
                    .entry(key)
                    .or_default()
                    .push(actor);
                Ok(SummonOutcome::Spawned(id))
            });
        }
        if name == "minecraft:lightning_bolt" {
            let effect_only = flag(&mut fields, "visualOnly")?;
            return self.publish_summon(ground, uuid, None, || {
                self.publish_lightning(chunks, pose.pos, LightningAction::Command, effect_only)
                    .map(SummonOutcome::Spawned)
            });
        }
        if let Some(mut kind) = Projectile::command(name) {
            if let Projectile::LargeFireball { incendiary, .. } = &mut kind {
                *incendiary = self.clock.rules().mob_griefing;
            }
            let shot = Thrown::summon(
                self.allocate()?,
                uuid.map_or_else(identity::fresh, Ok)?,
                kind,
                pose,
                fields,
                self.potions.as_deref(),
                &self.registry,
            )?;
            return self.publish_summon(ground, uuid, None, || {
                let id = shot.id;
                let mut groups = self.shots.lock().unwrap();
                Arc::make_mut(groups.entry(key).or_default())
                    .push(thrown::Flight::new(shot, [0; 16]));
                Ok(SummonOutcome::Spawned(id))
            });
        }
        if let Some(vehicle) = objects::vehicle(name) {
            let boat = objects::boat(
                self,
                vehicle,
                pose,
                uuid.map_or_else(identity::fresh, Ok)?,
                fields,
            )?;
            let id = boat.id;
            return self.publish_summon(ground, uuid, None, || {
                mounts::publish_vehicle(&self.boats, || self.state.lock().unwrap(), boat, None);
                Ok(SummonOutcome::Spawned(id))
            });
        }
        let mut passenger = self.passenger(pose.pos, &mut fields)?;
        let explicit = passenger.as_ref().and_then(|(_, id)| *id);
        let kind = Kind::from_id(name)
            .ok_or_else(|| invalid("unsupported summon data for this entity"))?;
        gear(&mut fields, &self.registry)?;
        let mut mob = self.summon_mob(kind, pose, &fields, uuid)?;
        if let Some((rider, _)) = &mut passenger
            && (!(mob.mount_jockey(rider) || mob.mount_command(rider)) || rider.pose.chunk() != key)
        {
            return Err(invalid("unsupported mob mount and rider"));
        }
        let id = mob.id;
        if !self.approve_slime(&mob, SlimeSpawnReason::Command, || {
            chunks[&key].chunk.read().unwrap().clone()
        }) {
            return Ok(SummonOutcome::Cancelled(id));
        }
        self.publish_summon(ground, uuid, explicit, || {
            let mut state = self.state.lock().unwrap();
            state.insert(mob);
            if let Some((rider, _)) = passenger {
                state.insert(rider);
            }
            Ok(SummonOutcome::Spawned(id))
        })
    }
}

// Keep both halves detached until the initializer and spawn event accept
// the primary. A borrowed chicken is identified again at commit, so an
// initializer can neither overwrite its edits nor steal an occupied seat.
enum PluginJockey {
    New(Box<Mob>),
    Existing(i32, [u8; 16], EntityPose),
}

impl Simulation {
    fn plugin_jockey(
        &self,
        mob: &mut Mob,
        base: Arc<ChunkData>,
    ) -> io::Result<Option<PluginJockey>> {
        use crate::{mobs::SpawnOrigin, random::RandomSource};
        let kind = if mob.baby_zombie && mob.kind.zombie() {
            match mob.brain.jockey.take() {
                Some(false) => {
                    let Some(owner) = self.owner.upgrade() else {
                        return Ok(None);
                    };
                    let mut search = mob.body(mob.pose.pos);
                    for (axis, radius) in [5., 3., 5.].into_iter().enumerate() {
                        search.min[axis] -= radius;
                        search.max[axis] += radius;
                    }
                    let keys: Vec<_> = grid(mob.pose.chunk())
                        .filter(|&key| owner.owns(key))
                        .collect();
                    let state = self.state.lock().unwrap();
                    for key in keys {
                        let Some(group) = state.by_chunk.get(&key) else {
                            continue;
                        };
                        for chicken in group.iter().filter(|m| {
                            m.kind == Kind::Chicken
                                && m.mob_passenger().is_none()
                                && search.intersects_entity(&m.body(m.pose.pos))
                        }) {
                            if chicken.clone().mount_jockey(mob) {
                                return Ok(Some(PluginJockey::Existing(
                                    chicken.id,
                                    chicken.uuid,
                                    chicken.pose,
                                )));
                            }
                        }
                    }
                    return Ok(None);
                }
                Some(true) => Kind::Chicken,
                None => return Ok(None),
            }
        } else if mob.kind == Kind::Spider
            && farming::precipitation::with_level_random(|rng| Ok(rng.next_bounded(100)))? == 0
        {
            Kind::Skeleton
        } else {
            return Ok(None);
        };
        // Drowned and zombie horse jockeys are natural-spawn only.
        let mut other = self.spawn_at(kind, mob.pose, false)?;
        let reason = farming::precipitation::with_level_random(|random| {
            if kind == Kind::Chicken {
                let [x, y, z] = mob.pose.pos.map(|v| v.floor() as i32);
                if let Some(name) = base.biome(x, y, z) {
                    self.wild_variant(&mut other, &name.to_string_lossy(), random)?;
                }
                other.chicken_jockey = true;
                other.spawn_origin = Some(SpawnOrigin::Mount);
                Ok(events::CreatureSpawnReason::Mount)
            } else {
                self.equip(&mut other, random, None);
                other.spawn_origin = mob.spawn_origin;
                Ok(events::CreatureSpawnReason::Default)
            }
        })?;
        if !self.approve_creature(&other, reason, || base) {
            return Ok(None);
        }
        let mounted = if kind == Kind::Chicken {
            other.mount_jockey(mob)
        } else {
            mob.mount_jockey(&mut other)
        };
        Ok(mounted.then(|| PluginJockey::New(Box::new(other))))
    }

    fn publish_plugin_mob(&self, mob: Mob, jockey: Option<PluginJockey>) -> io::Result<()> {
        let mut state = self.state.lock().unwrap();
        match jockey {
            Some(PluginJockey::Existing(id, uuid, pose)) => {
                let chicken = state
                    .by_chunk
                    .get_mut(&pose.chunk())
                    .and_then(|group| {
                        Arc::make_mut(group).iter_mut().find(|m| {
                            m.id == id
                                && m.uuid == uuid
                                && m.kind == Kind::Chicken
                                && m.pose.pos == pose.pos
                                && m.health > 0.
                                && m.mob_passenger().is_none()
                                && m.front_rider().is_none()
                                && m.brain.cart.is_none()
                                && m.brain.mob_mount.is_none()
                        })
                    })
                    .ok_or_else(|| invalid("jockey mount unavailable"))?;
                chicken.chicken_jockey = true;
                chicken.set_mob_passenger(Some(mob.id));
            }
            Some(PluginJockey::New(other)) => state.insert(*other),
            None => {}
        }
        state.insert(mob);
        Ok(())
    }
}

pub(super) fn fishing_identity() -> io::Result<[u8; 16]> {
    identity::fresh()
}

enum PluginActor {
    Mob(Box<Mob>),
    Stand(ArmorStand),
    Boat(Boat),
    Shot(Thrown),
    Bullet(Bullet),
    Hook(fishing::Hook),
    Display(Display),
    Dragon(Box<crate::play::world::dragon::Actor>),
    Tree {
        tree: JavaTree,
        id: i32,
        uuid: [u8; 16],
        pose: EntityPose,
        approved: bool,
    },
}

impl PluginActor {
    fn view(&self) -> PluginEntityView {
        match self {
            Self::Mob(mob) => mob.plugin_spawn_view(),
            Self::Stand(stand) => {
                let mut view = PluginEntityView::new(
                    stand.id,
                    stand.uuid,
                    armor_stands::ID,
                    stand.pose,
                    [0.5, 1.975],
                );
                view.health = Some(stand.health);
                view.max_health = Some((20., 20.));
                view
            }
            Self::Boat(boat) => {
                PluginEntityView::new(boat.id, boat.uuid, boat.kind, boat.pose, [1.375, 0.5625])
            }
            Self::Shot(shot) => {
                let mut view = PluginEntityView::new(shot.id, shot.uuid, shot.kind.id(), shot.pose, [0.25; 2]);
                view.item = Some(shot.item.clone());
                view
            }
            Self::Bullet(bullet) => PluginEntityView::new(
                bullet.id, bullet.uuid, "minecraft:shulker_bullet", bullet.pose, [0.3125; 2],
            ),
            Self::Hook(hook) => {
                let bobber = hook.draft();
                PluginEntityView::new(bobber.id, bobber.uuid, "minecraft:fishing_bobber", bobber.pose, [0.25; 2])
            }
            Self::Display(display) => PluginEntityView::new(
                display.id,
                display.uuid,
                display.kind.id(),
                display.pose,
                [0.; 2],
            ),
            Self::Dragon(actor) => {
                let dragon = &actor.body;
                let mut view = PluginEntityView::new(
                    dragon.id,
                    dragon.uuid,
                    "minecraft:ender_dragon",
                    dragon.pose,
                    [16., 8.],
                );
                view.health = Some(dragon.health);
                view.max_health = Some((200., 200.));
                view
            }
            Self::Tree { id, uuid, pose, .. } => {
                PluginEntityView::new(*id, *uuid, "minecraft:marker", *pose, [0.; 2])
            }
        }
    }

    fn equipment(&self) -> Vec<Option<Item>> {
        match self {
            Self::Mob(mob) => (0..6).map(|index| mob.equipped_item(index)).collect(),
            Self::Stand(stand) => stand.equipment.to_vec(),
            _ => Vec::new(),
        }
    }

    fn apply(&mut self, mut edits: Compound, sim: &Simulation) -> io::Result<()> {
        if let Self::Mob(mob) = self {
            if let Some(Tag::Int(target)) = edits.remove("Target") {
                let owner = sim
                    .owner
                    .upgrade()
                    .ok_or_else(|| invalid("missing spawn owner"))?;
                let local = if (FIRST_ID..END_ID).contains(&target) {
                    sim.state
                        .lock()
                        .unwrap()
                        .by_chunk
                        .iter()
                        .any(|(key, group)| {
                            owner.owns(*key)
                                && group.iter().any(|m| m.id == target && m.health > 0.)
                        })
                } else {
                    sim.players.shot_player(target, &owner).is_some()
                };
                if !local || !mob.edit_plugin_ai(24, target) {
                    return Err(invalid("invalid spawn target"));
                }
            }
            return mob.apply_plugin_spawn(edits, &sim.registry);
        }
        let rotation = edits
            .get("Rotation")
            .is_some()
            .then(|| {
                vector::<2>(&mut edits, "Rotation").map(|values| values.map(|value| value as f32))
            })
            .transpose()?;
        let data = match edits.remove("BukkitValues") {
            Some(Tag::Compound(data)) => Some(data),
            _ => None,
        };
        match self {
            Self::Stand(stand) => {
                if let Some(rotation) = rotation {
                    stand.pose.rotation = rotation;
                    stand.pose.validate()?;
                }
                // Preserve the constructor defaults when the consumer left a
                // property untouched. The armor-stand codec validates all edits.
                let saved = stand.save()?;
                for (name, value) in saved.iter() {
                    if !matches!(
                        name.to_string_lossy().as_str(),
                        "id" | "UUID" | "Pos" | "Rotation" | "Motion" | "OnGround"
                    ) && edits.get(&name.to_string_lossy()).is_none()
                    {
                        edits.insert(name.clone(), value.clone());
                    }
                }
                if let Some(data) = data {
                    stand.persistent_data.replace(data);
                }
                gear(&mut edits, &sim.registry)?;
                sim.load_stand(stand, edits)?;
            }
            Self::Boat(boat) => {
                if let Some(rotation) = rotation {
                    boat.pose.rotation = rotation;
                    boat.pose.validate()?;
                }
                if let Some(name) = edits.remove("CustomName") {
                    boat.set_name_tag(&name)?;
                }
                if edits.get("CustomNameVisible").is_some() {
                    boat.name_visible = flag(&mut edits, "CustomNameVisible")?;
                }
                if let Some(data) = data {
                    boat.persistent_data.replace(data);
                }
            }
            Self::Shot(shot) => {
                use crate::play::{LaunchEdit, LaunchProperties};
                let motion = vector::<3>(&mut edits, "Motion")?;
                let properties = if let Some(Tag::Double(bits)) = edits.remove("damage") {
                    let (Some(Tag::Byte(pickup)), Some(Tag::Byte(pierce))) =
                        (edits.remove("pickup"), edits.remove("PierceLevel"))
                    else {
                        return Err(invalid("incomplete arrow properties"));
                    };
                    LaunchProperties::Arrow {
                        damage: f64::from_bits(bits),
                        critical: flag(&mut edits, "crit")?,
                        pickup: pickup as u8,
                        pierce: Some(pierce as u8),
                    }
                } else if let Some(Tag::Float(bits)) = edits.remove("Yield") {
                    LaunchProperties::Fireball {
                        radius: f32::from_bits(bits),
                        incendiary: flag(&mut edits, "Incendiary")?,
                    }
                } else {
                    LaunchProperties::Unchanged
                };
                if !shot.apply_launch(LaunchEdit { motion, properties }) {
                    return Err(invalid("invalid launch properties"));
                }
                if let Some(data) = data {
                    shot.event_data.replace(data);
                }
                if let Some(rotation) = rotation {
                    shot.pose.rotation = rotation;
                    shot.pose.validate()?;
                }
            }
            Self::Bullet(bullet) => {
                let motion = vector::<3>(&mut edits, "Motion")?;
                if motion.iter().any(|v| v.abs() > crate::drops::motion::MAX_COMPONENT) {
                    return Err(invalid("invalid shulker bullet motion"));
                }
                bullet.pose.motion = motion;
                if let Some(rotation) = rotation {
                    bullet.pose.rotation = rotation;
                }
                bullet.pose.validate()?;
            }
            Self::Hook(hook) => {
                let motion = vector::<3>(&mut edits, "Motion")?;
                let fishing = match edits.remove("Fishing") {
                    Some(Tag::String(value)) => {
                        let mut reply = events::FishingReply::default();
                        reply.read_edits(value.to_string_lossy().split_whitespace())
                            .ok_or_else(|| invalid("invalid fishing launch edits"))?;
                        Some(reply)
                    }
                    _ => None,
                };
                hook.edit_launch(motion, rotation, fishing)?;
            }
            Self::Display(display) => {
                if let Some(rotation) = rotation {
                    display.pose.rotation = rotation;
                    display.pose.validate()?;
                }
            }
            Self::Dragon(actor) => {
                if let Some(Tag::Float(health)) = edits.remove("Health") {
                    let health = f32::from_bits(health);
                    if !health.is_finite() || !(0. ..=200.).contains(&health) || health == 0. {
                        return Err(invalid("invalid dragon spawn health"));
                    }
                    actor.body.health = health;
                }
                if let Some(rotation) = rotation {
                    actor.body.pose.rotation = rotation;
                    actor.body.pose.validate()?;
                }
            }
            Self::Tree { .. } if rotation.is_some() => {
                return Err(invalid("unsupported rotation for this entity"));
            }
            Self::Tree { .. } | Self::Mob(_) => {}
        }
        Ok(())
    }

    fn publish(self, sim: &Simulation, jockey: Option<PluginJockey>) -> io::Result<()> {
        match self {
            Self::Mob(mob) => sim.publish_plugin_mob(*mob, jockey)?,
            Self::Stand(stand) => sim
                .stands
                .lock()
                .unwrap()
                .entry(stand.pose.chunk())
                .or_default()
                .push(stand),
            Self::Boat(boat) => {
                mounts::publish_vehicle(&sim.boats, || sim.state.lock().unwrap(), boat, None)
            }
            Self::Shot(mut shot) => {
                let shooter = if shot.owner != 0 {
                    shot.explicit_owner.take().unwrap_or_default()
                } else {
                    [0; 16]
                };
                let mut flights = sim.shots.lock().unwrap();
                Arc::make_mut(flights.entry(shot.pose.chunk()).or_default())
                    .push(thrown::Flight::new(shot, shooter));
            }
            Self::Bullet(bullet) => sim.bullets.lock().unwrap().entry(bullet.pose.chunk())
                .or_default().push(bullet),
            Self::Hook(hook) => {
                let bobber = hook.draft();
                sim.hooks.lock().unwrap().insert(bobber.owner, bobber.pose.chunk(), hook);
            }
            Self::Display(display) => sim.insert_display(display),
            Self::Dragon(actor) => sim
                .dragon
                .upgrade()
                .ok_or_else(|| invalid("missing dragon runtime"))?
                .insert(*actor),
            Self::Tree { tree, .. } => {
                if tree.frame_slot().is_some_and(|slot| {
                    sim.frames
                        .lock()
                        .unwrap()
                        .get(&slot)
                        .is_some_and(Option::is_some)
                }) {
                    return Err(invalid("duplicate item frame"));
                }
                tree.publish_assigned(sim);
            }
        }
        Ok(())
    }
}

impl Simulation {
    fn prepare_plugin_actor(
        &self,
        chunks: &Chunks,
        ground: Option<&ground::Ground>,
        name: &str,
        pose: EntityPose,
        randomize: bool,
    ) -> io::Result<PluginActor> {
        if let Some(kind) = Kind::from_id(name) {
            let mob = if randomize {
                self.finalize_plugin_mob(chunks, kind, pose)?
            } else {
                let mut mob = self.summon_mob(kind, pose, &Compound::new(), None)?;
                if matches!(
                    kind,
                    Kind::Skeleton
                        | Kind::Stray
                        | Kind::Bogged
                        | Kind::Parched
                        | Kind::WitherSkeleton
                        | Kind::Pillager
                        | Kind::Vindicator
                        | Kind::Vex
                        | Kind::ZombifiedPiglin
                        | Kind::Piglin
                ) {
                    mob.plugin_equipment.get_or_insert_with(Default::default)[0] = Some(None);
                }
                mob
            };
            return Ok(PluginActor::Mob(Box::new(mob)));
        }
        let fields = Compound::new();
        if name == armor_stands::ID {
            return self.summon_stand(pose, fields).map(PluginActor::Stand);
        }
        let uuid = identity::fresh()?;
        if let Some(vehicle) = objects::vehicle(name) {
            return objects::boat(self, vehicle, pose, uuid, fields).map(PluginActor::Boat);
        }
        if let Some(mut kind) = Projectile::command(name) {
            if let Projectile::LargeFireball { incendiary, .. } = &mut kind {
                *incendiary = self.clock.rules().mob_griefing;
            }
            return Thrown::summon(
                self.allocate()?,
                uuid,
                kind,
                pose,
                fields,
                self.potions.as_deref(),
                &self.registry,
            )
            .map(PluginActor::Shot);
        }
        if displays::DisplayKind::from_id(name).is_some() {
            return objects::display(self, name, pose, uuid, fields).map(PluginActor::Display);
        }
        if name == "minecraft:ender_dragon" {
            let record = EntityRecord::create(name, uuid, pose)?;
            let actor = crate::play::world::dragon::Actor::independent(
                self.dragon_id()?,
                &record,
                &self.registry,
                false,
            )?;
            return Ok(PluginActor::Dragon(Box::new(actor)));
        }
        if JavaTree::supports(name) {
            if self.in_place_java {
                ground
                    .ok_or_else(|| invalid("missing Java entity store"))?
                    .activate_java_entities(self)?;
            }
            let mut fields = fields;
            fields.insert(
                "UUID",
                Tag::IntArray(
                    uuid.chunks_exact(4)
                        .map(|chunk| i32::from_be_bytes(chunk.try_into().unwrap()))
                        .collect(),
                ),
            );
            let record = self.summon_tree_record(name, pose, fields, 0, &mut HashSet::new())?;
            let mut tree = JavaTree::load(
                &record,
                &self.registry,
                self.painting_variants.dimensions(),
                self.dimension,
            )?;
            let (id, approved) =
                tree.prepare_summon(self, || chunks[&pose.chunk()].chunk.read().unwrap().clone())?;
            return Ok(PluginActor::Tree {
                tree,
                id,
                uuid,
                pose,
                approved,
            });
        }
        Err(invalid("unsupported plugin entity"))
    }
}

impl WorldAccess {
    /// Run both Java callbacks with a detached native candidate. Nothing
    /// enters an entity store until all edits and owner checks have passed.
    pub fn plugin_spawn_initialized(
        &self,
        name: &str,
        pose: EntityPose,
        randomize: bool,
        initialize: impl FnOnce(&PluginEntityView, &[Option<Item>]) -> io::Result<Option<Compound>>,
    ) -> Result<i32, PluginBlockError> {
        self.plugin_spawn_actor(name, pose, randomize, None, initialize)
    }

    pub fn plugin_spawn_player_projectile(
        &self,
        name: &str,
        pose: EntityPose,
        player: i32,
        owner: [u8; 16],
        rocket: Option<(Item, bool)>,
        initialize: impl FnOnce(&PluginEntityView, &[Option<Item>]) -> io::Result<Option<Compound>>,
    ) -> Result<i32, PluginBlockError> {
        self.plugin_spawn_actor(name, pose, false, Some((player, owner, rocket)), initialize)
    }

    fn plugin_spawn_actor(
        &self,
        name: &str,
        pose: EntityPose,
        randomize: bool,
        source: Option<(i32, [u8; 16], Option<(Item, bool)>)>,
        initialize: impl FnOnce(&PluginEntityView, &[Option<Item>]) -> io::Result<Option<Compound>>,
    ) -> Result<i32, PluginBlockError> {
        use PluginBlockError::Unavailable;
        let store = self.plugin_spawn_store(pose)?;
        let simulation = self.mobs.upgrade().ok_or(Unavailable)?;
        let sim = simulation.get().ok_or(Unavailable)?;
        let ground = self.ground.upgrade();
        let ground = ground.as_ref().and_then(|ground| ground.get());
        let shooter = source.as_ref().map(|&(player, owner, _)| (player, owner));
        let (mut actor, base) = {
            let chunks = store.try_lock().map_err(|_| Unavailable)?;
            Self::validate_plugin_spawn_column(&chunks, pose.chunk())?;
            let actor = match (shooter, name) {
                (Some((player, owner)), "minecraft:fishing_bobber") => {
                    PluginActor::Hook(fishing::Hook::from_source(sim, &chunks, pose, player, owner)
                        .map_err(|_| Unavailable)?)
                }
                (Some((player, owner)), "minecraft:shulker_bullet") => {
                    PluginActor::Bullet(Bullet::from_source(sim.allocate().map_err(|_| Unavailable)?,
                        identity::fresh().map_err(|_| Unavailable)?, player, owner, pose))
                }
                (Some(_), "minecraft:tipped_arrow") => sim.prepare_plugin_actor(&chunks, ground,
                    "minecraft:arrow", pose, randomize).map_err(|_| Unavailable)?,
                _ => sim.prepare_plugin_actor(&chunks, ground, name, pose, randomize)
                    .map_err(|_| Unavailable)?,
            };
            let base = chunks[&pose.chunk()].chunk.read().unwrap().clone();
            (actor, base)
        };
        if let Some((player, owner, rocket)) = source {
            let live = sim.owner.upgrade().ok_or(Unavailable)?;
            if sim.players.shot_player(player, &live) != Some(owner) {
                return Err(Unavailable);
            }
            match &mut actor {
                PluginActor::Shot(shot) => {
                    if let Some((item, attached)) = rocket {
                        *shot = Thrown::player_firework(shot.id, shot.uuid, player, item, pose.pos)
                            .map_err(|_| Unavailable)?;
                        shot.shot_at_angle = !attached;
                        if attached {
                            shot.attached_to = Some(owner);
                            shot.attached_id = player;
                        }
                    }
                    if let Projectile::Arrow(arrow) = &mut shot.kind {
                        arrow.pickup = 1;
                    }
                    if name == "minecraft:tipped_arrow" {
                        shot.item = Item::new("minecraft:tipped_arrow", 1).map_err(|_| Unavailable)?;
                        shot.item.set_potion("minecraft:water", &sim.registry).map_err(|_| Unavailable)?;
                    }
                    shot.dimension = sim.dimension;
                    shot.explicit_owner = Some(owner);
                    shot.owner = player;
                    shot.left_owner = false;
                }
                PluginActor::Hook(_) | PluginActor::Bullet(_) => {}
                _ => return Err(Unavailable),
            }
        }
        // Companion approval can call back into this column. Hold no chunk
        // or simulation locks across it or either primary callback.
        let jockey = match &mut actor {
            PluginActor::Mob(mob) if randomize => {
                sim.plugin_jockey(mob, base).map_err(|_| Unavailable)?
            }
            _ => None,
        };
        let draft = actor.view();
        let Some(edits) = initialize(&draft, &actor.equipment()).map_err(|_| Unavailable)? else {
            return Ok(0);
        };
        if matches!(
            &actor,
            PluginActor::Tree {
                approved: false,
                ..
            }
        ) {
            return Ok(0);
        }
        actor.apply(edits, sim).map_err(|_| Unavailable)?;
        let store = self.plugin_spawn_store(draft.pose)?;
        let chunks = store.try_lock().map_err(|_| Unavailable)?;
        Self::validate_plugin_spawn_column(&chunks, draft.pose.chunk())?;
        let companion = match &jockey {
            Some(PluginJockey::New(other)) => Some(other.uuid),
            _ => None,
        };
        if let Some((player, owner)) = shooter {
            let live = sim.owner.upgrade().ok_or(Unavailable)?;
            if sim.players.shot_player(player, &live) != Some(owner) {
                return Err(Unavailable);
            }
            // A player launch has a fresh runtime ID and UUID, like launch_shot.
            // It can run from a callback on the reward read section.
            actor.publish(sim, None).map_err(|_| Unavailable)?;
            return Ok(draft.id);
        }
        sim.publish_summon(ground, Some(draft.uuid), companion, || {
            actor.publish(sim, jockey)
        })
        .map_err(|_| Unavailable)?;
        Ok(draft.id)
    }
}

impl Mob {
    pub(in crate::play::world) fn plugin_spawn_view(&self) -> PluginEntityView {
        let mut view = PluginEntityView::new(
            self.id,
            self.uuid,
            self.kind.id(),
            self.pose,
            self.dimensions(),
        );
        view.name.clone_from(&self.custom_name);
        view.health = Some(self.health);
        view.max_health = Some((self.max_health(), f64::from(self.base_health())));
        view
    }

    pub(in crate::play::world) fn apply_plugin_spawn(
        &mut self,
        mut edits: Compound,
        registry: &RegistrySnapshot,
    ) -> io::Result<()> {
        if let Some(Tag::Float(bits)) = edits.remove("Health") {
            let health = f32::from_bits(bits);
            if !health.is_finite() || health <= 0. || health > self.max_health() {
                return Err(invalid("invalid spawn health"));
            }
            self.health = health;
        }
        if edits.get("Rotation").is_some() {
            self.pose.rotation = vector::<2>(&mut edits, "Rotation")?.map(|value| value as f32);
            self.pose.validate()?;
            [self.brain.head_yaw, self.brain.body_yaw] = [self.pose.rotation[0]; 2];
        }
        if let Some(name) = edits.remove("CustomName") {
            self.apply_name_component(Some(super::plugin_entities::decode_custom_name(&name)?));
        }
        for (key, value) in [
            ("CustomNameVisible", &mut self.name_visible),
            ("Glowing", &mut self.glowing_tag),
            ("Silent", &mut self.silent),
            ("Invulnerable", &mut self.invulnerable),
            ("NoGravity", &mut self.no_gravity),
            ("NoAI", &mut self.no_ai),
            ("PersistenceRequired", &mut self.persistent),
        ] {
            if edits.get(key).is_some() {
                *value = flag(&mut edits, key)?;
            }
        }
        if edits.get("Bukkit.Aware").is_some() {
            self.brain.unaware = !flag(&mut edits, "Bukkit.Aware")?;
        }
        if edits.get("Aggressive").is_some() {
            self.brain.aggressive = Some(flag(&mut edits, "Aggressive")?);
        }
        if let Some(Tag::Compound(equipment)) = edits.remove("equipment") {
            let slots = self.plugin_equipment.get_or_insert_with(Default::default);
            for (index, key) in armor_stands::SLOTS.iter().enumerate() {
                if let Some(Tag::Compound(item)) = equipment.get(*key) {
                    let item = (!item.is_empty()).then(|| Item::parse(item)).transpose()?;
                    if let Some(item) = &item {
                        crate::menu::metadata(registry, item)?;
                    }
                    slots[index] = Some(item);
                }
            }
        }
        if let Some(Tag::Compound(data)) = edits.remove("BukkitValues") {
            self.persistent_data.replace(data);
        }
        Ok(())
    }
}

pub(crate) fn can_summon(name: &str) -> bool {
    matches!(
        name,
        "minecraft:lightning_bolt"
            | "minecraft:item"
            | "minecraft:experience_orb"
            | tnt::ID
            | "minecraft:falling_block"
    ) || JavaTree::supports(name)
        || Projectile::command(name).is_some()
}

impl World {
    pub(in crate::play) fn summon_command(
        &self,
        view: &View,
        entity: &crate::commands::SummonEntity,
        pos: [f64; 3],
    ) -> io::Result<i32> {
        let name = entity.id.as_str();
        let living_mob = Kind::from_id(name).is_some();
        let mounted = self.in_place_java();
        if self.staged_copy()
            || !game::allowed(pos)
            || !self
                .dimension()
                .build_range()
                .contains(&(pos[1].floor() as i32))
        {
            return Err(invalid("summon position outside writable world"));
        }
        if living_mob && entity.data.is_none() {
            return self.summon(view, name, pos);
        }
        let mut data = entity.data.as_deref().cloned().unwrap_or_default();
        let pose = pose(pos, &mut data)?;
        let key = pose.chunk();
        if !visible(view.center, key) {
            return Err(invalid("summon position outside loaded view"));
        }
        let live = self.live.clone();
        let simulation = self.mobs.clone();
        let ground = self.ground.clone();
        let name = entity.id.clone();
        self.call(view.center, move |chunks| {
            if !live.owns(key)
                || chunks
                    .get(&key)
                    .is_none_or(|c| !c.editable || c.copied || c.writing.strong_count() != 0)
                || ground.get().is_some_and(|g| !g.writable_entities(key))
            {
                return Err(invalid("summon position is not writable"));
            }
            let sim = simulation
                .get()
                .ok_or_else(|| invalid("mob simulation unavailable"))?;
            if mounted
                && JavaTree::supports(&name)
                && (!living_mob || data.get("Passengers").is_some())
            {
                let ground = ground
                    .get()
                    .ok_or_else(|| invalid("missing Java entity store"))?;
                return sim.summon_tree(chunks, Some(ground), &name, pose, data);
            }
            sim.summon_record(chunks, ground.get(), &name, pose, data)
                .map(SummonOutcome::command_id)
        })?
    }
}

#[test]
fn wave_4b_species_are_available_to_summon_commands() {
    for species in [
        "minecraft:giant",
        "minecraft:illusioner",
        "minecraft:mannequin",
    ] {
        assert!(can_summon(species), "{species}");
    }
}

impl Simulation {
    pub(super) fn import_spawner_cart_mob(
        &self,
        kind: Kind,
        pose: EntityPose,
        mut fields: Compound,
    ) -> io::Result<Mob> {
        let uuid = identity::take(&mut fields)?;
        for key in ["id", "Pos", "Rotation", "Passengers"] {
            fields.remove(key);
        }
        gear(&mut fields, &self.registry)?;
        self.summon_mob(kind, pose, &fields, uuid)
    }

    pub(super) fn load_spawner_cart_tree(
        &self,
        name: &str,
        pos: [f64; 3],
        yaw: f32,
        mut fields: Compound,
        equipment: Option<&Tag>,
        random: &mut impl crate::random::RandomSource,
    ) -> io::Result<(JavaTree, HashSet<[u8; 16]>)> {
        let finalize = fields.len() == 1;
        let mut at = pose(pos, &mut fields)?;
        at.rotation = [yaw, 0.];
        let mut uuids = HashSet::new();
        let record = self.summon_tree_record(name, at, fields, 0, &mut uuids)?;
        let mut tree = JavaTree::load(
            &record,
            &self.registry,
            self.painting_variants.dimensions(),
            self.dimension,
        )?;
        if let Some(mob) = tree.root_mob_mut() {
            if finalize {
                let kind = match mob.kind {
                    Kind::Slime(_) => self.finalize_slime(random),
                    Kind::MagmaCube(_) => self.finalize_magma_cube(random),
                    kind => kind,
                };
                let mut fresh = self.spawn_at(kind, at, false)?;
                fresh.uuid = mob.uuid;
                if kind.nether() {
                    fresh.finalize_nether(false, random)?;
                }
                if kind.finalize_equipment() {
                    self.equip(&mut fresh, random, None);
                }
                if kind.horse_family() {
                    fresh.roll_horse(random, None);
                }
                *mob = fresh;
            }
            if let Some(equipment) = equipment {
                self.equip_spawner_cart_mob(mob, equipment, random)?;
            }
            mob.from_spawner = true;
            mob.brain.spawn_animation = true;
        }
        Ok((tree, uuids))
    }

    fn equip_spawner_cart_mob(
        &self,
        mob: &mut Mob,
        equipment: &Tag,
        random: &mut impl crate::random::RandomSource,
    ) -> io::Result<()> {
        let Tag::Compound(fields) = equipment else {
            return Err(invalid("invalid spawner equipment table"));
        };
        let Some(Tag::String(table)) = fields.get("loot_table") else {
            return Err(invalid("missing spawner equipment table"));
        };
        let table = crate::commands::stopwatch_id(&table.to_string_lossy())
            .ok_or_else(|| invalid("invalid spawner equipment table id"))?;
        let Some(loot) = &self.loot else {
            return Ok(());
        };
        let items = loot.spawner_equipment(&table, &self.registry, mob, random)?;
        let chances = fields.get("slot_drop_chances");
        use crate::item_components_crafting::equipment::EquipmentSlot;
        let mut inserted = [false; 8];
        for mut item in items {
            let slot = match item.equippable(&self.registry).map(|data| data.slot) {
                None | Some(EquipmentSlot::Mainhand) => 0,
                Some(EquipmentSlot::Offhand) => 1,
                Some(EquipmentSlot::Feet) => 2,
                Some(EquipmentSlot::Legs) => 3,
                Some(EquipmentSlot::Chest) => 4,
                Some(EquipmentSlot::Head) => 5,
                Some(EquipmentSlot::Body) => 6,
                Some(EquipmentSlot::Saddle) => 7,
            };
            if inserted[slot] {
                continue;
            }
            let key = [
                "mainhand", "offhand", "feet", "legs", "chest", "head", "body", "saddle",
            ][slot];
            let chance = match chances {
                Some(Tag::Compound(map)) => map.get(key),
                value => value,
            }
            .map(number)
            .transpose()?
            .map(|chance| chance as f32);
            if slot >= 2 {
                item.count = 1;
            }
            mob.set_spawner_equipment(slot, item, chance)?;
            inserted[slot] = true;
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests;

#[test]
fn plugin_summon_finalizes_cube_before_insertion_only_when_requested() -> io::Result<()> {
    use crate::play::{CENTER, Roster, time};

    let root = tempfile::tempdir()?;
    let registry = Arc::new(RegistrySnapshot::load(crate::registry::VANILLA_SNAPSHOT)?);
    let settings = PlaySettings::default();
    let (mut world, executor) = World::open(root.path(), settings.rate)?;
    world.registry = Some(registry.clone());
    world.time = Some(time::Time::start(root.path(), &registry, &world, None)?);
    world.install_mobs(
        root.path(),
        registry,
        Roster::default().entities(),
        &settings,
        false,
    )?;
    let (_view, _) = world.watch(CENTER)?;
    let residents = world.mobs.clone();
    let result = world.call(CENTER, move |chunks| -> io::Result<()> {
        let sim = residents.get().unwrap();
        let pose = EntityPose {
            pos: [40.5, 94., 40.5],
            rotation: [90., 10.],
            ..Default::default()
        };
        for (randomize, size, health, uuid) in [
            (false, 1, 4., "00000000-0000-4000-8000-000000000001"),
            (true, 2, 8., "00000000-0000-4000-8000-000000000002"),
        ] {
            let id = sim
                .summon_plugin(
                    chunks,
                    None,
                    "minecraft:sulfur_cube",
                    pose,
                    randomize,
                    Some(uuid),
                )?
                .spawned()
                .unwrap();
            let state = sim.state.lock().unwrap();
            let mob = state.by_chunk[&pose.chunk()]
                .iter()
                .find(|m| m.id == id)
                .unwrap();
            assert_eq!(mob.pose.rotation, pose.rotation);
            assert_eq!(mob.sulfur_cube.unwrap().size, size);
            assert_eq!(mob.health, health);
            assert_eq!(mob.uuid, crate::play::operators::parse_uuid(uuid).unwrap());
        }
        Ok(())
    })?;
    executor.shutdown().unwrap();
    result
}

#[test]
fn item_and_arrow_callback_data_survive_world_reopen() -> io::Result<()> {
    use crate::play::{CENTER, Roster, time};
    let root = tempfile::tempdir()?;
    let registry = Arc::new(RegistrySnapshot::load(crate::registry::VANILLA_SNAPSHOT)?);
    let settings = PlaySettings::default();
    for reopen in [false, true] {
        let (mut world, executor) = World::configured(root.path(), &settings)?;
        world.registry = Some(registry.clone());
        world.install_ground(
            root.path(),
            registry.clone(),
            Default::default(),
            Default::default(),
        )?;
        world.time = Some(time::Time::start(root.path(), &registry, &world, None)?);
        world.install_mobs(
            root.path(),
            registry.clone(),
            Roster::default().entities(),
            &settings,
            false,
        )?;
        let (view, _) = world.watch(CENTER)?;
        let access = world.access();
        roster::Slot::on_region(&world.live, CENTER, move || {
            let pose = EntityPose {
                pos: [40.5, 94., 40.5],
                ..Default::default()
            };
            let hash = |uuid: [u8; 16]| {
                uuid.as_chunks::<4>()
                    .0
                    .iter()
                    .fold(0, |v, word| v ^ i32::from_be_bytes(*word))
            };
            for name in ["minecraft:item", "minecraft:arrow"] {
                let data: Compound = [("plugin:name", Tag::String(name.into()))]
                    .into_iter()
                    .collect();
                if reopen {
                    let entity = access
                        .plugin_entities(0)
                        .into_iter()
                        .find(|e| e.kind == name)
                        .unwrap();
                    assert_eq!(
                        access.plugin_event_persistent_data(entity.id, hash(entity.uuid), None),
                        Ok(data)
                    );
                } else {
                    let tag = |draft: &PluginEntityView, _: &[Option<Item>]| {
                        access
                            .plugin_event_persistent_data(
                                draft.id,
                                hash(draft.uuid),
                                Some(data.clone()),
                            )
                            .unwrap();
                        Ok(Some(Compound::new()))
                    };
                    let id = if name == "minecraft:item" {
                        access.plugin_drop_initialized(pose, Item::new("stone", 1).unwrap(), tag)
                    } else {
                        access.plugin_spawn_initialized(name, pose, false, tag)
                    };
                    assert!(id.unwrap() > 0);
                }
            }
        })?;
        drop(view);
        executor.shutdown().unwrap();
        if !reopen {
            world.save_ground()?;
        }
    }
    Ok(())
}

#[test]
fn plugin_spawn_applies_target_awareness_and_projectile_edits_before_publication() -> io::Result<()>
{
    use crate::play::{CENTER, Roster, time};
    let root = tempfile::tempdir()?;
    let registry = Arc::new(RegistrySnapshot::load(crate::registry::VANILLA_SNAPSHOT)?);
    let settings = PlaySettings::default();
    let (mut world, executor) = World::configured(root.path(), &settings)?;
    world.registry = Some(registry.clone());
    world.time = Some(time::Time::start(root.path(), &registry, &world, None)?);
    world.install_mobs(
        root.path(),
        registry,
        Roster::default().entities(),
        &settings,
        false,
    )?;
    let (_view, _) = world.watch(CENTER)?;
    let access = world.access();
    roster::Slot::on_region(&world.live, CENTER, move || {
        let pose = EntityPose {
            pos: [40.5, 94., 40.5],
            ..Default::default()
        };
        let spawn = |name, edits| {
            access
                .plugin_spawn_initialized(name, pose, false, |_, _| Ok(Some(edits)))
                .unwrap()
        };
        let previous = spawn("minecraft:cow", Compound::new());
        let third = spawn("minecraft:cow", Compound::new());
        let mob = spawn(
            "minecraft:zombie",
            [
                ("Target", Tag::Int(previous)),
                ("Bukkit.Aware", Tag::Byte(0)),
            ]
            .into_iter()
            .collect(),
        );
        assert_eq!(access.plugin_mob_ai(mob), Some([previous, 0, 0]));
        assert_eq!(access.plugin_edit_mob_ai(mob, 24, third), Ok(true));
        assert_eq!(access.plugin_edit_mob_ai(mob, 25, 1), Ok(true));
        assert_eq!(access.plugin_mob_ai(mob), Some([third, 1, 0]));
        assert_eq!(access.plugin_edit_mob_ai(mob, 24, 0), Ok(true));
        assert_eq!(access.plugin_mob_ai(mob), Some([0, 1, 0]));
        let motion = [0_f64, 1., -2.];
        let mut key = None;
        let data: Compound = [("plugin:launch", Tag::Int(1))].into_iter().collect();
        let arrow = access
            .plugin_spawn_initialized("minecraft:arrow", pose, false, |draft, _| {
                let hash = draft
                    .uuid
                    .as_chunks::<4>()
                    .0
                    .iter()
                    .fold(0, |v, b| v ^ i32::from_be_bytes(*b));
                key = Some((draft.id, hash));
                access
                    .plugin_event_persistent_data(draft.id, hash, Some(data.clone()))
                    .unwrap();
                Ok(Some(
                    [
                        (
                            "Motion",
                            Tag::List(motion.map(|n| Tag::Double(n.to_bits())).to_vec()),
                        ),
                        ("damage", Tag::Double(5.5_f64.to_bits())),
                        ("crit", Tag::Byte(1)),
                        ("pickup", Tag::Byte(2)),
                        ("PierceLevel", Tag::Byte(3)),
                    ]
                    .into_iter()
                    .collect(),
                ))
            })
            .unwrap();
        let (id, hash) = key.unwrap();
        assert_eq!(id, arrow);
        assert_eq!(
            access.plugin_event_persistent_data(id, hash, None),
            Ok(data)
        );
        assert!(
            access
                .plugin_event_persistent_data(id, !hash, None)
                .is_err()
        );
        assert_eq!(access.plugin_entities(arrow)[0].pose.motion, motion);
        assert_eq!(
            access.plugin_projectile_properties(arrow),
            Some(crate::play::LaunchProperties::Arrow {
                damage: 5.5,
                critical: true,
                pickup: 2,
                pierce: Some(3),
            })
        );
    })?;
    executor.shutdown().unwrap();
    Ok(())
}

#[test]
fn summon_initializer_and_spawn_veto_leave_only_the_approved_identity() -> io::Result<()> {
    use crate::play::{CENTER, Roster, time};

    let root = tempfile::tempdir()?;
    let registry = Arc::new(RegistrySnapshot::load(crate::registry::VANILLA_SNAPSHOT)?);
    let settings = PlaySettings::default();
    let (mut world, executor) = World::configured(root.path(), &settings)?;
    world.registry = Some(registry.clone());
    world.time = Some(time::Time::start(root.path(), &registry, &world, None)?);
    world.install_mobs(
        root.path(),
        registry,
        Roster::default().entities(),
        &settings,
        false,
    )?;
    let (_view, _) = world.watch(CENTER)?;
    let access = world.access();

    roster::Slot::on_region(&world.live, CENTER, move || {
        let pose = EntityPose {
            pos: [40.5, 94., 40.5],
            ..Default::default()
        };
        let mut identities = Vec::new();
        for (randomize, verdict) in [(false, -1), (true, 0), (false, 1), (true, 1)] {
            let result = access.plugin_spawn_initialized(
                "minecraft:skeleton",
                pose,
                randomize,
                |draft, equipment| {
                    assert!(draft.id > 0);
                    assert_eq!(access.plugin_entities(draft.id).len(), 0);
                    assert!(
                        !access
                            .plugin_entities_in_chunk(CENTER.x, CENTER.z)
                            .iter()
                            .any(|view| view.uuid == draft.uuid)
                    );
                    assert_eq!(
                        equipment[0].as_ref().map(|item| item.id.as_str()),
                        randomize.then_some("minecraft:bow")
                    );
                    identities.push((draft.id, draft.uuid));
                    match verdict {
                        -1 => Err(io::Error::other("initializer failed")),
                        0 => Ok(None),
                        _ => {
                            let mut edits = Compound::new();
                            edits.insert("Health", Tag::Float(6f32.to_bits()));
                            edits.insert("CustomName", Tag::String("configured".into()));
                            Ok(Some(edits))
                        }
                    }
                },
            );
            let (id, uuid) = *identities.last().unwrap();
            match verdict {
                -1 => assert_eq!(result, Err(PluginBlockError::Unavailable)),
                0 => assert_eq!(result, Ok(0)),
                _ => assert_eq!(result, Ok(id)),
            }
            let views = access.plugin_entities(id);
            if verdict == 1 {
                assert_eq!(views.len(), 1);
                assert_eq!(views[0].uuid, uuid);
                assert_eq!(views[0].health, Some(6.));
                assert!(
                    access
                        .plugin_entities_in_chunk(CENTER.x, CENTER.z)
                        .iter()
                        .any(|view| view.uuid == uuid && view.id == id)
                );
            } else {
                assert!(views.is_empty());
                assert!(
                    !access
                        .plugin_entities_in_chunk(CENTER.x, CENTER.z)
                        .iter()
                        .any(|view| view.uuid == uuid)
                );
            }
        }
        assert!(
            identities
                .windows(2)
                .all(|pair| pair[0].0 != pair[1].0 && pair[0].1 != pair[1].1)
        );
    })?;
    executor.shutdown().unwrap();
    Ok(())
}

#[test]
fn plugin_jockey_precedes_initializer_and_event_only_for_randomized_spawns() -> io::Result<()> {
    use crate::play::{CENTER, Roster, time};
    use crate::random::RandomSource;
    use farming::precipitation::{WorkerRandom, with_level_random};
    let root = tempfile::tempdir()?;
    let registry = Arc::new(RegistrySnapshot::load(crate::registry::VANILLA_SNAPSHOT)?);
    let riders = Arc::new(std::sync::Mutex::new(Vec::new()));
    let mut settings = PlaySettings::default();
    let events = riders.clone();
    settings.creature_spawn_events = Some(Arc::new(move |event| {
        if event.kind == "minecraft:skeleton" {
            events.lock().unwrap().push(event.id);
        }
        true
    }));
    let (mut world, executor) = World::configured(root.path(), &settings)?;
    world.registry = Some(registry.clone());
    world.time = Some(time::Time::start(root.path(), &registry, &world, None)?);
    world.install_mobs(
        root.path(),
        registry,
        Roster::default().entities(),
        &settings,
        false,
    )?;
    let (_view, _) = world.watch(CENTER)?;
    let access = world.access();
    let residents = world.mobs.clone();
    roster::Slot::on_region(&world.live, CENTER, move || {
        let pose = EntityPose {
            pos: [40.5, 94., 40.5],
            ..Default::default()
        };
        for (randomize, accept) in [(false, true), (true, false), (true, true)] {
            // Advance to a known successful spider roll after the base
            // follow-range and left-handed draws, without drawing it yet.
            let before = with_level_random(|rng| {
                loop {
                    let mut peek = WorkerRandom::from_state(rng.state()).unwrap();
                    peek.triangle(0., 0.11485000000000001);
                    peek.next_float();
                    if peek.next_bounded(100) == 0 {
                        break;
                    }
                    rng.next_float();
                }
                Ok(rng.state().seed)
            })
            .unwrap();
            riders.lock().unwrap().clear();
            let mut primary = 0;
            let result = access
                .plugin_spawn_initialized("minecraft:spider", pose, randomize, |draft, _| {
                    primary = draft.id;
                    let events = riders.lock().unwrap();
                    assert_eq!(events.len(), usize::from(randomize));
                    assert!(access.plugin_entities(primary).is_empty());
                    for &id in events.iter() {
                        assert!(access.plugin_entities(id).is_empty());
                    }
                    Ok(accept.then(Compound::new))
                })
                .unwrap();
            assert_eq!(result, if accept { primary } else { 0 });
            if !randomize {
                assert_eq!(
                    before,
                    with_level_random(|rng| Ok(rng.state().seed)).unwrap()
                );
            }
            let sim = residents.get().unwrap();
            let state = sim.state.lock().unwrap();
            let find = |id| {
                state
                    .by_chunk
                    .get(&CENTER)
                    .and_then(|group| group.iter().find(|mob| mob.id == id))
            };
            assert_eq!(find(primary).is_some(), accept);
            if randomize {
                let rider = riders.lock().unwrap()[0];
                assert_eq!(find(rider).is_some(), accept);
                if accept {
                    assert_eq!(find(primary).unwrap().mob_passenger(), Some(rider));
                    assert_eq!(find(rider).unwrap().brain.mob_mount, Some(primary));
                }
            } else {
                assert_eq!(find(primary).unwrap().mob_passenger(), None);
            }
        }
    })?;
    executor.shutdown().unwrap();
    Ok(())
}

#[test]
fn spawner_cart_loads_non_mobs_and_equips_and_approves_entire_mounted_mob_trees() -> io::Result<()>
{
    use crate::play::{CENTER, Roster, time};
    use crate::random::LegacyRandomSource;
    use std::sync::atomic::{AtomicBool, Ordering};

    let root = tempfile::tempdir()?;
    let registry = Arc::new(RegistrySnapshot::load(crate::registry::VANILLA_SNAPSHOT)?);
    let veto = Arc::new(AtomicBool::new(true));
    let cancel = veto.clone();
    let settings = PlaySettings {
        creature_spawn_events: Some(Arc::new(move |event| {
            assert!(matches!(event.reason, events::CreatureSpawnReason::Spawner));
            event.kind != "minecraft:pig" || !cancel.load(Ordering::Relaxed)
        })),
        ..Default::default()
    };
    let (mut world, executor) = World::open(root.path(), settings.rate)?;
    world.registry = Some(registry.clone());
    world.time = Some(time::Time::start(root.path(), &registry, &world, None)?);
    world.install_mobs(
        root.path(),
        registry,
        Roster::default().entities(),
        &settings,
        false,
    )?;
    let (_view, _) = world.watch(CENTER)?;
    let residents = world.mobs.clone();
    let result = world.call(CENTER, move |chunks| -> io::Result<()> {
        let sim = residents.get().unwrap();
        let pos = [40.5, 94., 40.5];
        let key = EntityPose { pos, ..Default::default() }.chunk();
        let snapshot = || chunks[&key].chunk.read().unwrap().clone();
        let parse = |s| crate::nbt::snbt::compound(s).map_err(io::Error::other);
        let mut rng = LegacyRandomSource::new(42);
        let (mut stand, _) = sim.load_spawner_cart_tree(
            "minecraft:armor_stand", pos, 45., parse(r#"{id:"minecraft:armor_stand"}"#)?,
            None, &mut rng,
        )?;
        assert!(stand.prepare_spawner(sim, snapshot)?);
        {
            let _publish = sim.rewards.write().unwrap();
            stand.publish_assigned(sim);
        }
        assert!(sim.stands.lock().unwrap()[&key].iter().any(|stand| stand.pose.pos == pos));

        let data = parse(
            r#"{id:"minecraft:skeleton",Passengers:[{id:"minecraft:pig",Age:-30,Pos:[0.0d,0.0d,0.0d]}]}"#,
        )?;
        let equipment = Tag::Compound(parse(
            r#"{loot_table:"minecraft:equipment/trial_chamber_ranged",slot_drop_chances:{mainhand:0.75f}}"#,
        )?);
        let (mut rejected, rejected_ids) = sim.load_spawner_cart_tree(
            "minecraft:skeleton", pos, 90., data.clone(), Some(&equipment), &mut rng,
        )?;
        assert!(!rejected.prepare_spawner(sim, snapshot)?);
        assert!(rejected_ids.iter().all(|id| !sim.reserved(*id)));

        veto.store(false, Ordering::Relaxed);
        let (mut approved, ids) = sim.load_spawner_cart_tree(
            "minecraft:skeleton", pos, 90., data, Some(&equipment), &mut rng,
        )?;
        assert_eq!(ids.len(), 2);
        let root = approved.root_mob_mut().unwrap();
        assert_eq!(root.equipped_item(0).unwrap().id, "minecraft:bow");
        assert_eq!(root.drop_chance(0), Some(0.75));
        assert!(root.from_spawner);
        assert!(approved.prepare_spawner(sim, snapshot)?);
        {
            let _publish = sim.rewards.write().unwrap();
            approved.publish_assigned(sim);
        }
        let state = sim.state.lock().unwrap();
        let group = &state.by_chunk[&key];
        let mount = group.iter().find(|m| m.kind == Kind::Skeleton && ids.contains(&m.uuid)).unwrap();
        let rider = group.iter().find(|m| m.kind == Kind::Pig && ids.contains(&m.uuid)).unwrap();
        assert_eq!(mount.mob_passenger(), Some(rider.id));
        assert_eq!(rider.brain.mob_mount, Some(mount.id));
        assert_eq!((rider.pose.pos, rider.age), (pos, -30));
        Ok(())
    })?;
    executor.shutdown().unwrap();
    result
}

#[test]
fn native_vehicle_command_publishes_ordered_nested_passengers_and_rejects_entire_invalid_tree()
-> io::Result<()> {
    use crate::commands::{Command, CommandSet};
    use crate::play::CENTER;

    let root = tempfile::tempdir()?;
    let (world, executor, _) =
        super::live_loot_tests::world(root.path(), &[], PlaySettings::default())?;
    assert!(!world.in_place_java());
    let (view, _) = world.watch(CENTER)?;
    let sim = world.mobs.get().unwrap();
    let pos = [40.5, 94., 40.5];
    let summon = |input| {
        let Command::Summon { entity, pos } = CommandSet::all()
            .parse(input, pos, &sim.registry)
            .map_err(io::Error::other)?
        else {
            panic!("expected summon command");
        };
        world.summon_command(&view, &entity, pos)
    };

    let boat = summon(
        r#"summon oak_boat ~ ~ ~ {Passengers:[{id:"cow",Passengers:[{id:"chicken"}]},{id:"pig"}]}"#,
    )?;
    let key = EntityPose {
        pos,
        ..Default::default()
    }
    .chunk();
    let assert_tree = || {
        // Match both sides while holding the collections in publication order.
        let state = sim.state.lock().unwrap();
        let boats = sim.boats.lock().unwrap();
        let vessel = boats[&key].iter().find(|entry| entry.id == boat).unwrap();
        let riders: Vec<_> = vessel
            .mob_seats()
            .map(|(id, rider)| (*id, rider.kind))
            .collect();
        assert_eq!(
            riders.iter().map(|(_, kind)| *kind).collect::<Vec<_>>(),
            ["minecraft:cow", "minecraft:pig"]
        );
        let group = &state.by_chunk[&key];
        let cow = group.iter().find(|mob| mob.id == riders[0].0).unwrap();
        let pig = group.iter().find(|mob| mob.id == riders[1].0).unwrap();
        let chicken = group.iter().find(|mob| mob.kind == Kind::Chicken).unwrap();
        assert_eq!(cow.brain.cart, Some(boat));
        assert_eq!(pig.brain.cart, Some(boat));
        assert_eq!(cow.mob_passenger(), Some(chicken.id));
        assert_eq!(chicken.brain.mob_mount, Some(cow.id));
    };
    assert_tree();

    let duplicate = r#"summon oak_boat ~ ~ ~ {Passengers:[{id:"cow",UUID:"00000000-0000-4000-8000-000000000001"},{id:"pig",UUID:"00000000-0000-4000-8000-000000000001"}]}"#;
    assert!(summon(duplicate).is_err());
    assert!(summon(r#"summon oak_chest_boat ~ ~ ~ {Passengers:[{id:"cow"},{id:"pig"}]}"#).is_err());
    let occupied = r#"summon oak_chest_boat ~ ~ ~ {Passengers:[{id:"cow",UUID:"00000000-0000-4000-8000-000000000001"}]}"#;
    assert!(summon(occupied).is_ok());
    assert!(summon(occupied).is_err());
    assert_eq!(sim.boats.lock().unwrap()[&key].len(), 2);
    assert_tree();

    executor.shutdown().unwrap();
    Ok(())
}
