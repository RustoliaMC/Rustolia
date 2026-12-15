//! CombatTracker entries are transient. The 100 tick kill credit belongs to
//! LivingEntity separately, including when a hook only records a combat entry.
use super::*;
use std::collections::VecDeque;

const END: u32 = 67;
const ENTER: u32 = 68;
const MAX_ENTRIES: usize = 10_240;

#[derive(Clone, Copy)]
pub(super) enum Source {
    Player([u8; 16]),
    Mob([u8; 16]),
    Dragon,
}

impl Source {
    pub(super) fn of(impact: Option<Impact<'_>>, player: Option<[u8; 16]>) -> Option<Self> {
        if let Some(uuid) = player {
            return Some(Self::Player(uuid));
        }
        match impact? {
            Impact::Command(hit) => {
                let actor = hit.cause.as_ref()?.actor;
                match actor.kind {
                    "minecraft:ender_dragon" => Some(Self::Dragon),
                    kind => crate::mobs::Kind::from_id(kind).map(|_| Self::Mob(actor.uuid)),
                }
            }
            Impact::Mob(hit, _) | Impact::Fangs(hit, _) if hit.source > 0 => {
                Some(Self::Mob(hit.uuid))
            }
            Impact::Arrow(hit, _) => hit.shooter_mob.as_ref().map(|m| Self::Mob(m.uuid)),
            Impact::Fireball(hit) => hit.shooter_mob.as_ref().map(|m| Self::Mob(m.uuid)),
            Impact::Wind(hit, _) => hit.shooter_mob.as_ref().map(|m| Self::Mob(m.uuid)),
            Impact::Bullet(hit) => hit.owner.map(|(_, uuid, _, _)| Self::Mob(uuid)),
            Impact::Creeper(hit) => Some(Self::Mob(hit.uuid)),
            Impact::Dragon(_) => Some(Self::Dragon),
            _ => None,
        }
    }

    // Folia consults the present owner and equipment when displaying the
    // message. Do not retain a live player or cross-region entity reference.
    fn display(self, session: &Session<'_>) -> Option<(String, Option<String>)> {
        let slot = session.slot;
        match self {
            Self::Player(uuid) => {
                let name = Life::local_player(slot, session.world, uuid)?;
                let players = slot.roster.entities_for(slot.dimension());
                let item = players
                    .current_id(uuid)
                    .and_then(|id| players.details(id))
                    .and_then(|details| {
                        details
                            .inventory
                            .get(details.selected)?
                            .as_ref()?
                            .custom_name()
                    });
                Some((name, item))
            }
            Self::Mob(uuid) => {
                let owner = session
                    .world
                    .live
                    .owner(slot.entity_handle().attached_chunk()?)?;
                let groups = session.world.mob_snapshot(session.view.center);
                let mob = groups
                    .iter()
                    .flat_map(|group| group.iter())
                    .find(|m| m.uuid == uuid)?;
                if session.world.live.owner(mob.pose.chunk()) != Some(owner) {
                    return None;
                }
                let name = mob.custom_name.clone().unwrap_or_else(|| {
                    mob.kind
                        .id()
                        .trim_start_matches("minecraft:")
                        .split('_')
                        .map(|word| {
                            let mut letters = word.chars();
                            match letters.next() {
                                Some(first) => {
                                    format!("{}{}", first.to_ascii_uppercase(), letters.as_str())
                                }
                                None => String::new(),
                            }
                        })
                        .collect::<Vec<_>>()
                        .join(" ")
                });
                Some((name, None))
            }
            Self::Dragon => session
                .world
                .dragon()
                .map(|_| ("Ender Dragon".into(), None)),
        }
    }
}

#[derive(Clone, Copy)]
enum Location {
    Ladder,
    Vines,
    Twisting,
    Weeping,
    Scaffolding,
    Climbable,
    Water,
}

impl Location {
    fn at(view: &View, climbing: Option<[i32; 3]>, water: bool) -> Option<Self> {
        if let Some(pos) = climbing {
            let state = view.block(pos)?;
            return Some(match state.name().to_string_lossy().as_str() {
                id if id == "minecraft:ladder" || id.ends_with("_trapdoor") => Self::Ladder,
                "minecraft:vine" => Self::Vines,
                "minecraft:weeping_vines" | "minecraft:weeping_vines_plant" => Self::Weeping,
                "minecraft:twisting_vines" | "minecraft:twisting_vines_plant" => Self::Twisting,
                "minecraft:scaffolding" => Self::Scaffolding,
                _ => Self::Climbable,
            });
        }
        water.then_some(Self::Water)
    }

    fn accident(self) -> &'static str {
        match self {
            Self::Ladder => "fell off a ladder",
            Self::Vines => "fell off some vines",
            Self::Twisting => "fell off some twisting vines",
            Self::Weeping => "fell off some weeping vines",
            Self::Scaffolding => "fell off scaffolding",
            Self::Climbable => "fell while climbing",
            Self::Water => "fell out of the water",
        }
    }
}

struct Entry {
    source: Option<Source>,
    cause: &'static str,
    damage: f32,
    distance: f32,
    location: Option<Location>,
}

impl Entry {
    fn fall(&self) -> bool {
        matches!(
            self.cause,
            "fall" | "ender_pearl" | "stalagmite" | "out_of_world"
        )
    }
}

#[derive(Default)]
pub(in crate::play::game) struct Tracker {
    entries: VecDeque<Entry>,
    last: u32,
    start: Option<u32>,
    climbing: Option<[i32; 3]>,
    water: bool,
    pub(super) landing: Option<f32>,
}

impl Tracker {
    pub(super) fn contact(&mut self, view: &View, pose: Pose, water: bool) {
        let pos = pose.pos.map(|v| v.floor() as i32);
        if attack::climbable(view, pos) {
            self.climbing = Some(pos);
        }
        self.water = water;
    }

    pub(super) fn landed(&mut self) {
        self.climbing = None;
    }

    pub(super) fn recheck(
        &mut self,
        session: &mut Session<'_>,
        now: u32,
        death: bool,
    ) -> io::Result<()> {
        if self.entries.is_empty() {
            return Ok(());
        }
        let reset = if self.start.is_some() { 300 } else { 100 };
        if death || now.wrapping_sub(self.last) > reset {
            self.entries.clear();
            if let Some(start) = self.start.take() {
                let mut bytes = Vec::new();
                put_varint(&mut bytes, now.wrapping_sub(start) as usize);
                session.conn.send(END, &bytes)?;
            }
        }
        Ok(())
    }

    pub(super) fn record(
        &mut self,
        session: &mut Session<'_>,
        now: u32,
        cause: &'static str,
        source: Option<Source>,
        damage: f32,
        distance: f64,
    ) -> io::Result<()> {
        self.recheck(session, now, false)?;
        // Paper trims before appending, using a strict comparison.
        while self.entries.len() > MAX_ENTRIES {
            self.entries.pop_front();
        }
        let location = Location::at(&session.view, self.climbing, self.water);
        self.entries.push_back(Entry {
            source,
            cause,
            damage,
            location,
            distance: self.landing.unwrap_or(distance as f32),
        });
        self.last = now;
        if source.is_some() && self.start.is_none() {
            self.start = Some(now);
            session.conn.send(ENTER, &[])?;
        }
        Ok(())
    }

    fn significant_fall(&self) -> Option<&Entry> {
        let mut result = None;
        let mut alternative = None;
        let mut best = 0.;
        let mut alt_damage = 0.;
        for (index, entry) in self.entries.iter().enumerate() {
            let distance = if entry.cause == "out_of_world" {
                f32::MAX
            } else {
                entry.distance
            };
            if entry.fall() && distance > best {
                best = distance;
                result = self.entries.get(index.saturating_sub(1));
            }
            if entry.location.is_some() && entry.damage > alt_damage {
                alternative = Some(entry);
                alt_damage = entry.damage;
            }
        }
        if best > 5. {
            result
        } else if alt_damage > 5. {
            alternative
        } else {
            None
        }
    }

    pub(super) fn fall_message(&self, session: &Session<'_>, credit: Option<String>) -> String {
        let victim = &session.slot.name;
        let Some(entry) = self.significant_fall() else {
            return match credit {
                Some(name) => {
                    format!("{victim} hit the ground too hard while trying to escape {name}")
                }
                None => format!("{victim} hit the ground too hard"),
            };
        };
        if entry.fall() {
            let description = entry
                .location
                .map_or("fell from a high place", Location::accident);
            return format!("{victim} {description}");
        }
        let Some((name, item)) = entry.source.and_then(|s| s.display(session)) else {
            return format!("{victim} was doomed to fall");
        };
        let suffix = item.map_or_else(String::new, |item| format!(" using [{item}]"));
        format!("{victim} was doomed to fall by {name}{suffix}")
    }
}

impl Player {
    pub(in crate::play::game::life) fn reeled(
        &mut self,
        session: &mut Session<'_>,
        uuid: [u8; 16],
    ) -> io::Result<()> {
        self.life.combat.record(
            session,
            self.life.age,
            "thrown",
            Some(Source::Player(uuid)),
            self.life.state.health,
            self.life.state.fall_distance,
        )
    }
}
