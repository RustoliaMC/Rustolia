//! Native EnderDragonFight saved data. Arena setup is a connection-thread
//! request. The region owner receives no file handles or persistence locks.
use super::*;
use crate::chunk::DATA_VERSION;
use crate::level::{BuiltinDimension, saved};
use crate::nbt::{Compound, Tag};
use crate::random::{LegacyRandomSource, RandomSource};

use crate::auxiliary::{EntityPose, EntityRecord};
use crate::mobs::Target;
use crate::random::XoroshiroRandomSource;

mod flight;
mod phases;
mod ritual;
mod route;
mod runtime;
use flight::nearest;
use route::Route;
pub(in crate::play) use runtime::DragonTicket;
pub(super) use runtime::Runtime;

type Point = [f64; 3];
const CENTER: ChunkPos = ChunkPos::new(0, 0);
const ENTITY: &str = "rustolia:dragon";
const FILE: &str = "ender_dragon_fight.dat";
pub(super) enum Scan {
    Active([i32; 3]),
    Podium([i32; 3]),
}

#[derive(Clone)]
pub(super) struct Fight {
    needs_scan: bool,
    killed: bool,
    previously_killed: bool,
    location: Option<[i32; 3]>,
    gateways: Vec<i32>,
    document: Option<Compound>,
}

impl Fight {
    // Java stores the referenced dragon in the entity region. A native
    // checkpoint can instead carry an inline copy with the same identity.
    fn open(previous: Option<&Compound>, seed: i64) -> Option<Self> {
        let empty = Compound::new();
        let data = match previous {
            Some(root) => saved::data(root).ok()?,
            None => &empty,
        };
        match (
            data.get("dragon_uuid"),
            previous.and_then(|p| p.get(ENTITY)),
        ) {
            (None, None) => {}
            (Some(Tag::IntArray(id)), None) if id.len() == 4 => {}
            (Some(id @ Tag::IntArray(_)), Some(Tag::Compound(entity)))
                if entity.get("UUID") == Some(id) => {}
            _ => return None,
        }
        if !ritual::recognized(previous, data) {
            return None;
        }
        let boolean = |key, default| match data.get(key) {
            None => Some(default),
            Some(Tag::Byte(b @ 0..=1)) => Some(*b != 0),
            _ => None,
        };
        let location = match data.get("exit_portal_location") {
            None => None,
            Some(Tag::IntArray(pos)) => match pos.as_slice() {
                [x, y @ 0..=255, z] if x.abs_diff(0) < 30_000_000 && z.abs_diff(0) < 30_000_000 => {
                    Some([*x, *y, *z])
                }
                _ => return None,
            },
            _ => return None,
        };
        let mut gateways = Vec::new();
        match data.get("gateways") {
            None => {}
            Some(Tag::IntArray(ids))
                if ids.len() <= 20 && ids.iter().all(|v| (0..20).contains(v)) =>
            {
                gateways.clone_from(ids)
            }
            Some(Tag::List(ids)) if ids.len() <= 20 => {
                for v in ids {
                    let Tag::Int(i @ 0..=19) = v else { return None };
                    if gateways.contains(i) {
                        return None;
                    }
                    gateways.push(*i);
                }
            }
            _ => return None,
        }
        if gateways.is_empty() {
            // EnderDragonFight.init calls Util.shuffle with SingleThreadedRandomSource.
            gateways.extend(0..20);
            let mut random = LegacyRandomSource::new(seed);
            for i in (1..20).rev() {
                gateways.swap(i, random.next_bounded((i + 1) as i32) as usize);
            }
        }
        Some(Self {
            needs_scan: boolean("needs_state_scanning", true)?,
            killed: boolean("dragon_killed", false)?,
            previously_killed: boolean("previously_killed", false)?,
            location,
            gateways,
            document: previous.cloned(),
        })
    }

    fn apply_scan(&mut self, scan: Scan, recover_killed: bool) {
        match scan {
            Scan::Active(pos) => {
                self.location = Some(pos);
                if !recover_killed {
                    self.killed = self.external_uuid().is_none();
                    self.previously_killed = true;
                }
            }
            Scan::Podium(pos) => {
                self.location = Some(pos);
                self.killed = false;
                self.previously_killed = false;
            }
        }
        self.needs_scan = false;
    }

    fn external_uuid(&self) -> Option<[u8; 16]> {
        let root = self.document.as_ref()?;
        // A killed fight retains the previous dragon's UUID as history.
        if self.killed || root.get(ENTITY).is_some() {
            return None;
        }
        let Tag::IntArray(parts) = saved::data(root).ok()?.get("dragon_uuid")? else {
            return None;
        };
        (parts.len() == 4).then(|| std::array::from_fn(|i| parts[i / 4].to_be_bytes()[i % 4]))
    }

    fn store(&self, previous: Option<&Compound>) -> Compound {
        let mut root = previous.cloned().unwrap_or_default();
        let mut data = previous
            .and_then(|r| saved::data(r).ok())
            .cloned()
            .unwrap_or_default();
        data.insert("needs_state_scanning", Tag::Byte(self.needs_scan.into()));
        data.insert("dragon_killed", Tag::Byte(self.killed.into()));
        data.insert(
            "previously_killed",
            Tag::Byte(self.previously_killed.into()),
        );
        if data.get("respawn_stage").is_none() {
            data.insert("respawn_time", Tag::Int(0));
        }
        if let Some(pos) = self.location {
            data.insert("exit_portal_location", Tag::IntArray(pos.to_vec()));
        }
        data.insert(
            "gateways",
            if matches!(data.get("gateways"), Some(Tag::IntArray(_))) {
                Tag::IntArray(self.gateways.clone())
            } else {
                Tag::List(self.gateways.iter().copied().map(Tag::Int).collect())
            },
        );
        root.insert("DataVersion", Tag::Int(DATA_VERSION));
        root.insert("data", Tag::Compound(data));
        root
    }
}

impl WorldAccess {
    pub fn plugin_dragon_battle(&self) -> Option<Compound> {
        let world = self.world.upgrade()?;
        if world.dimension() != BuiltinDimension::End
            || (world.copied() && !world.in_place_java())
        {
            return None;
        }

        let fight = world.dragon_fight.try_lock().ok().and_then(|fight| fight.clone());
        let fight = fight.or_else(|| {
            let record = saved::read_saved(world.save.root(), FILE).ok()?;
            Fight::open(record.as_ref(), world.seed()?)
        })?;
        let live_dragon = world.fight_dragon();
        let (stage, respawning) = world.dragon.ritual.plugin_state();
        let healing = world.mobs.get().map_or_else(Vec::new, |sim| {
            sim.spike_crystals().into_iter().map(|crystal| crystal.id).collect()
        });
        let mut snapshot: Compound = [
            ("dragon", Tag::Int(live_dragon.map_or(0, |dragon| dragon.id))),
            ("health", Tag::Float(live_dragon.map_or(0., |dragon| dragon.health).to_bits())),
            ("previously_killed", Tag::Byte(fight.previously_killed.into())),
            ("gateway_count", Tag::Int(20 - fight.gateways.len() as i32)),
            ("stage", Tag::String(stage.into())),
            ("respawning", Tag::IntArray(respawning)),
            ("healing", Tag::IntArray(healing)),
        ].into_iter().collect();
        if let Some(location) = fight.location {
            snapshot.insert("portal", Tag::IntArray(location.to_vec()));
        }
        Some(snapshot)
    }
}

impl World {
    /// Called after a live player enters the validPlayer sphere. Only the
    /// first active player submits the scan, and deferred scans can retry.
    pub(in crate::play) fn ensure_end_fight(&self, [x, y, z]: [f64; 3]) -> io::Result<()> {
        if self.dimension() != BuiltinDimension::End
            || (self.copied() && !self.in_place_java())
            || TickWorld::is_worker()
            || ![x, y, z].into_iter().all(f64::is_finite)
            || x * x + (y - 128.) * (y - 128.) + z * z > 192. * 192.
        {
            return Ok(());
        }
        let (Some(seed), Ok(mut cache)) = (self.seed(), self.dragon_fight.try_lock()) else {
            return Ok(());
        };
        if cache.is_some() {
            return Ok(());
        }
        let root = self.save.root();
        let previous = saved::read_saved(root, FILE)?;
        let Some(mut fight) = Fight::open(previous.as_ref(), seed) else {
            return Ok(());
        };
        if fight.external_uuid().is_some()
            && self.in_place_java()
            && let (Some(ground), Some(sim)) = (self.ground.get(), self.mobs.get())
        {
            ground.activate_java_entities(sim)?;
        }
        if fight.needs_scan || fight.location.is_none() {
            let recover_killed = !fight.needs_scan && fight.killed;
            let Some(scan) = self.scan_end_arena(fight.location, recover_killed)? else {
                return Ok(());
            };
            fight.apply_scan(scan, recover_killed);
            // Mark scanned only after the grouped terrain receipt. A crash
            // in between is recoverable by detecting the existing pattern.
            if saved::read_saved(root, FILE)? != previous {
                return Err(invalid("End fight changed during arena scan"));
            }
            let doc = fight.store(previous.as_ref());
            saved::write_saved(root, FILE, &doc)?;
            fight.document = Some(doc);
        }
        if fight.killed
            && let Some(pos) = fight.location
        {
            self.dragon
                .ritual
                .arm(pos, ritual::restore(fight.document.as_ref())?);
        }
        *cache = Some(fight);
        Ok(())
    }
}

#[derive(Clone, Copy)]
pub(in crate::play) struct Dragon {
    pub id: i32,
    pub uuid: [u8; 16],
    pub boss: [u8; 16],
    pub pose: EntityPose,
    pub parts: [Point; 8],
    previous_parts: [Point; 8],
    pub health: f32,
    pub phase: i32,
    pub death_ticks: i32,
    pub command_swing: crate::commands::view::SwingState,
    pub ticks: i32,
    pub hurts: u32,
    pub attacker: Option<i32>,
    pub crystal: Option<i32>,
}

fn distance(a: Point, b: Point) -> f64 {
    (a[0] - b[0]).powi(2) + (a[1] - b[1]).powi(2) + (a[2] - b[2]).powi(2)
}

fn uuid() -> io::Result<[u8; 16]> {
    let mut uuid = [0; 16];
    getrandom::fill(&mut uuid).map_err(|_| invalid("dragon identity randomness unavailable"))?;
    uuid[6] = uuid[6] & 15 | 64;
    uuid[8] = uuid[8] & 63 | 128;
    Ok(uuid)
}

#[derive(Clone)]
pub(super) struct Actor {
    pub(super) body: Dragon,
    phase_events: Option<runtime::PhaseHook>,
    java: bool,
    original: Arc<Compound>,
    waypoint: crate::protocol::waypoint::Icon,
    walls: Arc<farming::DragonWalls>,
    in_wall: bool,
    route: Route,
    history: [(f64, f32); 17],
    turn: f32,
    target: Option<Point>,
    path: Vec<Point>,
    clockwise: [bool; 2],
    nearest: Option<(i32, Point)>,
    prey: Option<i32>,
    charge: i32,
    flame_count: i32,
    phase_ticks: i32,
    sitting_damage: f32,
    invulnerable: i32,
    last_hurt: f32,
    credit: Option<[u8; 16]>,
    killing_blow: Option<([u8; 16], runtime::CriterionSource)>,
    xp: i32,
    random: XoroshiroRandomSource,
}

impl Actor {
    fn load(world: &World, fight: &Fight) -> io::Result<Self> {
        let sim = world
            .mobs
            .get()
            .ok_or_else(|| invalid("missing dragon simulation"))?;
        let id = sim.dragon_id()?;
        let xp = if fight.previously_killed { 500 } else { 12000 };
        let route = Route::load(world)?;
        if let Some(Tag::Compound(s)) = fight.document.as_ref().and_then(|doc| doc.get(ENTITY)) {
            let mut actor = Self::decode(id, s, &sim.registry, route, xp, false)?;
            actor.phase_events = world.dragon.phase_hook();
            return Ok(actor);
        }
        let pose = EntityPose {
            pos: [0., 128., 0.],
            rotation: [reward_random()?.next_float() * 360., 0.],
            ..Default::default()
        };
        let mut fields = EntityRecord::create("minecraft:ender_dragon", uuid()?, pose)?;
        fields.insert("DragonPhase", Tag::Int(0));
        let mut actor = Self::decode(id, &fields, &sim.registry, route, xp, false)?;
        actor.phase_events = world.dragon.phase_hook();
        Ok(actor)
    }

    pub(super) fn independent(
        id: i32,
        fields: &Compound,
        registry: &RegistrySnapshot,
        java: bool,
    ) -> io::Result<Self> {
        Self::decode(id, fields, registry, Route::independent(), 500, java)
    }

    fn decode(
        id: i32,
        fields: &Compound,
        registry: &RegistrySnapshot,
        route: Route,
        default_xp: i32,
        java: bool,
    ) -> io::Result<Self> {
        let mut original = fields.clone();
        let phase = match fields.get("DragonPhase") {
            None => 10,
            Some(&Tag::Int(n @ 0..=10)) => n,
            Some(Tag::Int(_)) => 0, // EnderDragonPhase.getById
            _ => return Err(invalid("invalid dragon phase")),
        };
        original.insert("DragonPhase", Tag::Int(phase));
        let (record, phase) = EntityRecord::read_dragon(&original)?;
        let mut pose = record.pose;
        pose.motion = pose.loaded_motion();
        let waypoint = crate::protocol::waypoint::Icon::load(fields)?;
        let number = |key, default| match fields.get(key) {
            None => Ok(default),
            Some(&Tag::Float(n)) if f32::from_bits(n).is_finite() => Ok(f32::from_bits(n)),
            Some(&Tag::Int(n)) => Ok(n as f32),
            _ => Err(invalid("invalid dragon health or damage")),
        };
        let death_ticks = match fields.get("DragonDeathTime") {
            None => 0,
            Some(&Tag::Int(n @ 0..=200)) => n,
            _ => return Err(invalid("invalid dragon death time")),
        };
        let xp = match fields
            .get("Bukkit.expToDrop")
            .or_else(|| fields.get("exp_to_drop"))
        {
            None => default_xp,
            Some(&Tag::Int(n @ 0..)) => n,
            _ => return Err(invalid("invalid dragon reward")),
        };
        let sitting_damage = number("sitting_damage_received", 0.)?.max(0.);
        let mut body = Dragon {
            id,
            uuid: record.uuid,
            boss: uuid()?,
            pose,
            parts: [[0.; 3]; 8],
            previous_parts: [[0.; 3]; 8],
            health: if death_ticks > 0 {
                0.
            } else {
                number("Health", 200.)?.clamp(0., 200.)
            },
            phase,
            death_ticks,
            command_swing: Default::default(),
            ticks: record.ticks_lived,
            hurts: 0,
            attacker: None,
            crystal: None,
        };
        body.parts.fill(body.pose.pos);
        body.previous_parts = body.parts;
        Ok(Self {
            history: [(body.pose.pos[1], body.pose.rotation[0]); 17],
            waypoint,
            phase_events: None,
            body,
            java,
            original: Arc::new(original),
            route,
            walls: Arc::new(farming::DragonWalls::load(registry)?),
            in_wall: false,
            random: reward_random()?,
            path: Vec::new(),
            target: None,
            turn: 0.,
            clockwise: [false; 2],
            phase_ticks: 0,
            nearest: None,
            prey: None,
            charge: 0,
            sitting_damage,
            flame_count: 0,
            invulnerable: 0,
            last_hurt: 0.,
            credit: None,
            killing_blow: None,
            xp,
        })
    }

    pub(super) fn record(&self) -> io::Result<Compound> {
        let body = &self.body;
        let mut record = (*self.original).clone();
        for (key, value) in
            EntityRecord::create("minecraft:ender_dragon", body.uuid, body.pose)?.iter()
        {
            record.insert(key.clone(), value.clone());
        }
        self.waypoint.save(&mut record);
        record.insert("Health", Tag::Float(body.health.to_bits()));
        record.insert("DragonPhase", Tag::Int(body.phase));
        record.insert("DragonDeathTime", Tag::Int(body.death_ticks));
        record.insert("Spigot.ticksLived", Tag::Int(body.ticks));
        record.insert(
            "sitting_damage_received",
            Tag::Float(self.sitting_damage.to_bits()),
        );
        if self.java || self.original.get("Bukkit.expToDrop").is_some() {
            record.insert("Bukkit.expToDrop", Tag::Int(self.xp));
        } else {
            record.insert("exp_to_drop", Tag::Int(self.xp));
        }
        Ok(record)
    }
}

impl Fight {
    fn write(&mut self, world: &World, record: Option<Compound>) -> io::Result<()> {
        self.write_dragon(world, record, false)
    }

    fn write_dragon(
        &mut self,
        world: &World,
        record: Option<Compound>,
        adopt_external: bool,
    ) -> io::Result<()> {
        let root = world.save.root();
        if saved::read_saved(root, FILE)? != self.document {
            return Err(invalid("dragon data changed outside the fight"));
        }
        let mut next = self.store(self.document.as_ref());
        let Some(Tag::Compound(fields)) = next.get_mut("data") else {
            unreachable!()
        };
        if let Some(entity) = record {
            let uuid = entity.get("UUID").unwrap();
            let external = adopt_external
                || self.external_uuid().is_some() && fields.get("dragon_uuid") == Some(uuid);
            fields.insert("dragon_uuid", uuid.clone());
            if !external {
                next.insert(ENTITY, Tag::Compound(entity));
            }
        } else {
            if !self.killed {
                fields.remove("dragon_uuid");
            }
            next.remove(ENTITY);
        }
        world.dragon.ritual.store(&mut next, self.killed);
        if self.document.as_ref() != Some(&next) {
            saved::write_saved(root, FILE, &next)?;
            self.document = Some(next);
        }
        Ok(())
    }
}

#[test]
fn legacy_active_fight_remembers_recovered_podium_across_loading() {
    let data: Compound = [("needs_state_scanning", Tag::Byte(1))].into_iter().collect();
    let root: Compound = [("DataVersion", Tag::Int(DATA_VERSION)), ("data", Tag::Compound(data))]
        .into_iter().collect();
    let mut fight = Fight::open(Some(&root), 4).unwrap();
    let anchor = [-14, 72, 3];
    fight.apply_scan(Scan::Active(anchor), false);
    let saved = fight.store(Some(&root));
    let reopened = Fight::open(Some(&saved), 4).unwrap();
    assert_eq!(reopened.location, Some(anchor));
    assert!(reopened.killed && reopened.previously_killed);
    assert!(!reopened.needs_scan);
}
