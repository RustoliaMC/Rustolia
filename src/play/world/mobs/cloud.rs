//! Area effect clouds are stationary entities, owned by the impact chunk.
//! Capture targets before shrinking, as in AreaEffectCloud.serverTick.
use super::*;
use crate::brewing::Effect;
use crate::consumption::drink::Bottle;
use crate::effects::{
    ActiveEffects,
    cloud::{Breath, Cloud, Step},
    potion_color,
};
use crate::thrown::Thrown;
mod configured;
mod dragon;
mod saved;

#[derive(Clone, Copy)]
pub(in crate::play) struct CloudSnapshot {
    pub id: i32,
    pub uuid: [u8; 16],
    pub pos: [f64; 3],
    pub radius: f32,
    pub waiting: bool,
    pub color: u32,
    pub age: i32,
}

/// Dose scale belongs to the server-side potion, independent of the
/// particle data a client receives in the cloud snapshot.
#[derive(Clone, Copy)]
pub(in crate::play) struct CloudPulse<'a> {
    pub source: &'a CloudSnapshot,
    pub duration_scale: f32,
    pub custom_color: Option<i32>,
    pub custom_effects: bool,
    pub approved: bool,
}

impl<'a> From<&'a CloudSnapshot> for CloudPulse<'a> {
    fn from(source: &'a CloudSnapshot) -> Self {
        Self {
            source,
            duration_scale: 0.25,
            custom_color: None,
            custom_effects: false,
            approved: false,
        }
    }
}

impl CloudSnapshot {
    // PotionContents colors are always opaque ARGB. The particle payload
    // for dragon breath is a float, never a potion color.
    pub const DRAGON_BREATH: u32 = 0;
}

#[derive(Clone)]
pub(super) struct Resident {
    pub(super) id: i32,
    pub(super) uuid: [u8; 16],
    pub(super) pos: [f64; 3],
    pub(super) shooter: Option<[u8; 16]>,
    potion: Option<String>,
    state: Cloud,
    settings: Option<configured::Settings>,
}
pub(super) type Groups = HashMap<ChunkPos, Arc<Vec<Resident>>>;

impl Resident {
    pub(super) fn body(&self) -> crate::registry::CollisionBox {
        crate::effects::cloud::bounds(self.pos, self.state.radius)
    }

    fn snapshot(&self, effects: &[Effect]) -> CloudSnapshot {
        CloudSnapshot {
            id: self.id,
            uuid: self.uuid,
            pos: self.pos,
            radius: self.state.radius,
            waiting: self.state.waiting,
            color: if self.state.breath.is_some() {
                CloudSnapshot::DRAGON_BREATH
            } else {
                self.state
                    .lingering
                    .as_ref()
                    .and_then(|extra| extra.bottle.color)
                    .map(|color| color as u32 | 0xff000000)
                    .or_else(|| potion_color(effects))
                    .unwrap_or(0xff385dc6)
            },
            age: self.state.age,
        }
    }

    fn chunk(&self) -> ChunkPos {
        ChunkPos::new(
            self.pos[0].floor() as i32 >> 4,
            self.pos[2].floor() as i32 >> 4,
        )
    }

    fn effects<'a>(&'a self, sim: &'a Simulation) -> io::Result<&'a [Effect]> {
        if let Some(extra) = &self.state.lingering {
            return extra
                .effects(sim.potions.as_deref())
                .ok_or_else(|| invalid("unsupported lingering effects"));
        }
        if let Some(custom) = &self.state.custom {
            return Ok(custom);
        }
        if let Some(breath) = self.state.breath {
            return Ok(dragon::damage(breath));
        }
        match &self.potion {
            None => Ok(&[]),
            Some(name) => sim
                .potions
                .as_ref()
                .and_then(|table| table.effects(name))
                .filter(|list| ActiveEffects::supports(list))
                .ok_or_else(|| invalid("unsupported cloud potion")),
        }
    }

    fn edit(&mut self, sim: &Simulation, tuning: Option<CloudTuning>, particle: Option<crate::nbt::Compound>) {
        if tuning.is_none() && particle.is_none() {
            return;
        }
        let settings = self.settings.get_or_insert_with(|| configured::Settings::from_state(&mut self.state));
        if let Some(tuning) = tuning {
            settings.update(&mut self.state, tuning);
        }
        if let Some(particle) = particle {
            settings.update_particle(particle, &sim.registry);
        }
    }

    fn pulse(
        &mut self,
        sim: &Simulation,
        chunks: &Chunks,
        live: &TickWorld,
        ground: &ground::Ground,
    ) -> io::Result<bool> {
        let effects: Arc<[Effect]> = self.effects(sim)?.into();
        if effects.is_empty() {
            return Ok(true);
        }
        let potion = if self.potion.is_none() {
            u32::MAX // no base potion, encoded as -1 for the event adapter
        } else {
            self.potion
                .as_deref()
                .and_then(|name| sim.registry.id("minecraft:potion", name))
                .ok_or_else(|| invalid("unknown cloud potion"))?
        };
        let source = self.snapshot(&effects);
        let extra = self.state.lingering.as_ref();
        let custom_count = extra.map_or(0, |extra| extra.bottle.effects.len());
        let pulse = CloudPulse {
            source: &source,
            duration_scale: self.state.duration_scale,
            custom_color: extra.and_then(|extra| extra.bottle.color),
            custom_effects: custom_count > 0,
            approved: false,
        };
        let players = sim.players.cloud_candidates(live, &self.state, self.pos);
        let residents = sim.cloud_mobs(chunks, &self.state, self.pos);
        let shooter = self.shooter.unwrap_or_default();
        // Entity discovery order across players and mobs is not exposed
        // by the independent region snapshots. Use stable local order.
        let mut targets = players;
        targets.extend(residents);
        if let Some(settings) = &self.settings {
            targets.retain(|id| settings.eligible(*id));
        }
        let mut approved = false;
        if sim.cloud_apply_events.is_some()
            && (!targets.is_empty() || sim.cloud_overlap(chunks, live, &source))
        {
            if let Some(reply) = sim.approve_cloud_targets(
                chunks,
                pulse,
                self.shooter,
                self.potion.as_deref(),
                self.state.custom.as_deref().or_else(|| {
                    pulse
                        .custom_effects
                        .then(|| &effects[effects.len() - custom_count..])
                }),
                self.settings.as_ref().map_or_else(|| self.state.tuning(), |s| s.tuning(self.state.radius)),
                self.settings.as_ref().and_then(|s| s.particle(&sim.registry).ok().flatten()),
                &mut targets,
            ) {
                self.edit(sim, reply.tuning, reply.particle);
                approved = true;
                if reply.removed {
                    return Ok(false);
                }
            }
        }
        let pulse = CloudPulse { approved, ..pulse };
        for id in targets {
            let applied = if (FIRST_ID..END_ID).contains(&id) {
                sim.dose_cloud_mob(chunks, ground, id, pulse, shooter, &effects)?
            } else {
                sim.players
                    .dose_cloud(live, id, pulse, shooter, &effects, potion)
            };
            if applied {
                let step = match &mut self.settings {
                    Some(s) => s.applied(&mut self.state, id),
                    None => self.state.applied(id),
                };
                if step == Step::Discard {
                    return Ok(false);
                }
            }
        }
        Ok(true)
    }
}

impl Simulation {
    pub(super) fn cloud_proposal(&self, pos: [f64; 3]) -> io::Result<CloudProposal> {
        let mut uuid = [0; 16];
        getrandom::fill(&mut uuid).map_err(io::Error::other)?;
        uuid[6] = (uuid[6] & 15) | 64;
        uuid[8] = (uuid[8] & 63) | 128;
        Ok(CloudProposal {
            id: self.allocate()?,
            uuid,
            pos,
        })
    }

    pub(super) fn start_cloud(
        &self,
        live: &TickWorld,
        shot: &Thrown,
        proposal: CloudProposal,
        tuning: Option<CloudTuning>,
        particle: Option<crate::nbt::Compound>,
    ) -> io::Result<()> {
        let bottle =
            Bottle::from_item(&shot.item).ok_or_else(|| invalid("invalid lingering potion"))?;
        let mut cloud = Resident {
            id: proposal.id,
            uuid: proposal.uuid,
            pos: proposal.pos,
            shooter: self.players.shot_player(shot.owner, live),
            potion: bottle.base.clone(),
            settings: None,
            state: Cloud::lingering(bottle, Bottle::duration_scale(&shot.item)),
        };
        if !live.owns(cloud.chunk()) {
            return Ok(());
        }
        cloud.edit(self, tuning, particle);
        self.add_cloud(cloud)
    }

    pub(super) fn creeper_cloud(&self, mob: &Mob) -> io::Result<()> {
        if self.disable_creeper_lingering_effect || mob.effects.is_empty() {
            return Ok(());
        }
        let state = Cloud::creeper(&mob.effects)?;
        let proposal = self.cloud_proposal(mob.pose.pos)?;
        self.add_cloud(Resident {
            id: proposal.id,
            uuid: proposal.uuid,
            pos: proposal.pos,
            shooter: Some(mob.uuid),
            potion: None,
            settings: None,
            state,
        })
    }

    pub(super) fn add_cloud(&self, cloud: Resident) -> io::Result<()> {
        cloud.validate_java(self)?;
        if self
            .registry
            .id("minecraft:entity_type", "minecraft:area_effect_cloud")
            .is_none()
        {
            return Err(invalid("missing cloud entity type"));
        }
        let mut clouds = self.clouds.lock().unwrap();
        Arc::make_mut(clouds.entry(cloud.chunk()).or_default()).push(cloud);
        Ok(())
    }

    pub(in crate::play::world) fn tick_clouds(
        &self,
        chunks: &Chunks,
        live: &TickWorld,
        ground: &ground::Ground,
    ) -> io::Result<()> {
        let groups = {
            let clouds = self.clouds.lock().unwrap();
            chunks.entity_groups(live, &clouds)
        };
        // Do not hold the index while resolving a dose, including death
        // rewards. Checkpoint the resulting radius and mob changes together.
        let _checkpoint = self.rewards.read().unwrap();
        for (pos, group) in groups {
            let mut next = Vec::with_capacity(group.len());
            for mut entity in group.iter().cloned() {
                // DragonSittingFlamingPhase.end discards the phase's cloud
                // even when its 200-tick active lifetime has not elapsed.
                if entity.state.breath == Some(Breath::Flame)
                    && let Some(dragon) = self.dragon.upgrade().and_then(|d| d.active_dragon())
                    && (dragon.phase != 5
                        || dragon.health <= 0.
                        || Some(dragon.uuid) != entity.shooter)
                {
                    continue;
                }
                let step = match &mut entity.settings {
                    Some(s) => s.tick(&mut entity.state),
                    None => entity.state.tick(),
                };
                let keep = match step {
                    Step::Discard => false,
                    Step::Idle => true,
                    Step::Apply => entity.pulse(self, chunks, live, ground)?,
                };
                if keep {
                    next.push(entity);
                }
            }
            let mut clouds = self.clouds.lock().unwrap();
            if next.is_empty() {
                clouds.remove(&pos);
            } else {
                clouds.insert(pos, Arc::new(next));
            }
        }
        Ok(())
    }
}

impl World {
    pub(in crate::play) fn cloud_snapshot<'a>(
        &self,
        area: impl Into<TrackingView<'a>>,
    ) -> Vec<CloudSnapshot> {
        let view = area.into();
        let Some(sim) = self.mobs.get() else {
            return Vec::new();
        };
        let groups = {
            let clouds = sim.clouds.lock().unwrap();
            if clouds.is_empty() {
                return Vec::new();
            }
            view.grid()
                .filter_map(|pos| clouds.get(&pos).cloned())
                .collect::<Vec<_>>()
        };
        groups
            .iter()
            .flat_map(|group| group.iter())
            .map(|cloud| {
                // The potion was resolved once, at impact or checkpoint load.
                cloud.snapshot(cloud.effects(sim).expect("validated cloud"))
            })
            .collect()
    }
}
