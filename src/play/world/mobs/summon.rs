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
            let Tag::String(name) = name else {
                return Err(invalid("invalid armor stand name"));
            };
            if !crate::anvil::valid_name(&name) {
                return Err(invalid("invalid armor stand name"));
            }
            stand.name = Some(name.to_string_lossy());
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

    fn java_summon_record(
        &self,
        name: &str,
        at: EntityPose,
        mut data: Compound,
        depth: usize,
        seen: &mut HashSet<[u8; 16]>,
    ) -> io::Result<Compound> {
        if depth >= 30 || seen.len() >= 16_384 || !JavaTree::supports(name) {
            return Err(invalid("unsupported mounted Java summon tree"));
        }
        let uuid = identity::take(&mut data)?.map_or_else(identity::fresh, Ok)?;
        if !seen.insert(uuid) {
            return Err(invalid("duplicate UUID in summon tree"));
        }
        let seats = data.remove("Passengers");
        gear(&mut data, &self.registry)?;
        let mut record = if let Some(kind) = Kind::from_id(name) {
            self.summon_mob(kind, at, &data, Some(uuid))?.save()
        } else {
            match name {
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
                let fields = self.java_summon_record(
                    &name.to_string_lossy(),
                    rider_pose,
                    rider,
                    depth + 1,
                    seen,
                )?;
                riders.push(Tag::Compound(fields));
            }
            record.insert("Passengers", Tag::List(riders));
        } else if seats.is_some() {
            return Err(invalid("invalid summon passengers"));
        }
        Ok(record)
    }

    fn summon_java_tree(
        &self,
        chunks: &Chunks,
        ground: &ground::Ground,
        name: &str,
        pose: EntityPose,
        fields: Compound,
    ) -> io::Result<i32> {
        ground.activate_java_entities(self)?;
        let mut uuids = HashSet::new();
        let fields = self.java_summon_record(name, pose, fields, 0, &mut uuids)?;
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
        if uuids
            .into_iter()
            .any(|id| self.reserved(id) || ground.has_identity(id))
            || tree.frame_slot().is_some_and(|slot| {
                self.frames
                    .lock()
                    .unwrap()
                    .get(&slot)
                    .is_some_and(Option::is_some)
            })
        {
            return Err(invalid("duplicate mounted Java entity"));
        }
        tree.publish_assigned(self);
        Ok(id)
    }

    pub(in crate::play) fn summon_record(
        &self,
        chunks: &Chunks,
        ground: Option<&ground::Ground>,
        name: &str,
        pose: EntityPose,
        mut fields: Compound,
    ) -> io::Result<SummonOutcome> {
        let uuid = identity::take(&mut fields)?;
        let key = pose.chunk();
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
        if name == tnt::ID {
            let fuse = objects::int(&mut fields, "fuse", 80)?;
            let radius = fields
                .remove("explosion_power")
                .as_ref()
                .map_or(Ok(f64::from(tnt::POWER)), number)?;
            if !(1..=i32::from(i16::MAX)).contains(&fuse) || !(0.0..=16.0).contains(&radius) {
                return Err(invalid("invalid summoned TNT fuse or power"));
            }
            let actor = tnt::Primed {
                id: self.allocate()?,
                uuid: uuid.map_or_else(identity::fresh, Ok)?,
                pose,
                fuse,
                radius: radius as f32,
                owner: None,
                ticks: 0,
                portal_cooldown: 0,
                used_portal: false,
                precise: false,
            };
            return self.publish_summon(ground, uuid, None, || {
                self.publish_tnt(vec![actor]);
                Ok(SummonOutcome::Spawned(actor.id))
            });
        }
        if name == "minecraft:falling_block" {
            let state = match fields.remove("BlockState") {
                None => BlockState::new("minecraft:sand"),
                Some(Tag::Compound(block)) => {
                    BlockState::from_nbt(block).map_err(io::Error::other)?
                }
                _ => return Err(invalid("invalid summoned falling block state")),
            };
            if self
                .registry
                .chunk_metadata(&state)
                .is_none_or(|meta| meta.is_air || meta.has_block_entity)
            {
                return Err(invalid("unsupported summoned falling block state"));
            }
            let ticks = objects::int(&mut fields, "Time", 0)?;
            let hurt = fields
                .remove("FallHurtAmount")
                .as_ref()
                .map_or(Ok(2.), number)?;
            if !(0..=600).contains(&ticks) || !(0.0..=384.0).contains(&hurt) {
                return Err(invalid("invalid summoned falling block time or damage"));
            }
            let actor = Falling {
                id: self.allocate()?,
                uuid: uuid.map_or_else(identity::fresh, Ok)?,
                pose,
                state,
                start: pose.pos.map(|n| n.floor() as i32),
                ticks,
                precise: false,
                landing: Default::default(),
                portal_cooldown: 0,
                distance: 0.,
                hurt: if flag(&mut fields, "HurtEntities")? {
                    hurt as f32
                } else {
                    0.
                },
            };
            if !self.in_place_java {
                actor.save()?;
            }
            let id = actor.id;
            return self.publish_summon(ground, uuid, None, || {
                self.publish_falls(vec![actor]);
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
        let mut passenger = self.passenger(pose.pos, &mut fields)?;
        let explicit = passenger.as_ref().and_then(|(_, id)| *id);
        if let Some(vehicle) = objects::vehicle(name) {
            let mut boat = objects::boat(
                self,
                vehicle,
                pose,
                uuid.map_or_else(identity::fresh, Ok)?,
                fields,
            )?;
            let id = boat.id;
            if let Some((rider, _)) = passenger.as_mut() {
                if vehicle != Boat::CART || rider.kind == Kind::Shulker {
                    return Err(invalid("unsupported vehicle passenger"));
                }
                rider.pose.pos[1] += 0.1875;
                rider.pose.motion = [0.; 3];
                rider.pose.grounded = false;
                rider.brain.cart = Some(id);
                boat.set_occupant(rider);
                if !self.approve_slime(rider, SlimeSpawnReason::Command, || {
                    chunks[&key].chunk.read().unwrap().clone()
                }) {
                    return Err(invalid("passenger spawn cancelled"));
                }
            }
            return self.publish_summon(ground, uuid, explicit, || {
                let mut boats = self.boats.lock().unwrap();
                if let Some((rider, _)) = passenger {
                    let mut state = self.state.lock().unwrap();
                    state.insert(rider);
                    boats.entry(key).or_default().push(boat);
                } else {
                    boats.entry(key).or_default().push(boat);
                }
                Ok(SummonOutcome::Spawned(id))
            });
        }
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
                return sim.summon_java_tree(chunks, ground, &name, pose, data);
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
}
