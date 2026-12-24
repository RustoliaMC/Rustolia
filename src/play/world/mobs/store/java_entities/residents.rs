//! Standalone Java residents use the same live indexes as native entities.
//! The native checkpoint codecs reject extra keys, so project only fields
//! understood by each codec and retain the original alongside that projection.
use super::*;
use crate::level::BuiltinDimension;
use crate::play::world::dragon::Actor;
use crate::player_data::Item;
use crate::thrown::Thrown;

mod projectiles;

pub(in crate::play::world::mobs) enum Resident {
    Flight(Thrown, Uuid),
    Bullet(Bullet, Uuid),
    Eye(eyes::Eye),
    Tnt(tnt::Primed),
    Fall(Falling),
    Cloud(cloud::Resident),
    Crystal(Crystal),
    Dragon(Box<Actor>),
    Spawner(ominous::Spawner),
    Cushion(Cushion),
    Fang(fangs::Fang),
}

fn uuid_tag(uuid: Uuid) -> Tag {
    Tag::IntArray(
        uuid.as_chunks::<4>()
            .0
            .iter()
            .copied()
            .map(i32::from_be_bytes)
            .collect(),
    )
}

fn reference(fields: &Compound, key: &str) -> io::Result<Option<Uuid>> {
    match fields.get(key) {
        None => Ok(None),
        Some(Tag::IntArray(parts)) if parts.len() == 4 => Ok(Some(std::array::from_fn(|i| {
            parts[i / 4].to_be_bytes()[i % 4]
        }))),
        _ => Err(invalid("invalid Java entity reference")),
    }
}

// Java accepts UUIDs supplied by commands as well as random UUIDs. Only
// the scratch record passed through the private codec requires version 4.
fn native_uuid(mut uuid: Uuid) -> Uuid {
    uuid[6] = uuid[6] & 15 | 64;
    uuid[8] = uuid[8] & 63 | 128;
    uuid
}

fn base(record: &EntityRecord) -> io::Result<Compound> {
    let mut data = EntityRecord::create(&record.id, native_uuid(record.uuid), record.pose)?;
    data.insert("Spigot.ticksLived", Tag::Int(record.ticks_lived));
    if record.state.portal_cooldown != 0 {
        data.insert("PortalCooldown", Tag::Int(record.state.portal_cooldown));
    }
    Ok(data)
}

fn copy(source: &Compound, target: &mut Compound, keys: &[&str]) {
    for &key in keys {
        if let Some(value) = source.get(key) {
            target.insert(key, value.clone());
        }
    }
}

fn stack(fields: &Compound, key: &str, default: &str) -> io::Result<Tag> {
    let item = match fields.get(key) {
        None => Item::new(default, 1)?,
        Some(Tag::Compound(item)) => Item::parse(item)?,
        _ => return Err(invalid("invalid Java entity item")),
    };
    Ok(item.compound(None))
}

fn flag(fields: &Compound, key: &str, default: bool) -> io::Result<bool> {
    match fields.get(key) {
        None => Ok(default),
        Some(&Tag::Byte(b @ 0..=1)) => Ok(b != 0),
        _ => Err(invalid("invalid Java entity flag")),
    }
}

fn flight_ticks(record: &EntityRecord, fields: &Compound) -> io::Result<i32> {
    let launched = flag(fields, "HasBeenShot", false)? || flag(fields, "LeftOwner", false)?;
    Ok(record.ticks_lived.max(i32::from(launched)))
}

fn flight_flags(fields: &Compound, data: &mut Compound, ticks: i32) -> io::Result<()> {
    if flag(fields, "LeftOwner", false)? {
        data.insert("LeftOwner", Tag::Byte(1));
    }
    data.insert("HasBeenShot", Tag::Byte(i8::from(ticks > 0)));
    data.insert("Spigot.ticksLived", Tag::Int(ticks));
    Ok(())
}

fn one(fields: Compound) -> Tag {
    Tag::List(vec![Tag::Compound(fields)])
}

fn single(mut root: Compound, key: &str) -> io::Result<Compound> {
    if let Some(Tag::List(mut rows)) = root.remove(key)
        && let Some(Tag::Compound(row)) = rows.pop()
    {
        return Ok(row);
    }
    Err(invalid("missing Java resident projection"))
}

impl Resident {
    pub(super) fn supports(name: &str) -> bool {
        matches!(
            name,
            "minecraft:shulker_bullet"
                | "minecraft:eye_of_ender"
                | tnt::ID
                | "minecraft:end_crystal"
                | "minecraft:ender_dragon"
                | "minecraft:falling_block"
                | "minecraft:area_effect_cloud"
                | "minecraft:ominous_item_spawner"
                | Cushion::KIND
                | "minecraft:evoker_fangs"
        ) || projectiles::supports(name)
    }

    pub(in crate::play::world::mobs) fn load(
        record: &EntityRecord,
        fields: &Compound,
        registry: &RegistrySnapshot,
        dimension: BuiltinDimension,
    ) -> io::Result<Self> {
        if record.ticks_lived < 0 || record.ticks_lived == i32::MAX || !record.persist {
            return Err(invalid("invalid Java entity age or persistence"));
        }
        let mut data = base(record)?;
        let mut seen = HashSet::new();
        let mut allocate = || Ok(1);
        let uuid = record.uuid;
        let pose = record.pose;
        Ok(match record.id.as_str() {
            "minecraft:ender_dragon" => {
                Self::Dragon(Box::new(Actor::independent(1, fields, registry, true)?))
            }
            tnt::ID => {
                let fuse = displays::integer(fields, "fuse", 80)?;
                let radius = fields
                    .get("explosion_power")
                    .map(summon::number)
                    .transpose()?
                    .unwrap_or(f64::from(tnt::POWER)) as f32;
                let block = fields
                    .get("block_state")
                    .map(|tag| {
                        let (state, _) = displays::block_state(tag, registry)?;
                        tnt::saved::Block::encode(state.into_tag())
                    })
                    .transpose()?
                    .flatten();
                Self::Tnt(tnt::Primed {
                    block,
                    id: 1,
                    uuid,
                    pose: EntityPose {
                        motion: pose.loaded_motion(),
                        ..pose
                    },
                    fuse,
                    radius,
                    owner: reference(fields, "owner")?,
                    ticks: record.ticks_lived,
                    portal_cooldown: record.state.portal_cooldown,
                    used_portal: false,
                    precise: false,
                    no_gravity: record.state.no_gravity,
                })
            }
            "minecraft:falling_block" => {
                let (state, _) = displays::block_state(
                    fields
                        .get("BlockState")
                        .ok_or_else(|| invalid("missing falling state"))?,
                    registry,
                )?;
                let ticks = displays::integer(fields, "Time", record.ticks_lived)?;
                if !(0..=600).contains(&ticks)
                    || registry
                        .chunk_metadata(&state)
                        .is_none_or(|meta| meta.is_air)
                {
                    return Err(invalid("unsupported Java falling block"));
                }
                let mut fall = Falling {
                    id: 1,
                    uuid,
                    pose: EntityPose {
                        motion: pose.loaded_motion(),
                        ..pose
                    },
                    state,
                    start: pose.pos.map(|n| n.floor() as i32),
                    ticks,
                    precise: false,
                    no_gravity: record.state.no_gravity,
                    landing: Default::default(),
                    portal_cooldown: record.state.portal_cooldown,
                    distance: record.state.fall_distance,
                    hurt: 0.,
                    hurt_entities: false,
                    hurt_max: 40,
                    drop_item: true,
                    cancel_drop: false,
                    tile: None,
                };
                fall.configure(fields)?;
                Self::Fall(fall)
            }
            "minecraft:area_effect_cloud" => {
                let mut cloud = fields.clone();
                if let Some(Tag::Compound(contents)) = fields.get("potion_contents") {
                    let mut potion = Compound::new();
                    copy(
                        contents,
                        &mut potion,
                        &["potion", "custom_color", "custom_effects", "custom_name"],
                    );
                    cloud.insert("potion_contents", Tag::Compound(potion));
                }
                let actor =
                    cloud::Resident::from_java(1, &cloud, record, reference(fields, "Owner")?)?;
                actor.validate_particle(registry)?;
                Self::Cloud(actor)
            }
            "minecraft:end_crystal" => {
                let beam = placed_crystals::beam(fields)?;
                Self::Crystal(Crystal {
                    id: 1,
                    uuid,
                    pose,
                    beam,
                    showing_base: flag(fields, "ShowBottom", true)?,
                    invulnerable: record.state.invulnerable,
                    fire_ticks: record.state.fire_ticks as i16,
                })
            }
            "minecraft:shulker_bullet" => {
                let owner = reference(fields, "Owner")?
                    .ok_or_else(|| invalid("missing Java bullet owner"))?;
                copy(
                    fields,
                    &mut data,
                    &["Owner", "Target", "Dir", "Steps", "TXD", "TYD", "TZD"],
                );
                flight_flags(fields, &mut data, flight_ticks(record, fields)?)?;
                let mut actor =
                    Bullet::read_all(Some(&one(data)), &mut seen, &mut allocate)?.remove(0);
                actor.uuid = uuid;
                Self::Bullet(actor, owner)
            }
            "minecraft:eye_of_ender" => {
                data.remove("PortalCooldown");
                data.insert("Item", stack(fields, "Item", "minecraft:ender_eye")?);
                let groups = eyes::Eye::read_all(Some(&one(data)), &mut seen, &mut allocate)?;
                let mut actor = groups[0][0].clone();
                actor.uuid = uuid;
                crate::menu::metadata(registry, &actor.item)?;
                Self::Eye(actor)
            }
            "minecraft:evoker_fangs" => {
                data.remove("PortalCooldown");
                copy(fields, &mut data, &["Warmup", "Owner"]);
                if fields.get("Spigot.ticksLived").is_none()
                    && let Some(&Tag::Int(warmup)) = fields.get("Warmup")
                {
                    data.insert(
                        "Spigot.ticksLived",
                        Tag::Int(warmup.saturating_neg().max(0)),
                    );
                }
                let mut actor =
                    fangs::Fang::read_all(Some(&one(data)), &mut seen, &mut allocate)?.remove(0);
                actor.uuid = uuid;
                Self::Fang(actor)
            }
            "minecraft:ominous_item_spawner" => {
                data.remove("PortalCooldown");
                let delay = match fields.get("spawn_item_after_ticks") {
                    Some(&Tag::Long(delay)) => delay,
                    _ => i64::from(displays::integer(fields, "spawn_item_after_ticks", 0)?),
                };
                data.insert("spawn_item_after_ticks", Tag::Long(delay));
                data.insert("item", stack(fields, "item", "minecraft:air")?);
                let mut actor =
                    ominous::Spawner::read_all(Some(&one(data)), &mut seen, &mut allocate)?
                        .remove(0);
                actor.uuid = uuid;
                crate::menu::metadata(registry, &actor.item)?;
                Self::Spawner(actor)
            }
            Cushion::KIND => {
                let mut data = EntityRecord::create(Cushion::KIND, uuid, pose)?;
                data.insert(
                    "block_pos",
                    Tag::IntArray(pose.pos.map(|v| v.floor() as i32).to_vec()),
                );
                data.insert("color", Tag::String("white".into()));
                copy(fields, &mut data, &["block_pos", "color"]);
                if matches!(fields.get("CustomName"), Some(Tag::String(_))) {
                    copy(fields, &mut data, &["CustomName"]);
                }
                let actor = Cushion::read_all(Some(&one(data)), &mut seen, &mut allocate)?
                    .remove(&1)
                    .unwrap();
                actor.validate(registry, dimension)?;
                Self::Cushion(actor)
            }
            _ => {
                let (shot, shooter) = projectiles::load(record, fields, registry, dimension)?;
                Self::Flight(shot, shooter)
            }
        })
    }

    pub(super) fn identity(&self) -> (i32, Uuid, EntityPose) {
        match self {
            Self::Flight(v, _) => (v.id, v.uuid, v.pose),
            Self::Bullet(v, _) => (v.id, v.uuid, v.pose),
            Self::Eye(v) => (v.id, v.uuid, v.pose),
            Self::Tnt(v) => (v.id, v.uuid, v.pose),
            Self::Fall(v) => (v.id, v.uuid, v.pose),
            Self::Cloud(v) => (
                v.id,
                v.uuid,
                EntityPose {
                    pos: v.pos,
                    ..Default::default()
                },
            ),
            Self::Dragon(v) => (v.body.id, v.body.uuid, v.body.pose),
            Self::Crystal(v) => (v.id, v.uuid, v.pose),
            Self::Spawner(v) => (v.id, v.uuid, v.pose),
            Self::Cushion(v) => (v.id, v.uuid, v.pose),
            Self::Fang(v) => (v.id, v.uuid, v.pose),
        }
    }

    pub(in crate::play::world::mobs) fn assign(&mut self, id: i32) {
        match self {
            Self::Flight(v, _) => {
                v.id = id;
                let mut fields = Compound::new();
                v.event_data.write(&mut fields);
                v.event_data = crate::auxiliary::EventData::load(id, v.uuid, &fields);
            }
            Self::Bullet(v, _) => v.id = id,
            Self::Eye(v) => v.id = id,
            Self::Tnt(v) => v.id = id,
            Self::Fall(v) => v.id = id,
            Self::Cloud(v) => v.id = id,
            Self::Dragon(v) => v.body.id = id,
            Self::Crystal(v) => v.id = id,
            Self::Spawner(v) => v.id = id,
            Self::Cushion(v) => v.id = id,
            Self::Fang(v) => v.id = id,
        }
    }

    pub(in crate::play::world::mobs) fn validate(&self, sim: &Simulation) -> io::Result<()> {
        match self {
            Self::Cloud(v) => v.validate_java(sim),
            Self::Flight(v, _) if !v.kind.supports(&v.item, sim.potions.as_deref()) => {
                Err(invalid("unsupported Java projectile contents"))
            }
            Self::Spawner(v) => v.validate_java(sim),
            _ => Ok(()),
        }
    }

    pub(super) fn publish(self, sim: &Simulation, owners: &HashMap<Uuid, (i32, Kind)>) {
        let (id, _, pose) = self.identity();
        let key = pose.chunk();
        match self {
            Self::Flight(mut v, shooter) => {
                if let Some(&(owner, kind)) = owners.get(&shooter) {
                    v.witch = kind == Kind::Witch && v.kind == crate::thrown::Kind::Splash;
                    v.snow_golem =
                        kind == Kind::SnowGolem && v.kind == crate::thrown::Kind::Snowball;
                    v.villager = kind == Kind::Villager
                        && matches!(v.kind, crate::thrown::Kind::Firework { .. });
                    if v.kind == crate::thrown::Kind::Pearl {
                        v.explicit_owner = Some(shooter);
                        v.owner = owner;
                    }
                    if v.mob_owned() || v.kind.redirectable() {
                        v.owner = owner;
                    }
                }
                let mut shots = sim.shots.lock().unwrap();
                Arc::make_mut(shots.entry(key).or_default()).push(thrown::Flight::new(v, shooter));
            }
            Self::Bullet(mut v, shooter) => {
                if let Some(&(owner, Kind::Shulker)) = owners.get(&shooter) {
                    v.owner = owner;
                }
                sim.bullets.lock().unwrap().entry(key).or_default().push(v);
            }
            Self::Eye(v) => Arc::make_mut(sim.eyes.lock().unwrap().entry(key).or_default()).push(v),
            Self::Tnt(v) => sim.publish_tnt(vec![v]),
            Self::Fall(v) => sim.publish_falls(vec![v]),
            Self::Cloud(v) => {
                Arc::make_mut(sim.clouds.lock().unwrap().entry(key).or_default()).push(v)
            }
            Self::Dragon(actor) => sim.dragon.upgrade().expect("live world").insert(*actor),
            Self::Crystal(v) => sim.placed_crystals.lock().unwrap().publish(v),
            Self::Spawner(v) => sim.ominous.lock().unwrap().insert(id, key, v),
            Self::Cushion(v) => sim.cushions.lock().unwrap().insert(id, key, v),
            Self::Fang(v) => sim.fangs.lock().unwrap().insert(id, key, v),
        }
    }

    pub(in crate::play::world::mobs) fn save(&self) -> io::Result<Compound> {
        let (_, uuid, pose) = self.identity();
        let native = native_uuid(uuid);
        let mut root = Compound::new();
        let mut data = match self {
            Self::Flight(v, shooter) => return projectiles::save(v, *shooter),
            Self::Bullet(v, _) => {
                let mut shot = v.clone();
                shot.uuid = native;
                Bullet::write_all(&mut root, vec![shot])?;
                single(root, "ShulkerBullets")?
            }
            Self::Eye(v) => {
                let mut eye = v.clone();
                eye.uuid = native;
                eyes::Eye::write_all(&mut root, vec![Arc::new(vec![eye])])?;
                single(root, "EyesOfEnder")?
            }
            Self::Tnt(v) => tnt::Primed { uuid: native, ..*v }.save()?,
            Self::Fall(v) => return v.java_record(),
            Self::Cloud(v) => {
                let mut cloud = v.clone();
                cloud.uuid = native;
                cloud.save()?
            }
            Self::Dragon(actor) => return actor.record(),
            Self::Crystal(v) => {
                let mut fields = EntityRecord::create("minecraft:end_crystal", uuid, pose)?;
                fields.insert("ShowBottom", Tag::Byte(v.showing_base.into()));
                fields.insert("Invulnerable", Tag::Byte(v.invulnerable.into()));
                if v.fire_ticks != 0 {
                    fields.insert("Fire", Tag::Short(v.fire_ticks));
                }
                if let Some(beam) = v.beam {
                    fields.insert("beam_target", Tag::IntArray(beam.to_vec()));
                }
                return Ok(fields);
            }
            Self::Spawner(v) => {
                let mut actor = v.clone();
                actor.uuid = native;
                actor.record()?
            }
            Self::Cushion(v) => return v.record(),
            Self::Fang(v) => {
                let mut actor = *v;
                actor.uuid = native;
                fangs::Fang::write_all(&mut root, vec![actor])?;
                single(root, "EvokerFangs")?
            }
        };
        data.insert("UUID", uuid_tag(uuid));
        Ok(data)
    }
}

// Portal departures are still owned by the source checkpoint until the
// destination accepts them. Include those alongside the visible groups.
pub(super) struct Snapshot {
    shots: Vec<Arc<Vec<thrown::Flight>>>,
    clouds: Vec<Arc<Vec<cloud::Resident>>>,
    crystals: Vec<Crystal>,
    dragons: Vec<Actor>,
}

#[cfg(test)]
fn tagged_test_frame() -> Frame {
    Frame {
        id: 1,
        uuid: [1; 16],
        pos: [8, 64, 8],
        face: 2,
        glow: false,
        ship: false,
        name: None,
        item: None,
        rotation: 0,
        checks: None,
        java_nbt: Default::default(),
    }
}

#[test]
fn native_checkpoint_relinks_frame_tags_by_uuid() -> io::Result<()> {
    let root = tempfile::tempdir()?;
    std::fs::write(
        root.path().join("rustolia.flat"),
        b"Rustolia disposable flat world v1\n",
    )?;
    let store = store::Store::open(root.path())?;
    store.load(|| unreachable!())?;
    let mut groups = store::ResidentGroups::default();
    let frame = tagged_test_frame();
    let uuid = frame.uuid;
    groups.object_tags.entry(uuid).or_default().add("protected");
    groups.frames.insert((frame.pos, frame.face), Some(frame));
    store.stage_residents(groups);
    store.save(&[], &[], &[])?;
    store.load(|| Ok(17))?;
    let reloaded = store.take_residents();
    let frame = reloaded.frames.values().flatten().next().unwrap();
    assert_eq!((frame.id, frame.uuid), (17, uuid));
    assert_eq!(reloaded.object_tags[&frame.uuid].names(), ["protected"]);
    Ok(())
}

#[test]
fn java_checkpoint_keeps_tag_removal_over_original_frame_data() -> io::Result<()> {
    use crate::auxiliary::EntityTags;

    let mut frame = tagged_test_frame();
    let projection = frame.saved_frame()?;
    let mut original = projection.clone();
    original.insert("Tags", Tag::List(vec![Tag::String("old".into())]));
    frame.java_nbt = store::JavaNbt::retain(&original, projection, true);
    assert_eq!(EntityTags::read(&frame.saved_frame()?).names(), ["old"]);
    let mut groups = store::ResidentGroups::default();
    groups.object_tags.insert(frame.uuid, EntityTags::default());
    groups.frames.insert((frame.pos, frame.face), Some(frame));
    let snapshot = Snapshot {
        shots: Vec::new(),
        clouds: Vec::new(),
        crystals: Vec::new(),
        dragons: Vec::new(),
    };
    let mut saved = Vec::new();
    JavaObjects(groups, snapshot).encode(&[], &Mutex::default(), 1, |_, _, fields| {
        saved.push(fields);
        Ok(())
    })?;
    assert_eq!(saved.len(), 1);
    assert!(saved[0].get("Tags").is_none());
    Ok(())
}

impl Snapshot {
    pub(super) fn capture(sim: &Simulation, groups: &mut store::ResidentGroups) -> Self {
        groups.tnt = sim
            .tnt
            .lock()
            .unwrap()
            .values()
            .flatten()
            .copied()
            .collect();
        groups.falls = sim.falls.lock().unwrap().values().cloned().collect();
        groups.bullets = sim
            .bullets
            .lock()
            .unwrap()
            .values()
            .flatten()
            .cloned()
            .collect();
        groups.eyes = sim.eyes.lock().unwrap().values().cloned().collect();
        groups.fangs = sim.fangs.lock().unwrap().values().copied().collect();
        groups.ominous = sim.ominous.lock().unwrap().values().cloned().collect();
        groups.cushions = sim.cushions.lock().unwrap().snapshot();
        Self {
            dragons: sim
                .dragon
                .upgrade()
                .map(|d| d.java_actors())
                .unwrap_or_default(),
            shots: sim.checkpoint_flights(),
            clouds: sim.clouds.lock().unwrap().values().cloned().collect(),
            crystals: sim
                .placed_crystals
                .lock()
                .unwrap()
                .entities()
                .copied()
                .collect(),
        }
    }

    pub(super) fn residents(
        self,
        groups: &mut store::ResidentGroups,
    ) -> impl Iterator<Item = Resident> {
        let shots = self
            .shots
            .into_iter()
            .flat_map(Arc::unwrap_or_clone)
            .filter(|f| f.shot.hit.is_none())
            .map(|f| Resident::Flight(f.shot, f.shooter));
        shots
            .chain(
                self.clouds
                    .into_iter()
                    .flat_map(Arc::unwrap_or_clone)
                    .map(Resident::Cloud),
            )
            .chain(self.crystals.into_iter().map(Resident::Crystal))
            .chain(
                self.dragons
                    .into_iter()
                    .map(|a| Resident::Dragon(Box::new(a))),
            )
            .chain(
                std::mem::take(&mut groups.tnt)
                    .into_iter()
                    .map(Resident::Tnt),
            )
            .chain(
                std::mem::take(&mut groups.falls)
                    .into_iter()
                    .flat_map(Arc::unwrap_or_clone)
                    .map(Resident::Fall),
            )
            .chain(
                std::mem::take(&mut groups.eyes)
                    .into_iter()
                    .flat_map(Arc::unwrap_or_clone)
                    .map(Resident::Eye),
            )
            .chain(
                std::mem::take(&mut groups.bullets)
                    .into_iter()
                    .map(|v| Resident::Bullet(v, [0; 16])),
            )
            .chain(
                std::mem::take(&mut groups.fangs)
                    .into_iter()
                    .map(Resident::Fang),
            )
            .chain(
                std::mem::take(&mut groups.ominous)
                    .into_iter()
                    .map(Resident::Spawner),
            )
            .chain(
                std::mem::take(&mut groups.cushions)
                    .into_values()
                    .map(Resident::Cushion),
            )
    }
}

#[test]
fn gravity_flag_survives_java_and_native_actor_roundtrips() -> io::Result<()> {
    let registry = RegistrySnapshot::load(crate::registry::VANILLA_SNAPSHOT)?;
    let mut uuid = [0; 16];
    uuid[6] = 0x40;
    uuid[8] = 0x80;
    for kind in ["minecraft:tnt", "minecraft:falling_block"] {
        let mut fields = EntityRecord::create(kind, uuid, EntityPose::default())?;
        fields.insert("NoGravity", Tag::Byte(1));
        if kind == "minecraft:falling_block" {
            fields.insert("BlockState", BlockState::new("minecraft:sand").into_tag());
        }
        let resident = Resident::load(
            &EntityRecord::read(&fields)?,
            &fields,
            &registry,
            BuiltinDimension::Overworld,
        )?;
        let saved = resident.save()?;
        if kind == "minecraft:tnt" {
            let loaded = tnt::Primed::read_all(
                Some(&one(saved)),
                &mut HashSet::new(),
                &mut || Ok(2),
            )?;
            assert!(loaded[0].no_gravity);
        } else {
            assert!(Falling::load(2, &saved)?.no_gravity);
        }
    }
    Ok(())
}
