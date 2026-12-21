//! Shared BlockAttachedEntity removal. A frame struck by a projectile
//! releases its displayed item first, while an explosion removes both.
use super::*;
use crate::drops::GroundItem;
use crate::play::{BottleImpact, DecorationEvent, DecorationTarget};
use crate::player_data::Item;
use crate::registry::CollisionBox;
use crate::thrown::{Hit as Contact, Thrown};

mod contact;

impl Simulation {
    /// BlockAttachedEntity offsets the first support check by the new
    /// entity id. This timer advances only while its chunk is ticking.
    pub(super) fn hanging_check(&self, id: i32, ticks: &mut Option<u32>) -> bool {
        let period = self.hanging_tick_frequency;
        let elapsed = ticks.get_or_insert_with(|| id as u32 % period);
        if *elapsed >= period {
            *elapsed = 0;
            true
        } else {
            *elapsed += 1;
            false
        }
    }
}

pub(super) fn active_chunks(
    sim: &Simulation,
    chunks: &Chunks,
    live: &TickWorld,
) -> HashSet<ChunkPos> {
    chunks
        .entity_ticking_keys()
        .iter()
        .filter_map(|&key| {
            let chunk = chunks.get(&key)?;
            (sim.gameplay_editable(chunk)
                && live.owns(key)
                && live
                    .tick_readiness(key)
                    .is_some_and(|s| s.status == FullChunkStatus::EntityTicking))
            .then_some(key)
        })
        .collect()
}

pub(super) enum Attached {
    Frame(Frame),
    Painting(Painting),
    Cushion(Cushion),
}

impl Attached {
    fn id(&self) -> i32 {
        match self {
            Self::Frame(f) => f.id,
            Self::Painting(p) => p.id,
            Self::Cushion(c) => c.id,
        }
    }
    pub(super) fn pose(&self) -> EntityPose {
        match self {
            Self::Frame(f) => f.pose(),
            Self::Painting(p) => p.pose,
            Self::Cushion(c) => c.pose,
        }
    }
    fn anchor(&self) -> [i32; 3] {
        match self {
            Self::Frame(f) => f.pos,
            Self::Painting(p) => p.pos,
            Self::Cushion(c) => c.pose.pos.map(|v| v.floor() as i32),
        }
    }
    fn body(&self) -> CollisionBox {
        match self {
            Self::Frame(f) => f.bounds(),
            Self::Painting(p) => p.bounds(),
            Self::Cushion(c) => c.body(),
        }
    }

    pub(super) fn target(&self) -> io::Result<DecorationTarget> {
        Ok(match self {
            Self::Painting(p) => return p.target(),
            Self::Frame(f) => DecorationTarget {
                entity: f.id,
                uuid: f.uuid,
                kind: f.kind(),
                pos: f.pos,
                face: f.face,
                pose: f.pose(),
                stack: f.stack()?,
                displayed: f.item.clone(),
                rotation: f.rotation,
                variant: None,
            },
            Self::Cushion(c) => DecorationTarget {
                entity: c.id,
                uuid: c.uuid,
                kind: Cushion::KIND,
                pos: self.anchor(),
                face: 1,
                pose: c.pose,
                stack: c.stack.clone(),
                displayed: None,
                rotation: 0,
                variant: None,
            },
        })
    }

    fn fixed(&self) -> bool {
        matches!(self, Self::Frame(frame) if frame.fixed())
    }

    // Ordinary contacts, piston movement and support loss cannot dislodge
    // fixed frames. Commands can explicitly bypass invulnerability.
    fn live(&self, sim: &Simulation, chunks: &Chunks, owner: &TickWorld) -> bool {
        !self.fixed() && self.loaded(sim, chunks, owner)
    }

    fn loaded(&self, sim: &Simulation, chunks: &Chunks, owner: &TickWorld) -> bool {
        let [x, _, z] = self.anchor();
        [ChunkPos::new(x >> 4, z >> 4), self.pose().chunk()]
            .into_iter()
            .all(|k| {
                owner.owns(k)
                    && chunks
                        .get(&k)
                        .is_some_and(|c| sim.gameplay_editable(c) && c.writing.strong_count() == 0)
            })
    }

    #[allow(clippy::too_many_arguments)]
    fn prepare(
        self,
        sim: &Simulation,
        chunks: &Chunks,
        ground: &ground::Ground,
        cause: Cause,
        player: i32,
        creative: bool,
        mut displayed: Option<Item>,
    ) -> io::Result<Loss> {
        let mut stacks = Vec::new();
        let drop_item = sim.clock.rules().entity_drops && !creative;
        let mut keep = false;
        let pos = match &self {
            Self::Frame(f) => {
                keep = matches!(cause, Cause::Projectile) && f.item.is_some();
                if drop_item && !f.fixed() {
                    if !keep {
                        stacks.push(f.stack()?);
                    }
                    if let Some(mut item) = displayed.take()
                        && f.drops_displayed_item()?
                    {
                        item.count = 1;
                        crate::menu::metadata(&sim.registry, &item)?;
                        stacks.push(item);
                    }
                }
                f.eye_drop()
            }
            Self::Painting(p) => {
                if drop_item {
                    stacks.push(p.stack()?);
                }
                p.drop_pos()
            }
            Self::Cushion(c) => {
                if drop_item {
                    stacks.push(c.stack.clone());
                }
                c.pose.pos
            }
        };
        let mut drops = if stacks.is_empty() {
            Vec::new()
        } else {
            ground.prepare(chunks, ground::Source::Mob(pos), stacks)?
        };
        if matches!(cause, Cause::Lightning) {
            for item in &mut drops {
                item.protect_from_lightning();
            }
        }
        Ok(Loss {
            decoration: self,
            drops,
            keep,
            player,
            cause,
        })
    }
}

#[derive(Clone, Copy)]
enum Cause {
    Player,
    Support,
    Projectile,
    Blast,
    Piston,
    Lightning,
}

struct Loss {
    decoration: Attached,
    drops: Vec<GroundItem>,
    keep: bool,
    player: i32,
    cause: Cause,
}

impl Loss {
    /// Caller owns the checkpoint guard. Do not reacquire it while a
    /// projectile or explosion is already publishing its other changes.
    fn publish(&mut self, sim: &Simulation, ground: &ground::Ground) -> bool {
        match &self.decoration {
            Attached::Frame(f) => {
                let mut all = sim.frames.lock().unwrap();
                let k = (f.pos, f.face);
                if !all
                    .get(&k)
                    .and_then(Option::as_ref)
                    .is_some_and(|live| live.matches(f))
                {
                    return false;
                }
                f.change_map(sim, None);
                if self.keep {
                    all.get_mut(&k).unwrap().as_mut().unwrap().item = None;
                } else {
                    f.remove(&mut all);
                }
            }
            Attached::Painting(p) => {
                if sim.paintings.lock().unwrap().remove(&p.id).is_none() {
                    return false;
                }
            }
            Attached::Cushion(c) => {
                if sim.cushions.lock().unwrap().remove(&c.id).is_none() {
                    return false;
                }
            }
        }
        if !self.drops.is_empty() {
            ground.publish(std::mem::take(&mut self.drops));
        }
        true
    }

    fn feedback(self, sim: &Simulation, chunks: &mut Chunks) {
        if let Attached::Cushion(c) = &self.decoration {
            c.removed(sim, chunks, 6, self.player);
            return;
        }
        let actor = (self.player >= 0).then_some(self.player);
        let at = self.decoration.pose().pos;
        if !self.keep && !matches!(self.cause, Cause::Support) {
            sim.decoration_game_event(chunks, at, "minecraft:entity_die", actor);
        }
        match self.decoration {
            Attached::Frame(f) => {
                if let Some(cell) = chunks.get_mut(&f.pose().chunk()) {
                    cell.container_changed(f.pos);
                }
                f.sound(sim, if self.keep { "remove_item" } else { "break" });
                sim.decoration_game_event(chunks, at, "minecraft:block_change", actor);
            }
            Attached::Painting(_) if sim.clock.rules().entity_drops => {
                sim.play_sound("minecraft:entity.painting.break", 6, at, 1., 1.);
            }
            _ => {}
        }
    }
}

impl Simulation {
    pub(super) fn command_decoration(
        &self,
        chunks: &mut Chunks,
        ground: Option<&ground::Ground>,
        key: ChunkPos,
        target: crate::commands::data::Candidate,
        hit: &crate::play::game::command::mailbox::harm::Hit,
    ) -> io::Result<Option<bool>> {
        let (Some(d), Some(ground), Some(owner)) = (
            self.decoration(target.id, key),
            ground,
            self.owner.upgrade(),
        ) else {
            return Ok(None);
        };
        if !d.loaded(self, chunks, &owner) || d.pose().chunk() != key {
            return Ok(None);
        }
        let info = d.target()?;
        if info.uuid != target.uuid {
            return Ok(None);
        }
        let player = hit.cause_player().map_or(-1, |t| t.actor.id);
        let fixed = d.fixed();
        if fixed
            && !hit.kill
            && !crate::armor::tags::DamageTags::new(&self.registry, hit.kind)
                .has("minecraft:bypasses_invulnerability")
            && !(player > 0
                && self
                    .players
                    .state(player)
                    .is_some_and(|p| p.mode == GameMode::Creative))
        {
            return Ok(Some(false));
        }
        let blast = crate::armor::tags::DamageTags::new(&self.registry, hit.kind)
            .has("minecraft:is_explosion");
        let keep = info.displayed.is_some() && !fixed && !blast && !hit.kill;
        if !keep
            && !self.clock.rules().mob_griefing
            && hit
                .cause
                .as_ref()
                .is_some_and(|a| Kind::from_id(a.actor.kind).is_some())
        {
            return Ok(Some(false));
        }
        let displayed = if !hit.kill && player > 0 {
            let Some(items) = self.decoration_event(chunks, info, 1, player, 0, hit.amount, None)
            else {
                return Ok(Some(false));
            };
            items
        } else {
            info.displayed
        };
        let cause = if blast {
            Cause::Blast
        } else if keep {
            Cause::Projectile
        } else {
            Cause::Player
        };
        let mut loss = d.prepare(self, chunks, ground, cause, player, hit.kill, displayed)?;
        {
            let _guard = self.rewards.read().unwrap();
            if !loss.publish(self, ground) {
                return Ok(None);
            }
        }
        loss.feedback(self, chunks);
        Ok(Some(true))
    }

    pub(super) fn decoration_game_event(
        &self,
        chunks: &mut Chunks,
        at: [f64; 3],
        event: &'static str,
        player: Option<i32>,
    ) {
        if let Some(circuit) = self.circuit.upgrade()
            && let Some(power) = circuit.get()
        {
            power.game_event(chunks, at, event, player);
        }
    }

    #[allow(clippy::too_many_arguments)]
    pub(super) fn decoration_event(
        &self,
        chunks: &Chunks,
        target: DecorationTarget,
        action: u8,
        player: i32,
        hand: u8,
        damage: f32,
        projectile: Option<Box<BottleImpact>>,
    ) -> Option<Option<Item>> {
        let Some(hook) = &self.decoration_events else {
            return Some(target.displayed);
        };
        let owner = self.owner.upgrade()?;
        let [x, _, z] = target.pos;
        let key = ChunkPos::new(x >> 4, z >> 4);
        if !owner.owns(key) || !owner.owns(target.pose.chunk()) {
            return None;
        }
        let chunk = chunks.get(&key)?.chunk.read().unwrap().clone();
        hook(DecorationEvent {
            action,
            player,
            hand,
            damage,
            projectile,
            chunk,
            owner,
            entity: target.entity,
            uuid: target.uuid,
            kind: target.kind,
            pos: target.pos,
            face: target.face,
            pose: target.pose,
            stack: target.stack,
            displayed: target.displayed,
            rotation: target.rotation,
            variant: target.variant,
        })
    }

    pub(super) fn decoration_support_loss(
        &self,
        chunks: &mut Chunks,
        ground: &ground::Ground,
        d: Attached,
    ) -> io::Result<()> {
        let Some(owner) = self.owner.upgrade() else {
            return Ok(());
        };
        if !d.live(self, chunks, &owner) {
            return Ok(());
        }
        let [x, y, z] = d.pose().pos.map(|v| v.floor() as i32);
        let obstruction = {
            let snapshot = chunks[&d.pose().chunk()].chunk.read().unwrap();
            snapshot
                .block(x, y, z)
                .is_some_and(|s| !self.registry.is_air(s))
        };
        let target = d.target()?;
        let displayed = target.displayed.clone();
        if self
            .decoration_event(
                chunks,
                target,
                if obstruction { 3 } else { 2 },
                -1,
                0,
                0.,
                None,
            )
            .is_none()
        {
            return Ok(());
        }
        let mut loss = d.prepare(self, chunks, ground, Cause::Support, -1, false, displayed)?;
        {
            let _guard = self.rewards.read().unwrap();
            if !loss.publish(self, ground) {
                return Ok(());
            }
        }
        loss.feedback(self, chunks);
        Ok(())
    }
}

impl World {
    pub(in crate::play) fn attack_painting(
        &self,
        view: &View,
        slot: &roster::Slot,
        entity: i32,
        eye: [f64; 3],
        reach: f64,
        creative: bool,
    ) -> io::Result<bool> {
        let Some(sim) = self.mobs.get() else {
            return Ok(false);
        };
        let Some(p) = sim.paintings.lock().unwrap().get(&entity).cloned() else {
            return Ok(false);
        };
        if (self.copied() && !self.in_place_java())
            || !visible(view.center, p.pose.chunk())
            || !roster::combat::reachable(eye, &p.bounds(), reach)
            || self
                .spawn_protection
                .as_ref()
                .is_some_and(|g| g.applies(p.pos, slot.profile_id))
        {
            return Ok(true);
        }
        let owner = self.live.clone();
        let residents = self.mobs.clone();
        let player = slot.id;
        self.ground_call(view, Some(slot), move |ground, chunks, claim| {
            let Some(sim) = residents.get() else {
                return claim.respond(true);
            };
            if sim.paintings.lock().unwrap().get(&entity).is_none() {
                return claim.respond(true);
            }
            let d = Attached::Painting(p);
            if !d.live(sim, chunks, &owner)
                || sim
                    .decoration_event(chunks, d.target()?, 1, player, 0, 0., None)
                    .is_none()
            {
                return claim.respond(true);
            }
            let mut loss = d.prepare(sim, chunks, ground, Cause::Player, player, creative, None)?;
            let mut changed = false;
            claim.commit(|| {
                let _guard = sim.rewards.read().unwrap();
                changed = loss.publish(sim, ground);
                Ok(true)
            })?;
            if changed {
                loss.feedback(sim, chunks);
            }
            Ok(())
        })
    }
}

#[cfg(test)]
pub(super) mod tests {
    use super::*;
    use crate::commands::{Command, CommandSet};
    use crate::play::{CENTER, Roster, time};

    // Pause before installing residents so each test controls the first
    // support check or release tick, including after a checkpoint reopen.
    pub(in crate::play::world::mobs) fn with_world(
        root: &tempfile::TempDir,
        settings: &PlaySettings,
        test: impl FnOnce(&Arc<World>, &View, &Roster) -> io::Result<()>,
    ) -> io::Result<()> {
        let root = root.path();
        let registry = Arc::new(RegistrySnapshot::load(crate::registry::VANILLA_SNAPSHOT)?);
        let (mut world, executor) = World::open(root, settings.rate)?;
        world.registry = Some(registry.clone());
        world.install_ground(
            root,
            registry.clone(),
            Default::default(),
            Default::default(),
        )?;
        world.time = Some(time::Time::start(root, &registry, &world, None)?);
        let (view, _) = world.watch(CENTER)?;
        let control = world.live.control(CENTER).unwrap();
        control.post(crate::tick::Action::Pause).unwrap();
        world.call(CENTER, |_| ())?;
        world.call(CENTER, |_| ())?;
        assert!(control.is_frozen());
        let roster = Roster::default();
        world.install_mobs(root, registry, roster.entities(), settings, false)?;
        let world = Arc::new(world);
        world.bind_projectile_gateways();
        let result = test(&world, &view, &roster);
        executor.shutdown().unwrap();
        result
    }

    pub(in crate::play::world::mobs) fn summon(
        world: &World,
        view: &View,
        input: &str,
    ) -> io::Result<i32> {
        let Command::Summon { entity, pos } = CommandSet::all()
            .parse(input, [40.5, 94., 40.5], world.registry.as_deref().unwrap())
            .unwrap()
        else {
            panic!("expected summon")
        };
        world.summon_command(view, &entity, pos)
    }

    #[test]
    fn support_loss_keeps_fixed_frames_and_rolls_only_the_displayed_item() -> io::Result<()> {
        with_world(
            &tempfile::tempdir()?,
            &PlaySettings::default(),
            |world, view, _| {
                for (offset, kind, fixed, chance) in [
                    (0, "item_frame", 1, 1),
                    (1, "glow_item_frame", 1, 1),
                    (2, "item_frame", 0, 0),
                    (3, "glow_item_frame", 0, 1),
                ] {
                    summon(
                        world,
                        view,
                        &format!(
                            r#"/summon {kind} ~{offset} ~ ~ {{Facing:3b,Fixed:{fixed}b,ItemDropChance:{chance}f,Item:{{id:"diamond"}}}}"#
                        ),
                    )?;
                }
                let owner = world.clone();
                world.call(CENTER, move |chunks| {
                    let sim = owner.mobs.get().unwrap();
                    for frame in sim.frames.lock().unwrap().values_mut().flatten() {
                        frame.checks = Some(sim.hanging_tick_frequency);
                    }
                    sim.tick_frames(chunks, &owner.live, owner.ground.get().unwrap())
                })??;
                let remaining = world.item_frames(CENTER);
                assert_eq!(remaining.len(), 2);
                assert!(remaining.iter().all(|f| f.fixed() && f.item.is_some()));
                let drops = world.drops(CENTER, 0);
                let mut items = drops
                    .items
                    .values()
                    .map(|d| d.item().unwrap().id.as_str())
                    .collect::<Vec<_>>();
                items.sort_unstable();
                assert_eq!(
                    items,
                    [
                        "minecraft:diamond",
                        "minecraft:glow_item_frame",
                        "minecraft:item_frame"
                    ]
                );
                assert_eq!(
                    drops
                        .items
                        .values()
                        .find(|d| d.item().unwrap().id == "minecraft:diamond")
                        .unwrap()
                        .pos()[0],
                    43.5
                );
                Ok(())
            },
        )
    }
}
