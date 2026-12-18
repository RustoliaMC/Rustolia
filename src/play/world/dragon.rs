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
    Active,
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
    // Leave foreign crystal sequences, custom origins, externally managed
    // dragons and unsupported saved data untouched.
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
                [0, y @ 1..=252, 0] => Some([0, *y, 0]),
                _ => return None,
            },
            _ => return None,
        };
        let mut gateways = Vec::new();
        match data.get("gateways") {
            None => {}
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
        data.insert("respawn_time", Tag::Int(0));
        if let Some(pos) = self.location {
            data.insert("exit_portal_location", Tag::IntArray(pos.to_vec()));
        }
        data.insert(
            "gateways",
            Tag::List(self.gateways.iter().copied().map(Tag::Int).collect()),
        );
        root.insert("DataVersion", Tag::Int(DATA_VERSION));
        root.insert("data", Tag::Compound(data));
        root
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
        if fight.needs_scan {
            match self.scan_end_arena(fight.location)? {
                None => return Ok(()),
                Some(Scan::Active) => {
                    fight.killed = true;
                    fight.previously_killed = true;
                }
                Some(Scan::Podium(pos)) => {
                    fight.location = Some(pos);
                    fight.killed = false;
                    fight.previously_killed = false;
                }
            }
            fight.needs_scan = false;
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

struct Actor {
    body: Dragon,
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
    xp: i32,
    random: XoroshiroRandomSource,
}

impl Actor {
    fn load(world: &World, fight: &Fight) -> io::Result<Self> {
        let sim = world
            .mobs
            .get()
            .ok_or_else(|| invalid("missing dragon simulation"))?;
        let mut random = reward_random()?;
        let mut body = Dragon {
            id: sim.dragon_id()?,
            uuid: uuid()?,
            boss: uuid()?,
            pose: EntityPose {
                pos: [0., 128., 0.],
                rotation: [random.next_float() * 360., 0.],
                ..Default::default()
            },
            parts: [[0.; 3]; 8],
            previous_parts: [[0.; 3]; 8],
            health: 200.,
            phase: 0,
            death_ticks: 0,
            command_swing: Default::default(),
            ticks: 0,
            hurts: 0,
            attacker: None,
            crystal: None,
        };
        let mut sitting_damage = 0.;
        let mut waypoint = crate::protocol::waypoint::Icon::default();
        let mut xp = if fight.previously_killed { 500 } else { 12000 };
        if let Some(Tag::Compound(s)) = fight.document.as_ref().and_then(|doc| doc.get(ENTITY)) {
            waypoint = crate::protocol::waypoint::Icon::load(s)?;
            let record = EntityRecord::read(s)?;
            let (
                Some(&Tag::Float(health)),
                Some(&Tag::Int(phase)),
                Some(&Tag::Int(death_ticks)),
                Some(&Tag::Float(damage)),
                Some(&Tag::Int(points)),
            ) = (
                s.get("Health"),
                s.get("DragonPhase"),
                s.get("DragonDeathTime"),
                s.get("sitting_damage_received"),
                s.get("exp_to_drop"),
            )
            else {
                return Err(invalid("incomplete dragon record"));
            };
            body.pose = record.pose;
            body.pose.motion = body.pose.loaded_motion();
            body.uuid = record.uuid;
            body.ticks = record.ticks_lived;
            body.health = f32::from_bits(health);
            body.phase = phase;
            body.death_ticks = death_ticks;
            sitting_damage = f32::from_bits(damage);
            xp = points;
            if record.id != "minecraft:ender_dragon"
                || record.uuid == [0; 16]
                || !(0..=9).contains(&phase)
                || !(0..=200).contains(&death_ticks)
                || !(0.0..=200.0).contains(&body.health)
                || !(0.0..=50.0).contains(&sitting_damage)
                || !matches!(points, 0 | 500 | 12000)
                || body.health > 0. && death_ticks != 0
                || body.pose.pos.iter().any(|v| v.abs() > 1024.)
            {
                return Err(invalid("invalid dragon record"));
            }
        }
        body.parts.fill(body.pose.pos);
        body.previous_parts = body.parts;
        Ok(Self {
            history: [(body.pose.pos[1], body.pose.rotation[0]); 17],
            waypoint,
            body,
            route: Route::load(world)?,
            walls: Arc::new(farming::DragonWalls::load(&sim.registry)?),
            in_wall: false,
            random,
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
            xp,
        })
    }

    fn record(&self) -> io::Result<Compound> {
        let body = &self.body;
        let mut record = EntityRecord::create("minecraft:ender_dragon", body.uuid, body.pose)?;
        self.waypoint.save(&mut record);
        record.insert("Health", Tag::Float(body.health.to_bits()));
        record.insert("DragonPhase", Tag::Int(body.phase));
        record.insert("DragonDeathTime", Tag::Int(body.death_ticks));
        record.insert("Spigot.ticksLived", Tag::Int(body.ticks));
        record.insert(
            "sitting_damage_received",
            Tag::Float(self.sitting_damage.to_bits()),
        );
        record.insert("exp_to_drop", Tag::Int(self.xp));
        Ok(record)
    }
}

impl Fight {
    fn write(&mut self, world: &World, record: Option<Compound>) -> io::Result<()> {
        let root = world.save.root();
        if saved::read_saved(root, FILE)? != self.document {
            return Err(invalid("dragon data changed outside the fight"));
        }
        let mut next = self.store(self.document.as_ref());
        let Some(Tag::Compound(fields)) = next.get_mut("data") else {
            unreachable!()
        };
        if let Some(entity) = record {
            fields.insert("dragon_uuid", entity.get("UUID").unwrap().clone());
            next.insert(ENTITY, Tag::Compound(entity));
        } else {
            fields.remove("dragon_uuid");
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
