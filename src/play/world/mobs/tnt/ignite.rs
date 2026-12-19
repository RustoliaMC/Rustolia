//! TntBlock ignition. The source block and entity change hands together.
//! Fire and explosion batches instead stage entities with their block edits.
use super::*;

struct Ignition {
    pos: Pos,
    before: Arc<ChunkData>,
    entity: Primed,
}

impl Ignition {
    fn install(self, sim: &Simulation, chunks: &mut Chunks) -> io::Result<BlockState> {
        let [x, y, z] = self.pos;
        let key = cell(self.pos);
        let loaded = chunks
            .get_mut(&key)
            .ok_or_else(|| invalid("retired TNT chunk"))?;
        let old = {
            let mut data = loaded.chunk.write().unwrap();
            if !Arc::ptr_eq(&data, &self.before) || loaded.writing.strong_count() != 0 {
                return Err(invalid("TNT changed before ignition"));
            }
            drop(self.before);
            Arc::make_mut(&mut data)
                .set_block(x, y, z, BlockState::new("minecraft:air"))
                .map_err(io::Error::other)?
        };
        sim.publish_tnt(vec![self.entity]);
        sim.dirty.mark(key, loaded);
        Ok(old)
    }
}

impl Simulation {
    pub(in crate::play::world) fn dispenser_portal_handler(
        &self,
    ) -> Option<crate::play::PortalCreateEvents> {
        self.gateway_world
            .get()?
            .upgrade()?
            .portal_create_events
            .clone()
    }

    pub(in crate::play::world) fn dispensed_tnt(&self, origin: [f64; 3]) -> io::Result<Primed> {
        let mut tnt = self.new_tnt(origin.map(|v| v.floor() as i32), None, false)?;
        tnt.pose.pos = origin;
        tnt.pose.validate()?;
        Ok(tnt)
    }

    pub(in crate::play::world) fn play_tnt(&self, chunks: &Chunks, origin: [f64; 3]) {
        if let Some(id) = self
            .registry
            .id("minecraft:sound_event", "minecraft:entity.tnt.primed")
            && let Some(loaded) = chunks.get(&cell(origin.map(|v| v.floor() as i32)))
        {
            loaded
                .effects
                .sound_at(origin, id, crate::protocol::sound::BLOCKS, 1., 1., None);
        }
    }

    fn ignition(
        &self,
        chunks: &Chunks,
        pos @ [x, y, z]: Pos,
        action: TntAction,
        owner: Option<[u8; 16]>,
    ) -> io::Result<Option<Ignition>> {
        let key = cell(pos);
        let Some(loaded) = chunks.get(&key) else {
            return Ok(None);
        };
        if !self.gameplay_editable(loaded)
            || loaded.writing.strong_count() != 0
            || !self.clock.rules().tnt_explodes
            || self.owner.upgrade().is_none_or(|live| !live.owns(key))
        {
            return Ok(None);
        }
        let before = loaded.chunk.read().unwrap().clone();
        if !before.block(x, y, z).is_some_and(|b| *b.name() == ID)
            || !before.bed_space(pos)
            || self.tnt_event(&before, pos, action).is_none()
        {
            return Ok(None);
        }
        Ok(Some(Ignition {
            pos,
            before,
            entity: self.new_tnt(pos, owner, false)?,
        }))
    }

    pub(in crate::play::world) fn tnt_sound(
        &self,
        chunks: &mut Chunks,
        pos @ [x, y, z]: Pos,
        player: Option<i32>,
    ) {
        self.play_tnt(
            chunks,
            [f64::from(x) + 0.5, f64::from(y), f64::from(z) + 0.5],
        );
        if let Some(circuit) = self.circuit.upgrade()
            && let Some(power) = circuit.get()
        {
            power.game_event(
                chunks,
                pos.map(|n| f64::from(n) + 0.5),
                "minecraft:prime_fuse",
                player,
            );
        }
    }

    fn notify_tnt(
        &self,
        chunks: &mut Chunks,
        ground: &ground::Ground,
        flow: Option<&liquid::Simulation>,
        pos: Pos,
        old: &BlockState,
        player: Option<i32>,
    ) -> io::Result<()> {
        let Some(loaded) = chunks.get_mut(&cell(pos)) else {
            return Ok(());
        };
        loaded.publish(pos, old, &BlockState::new("minecraft:air"));
        self.tnt_sound(chunks, pos, player);
        if let Some(flow) = flow {
            flow.notify(chunks, ground, pos)?;
        }
        if let Some(circuit) = self.circuit.upgrade()
            && let Some(power) = circuit.get()
            && let Some(before) = self.registry.block_id(old)
        {
            power.notify(chunks, ground, pos, Some(before))?;
            power.support_loss(chunks, ground, pos, before)?;
        }
        Ok(())
    }

    pub(in crate::play::world) fn prime_tnt(
        &self,
        chunks: &mut Chunks,
        ground: &ground::Ground,
        flow: Option<&liquid::Simulation>,
        pos: Pos,
        action: TntAction,
        owner: Option<[u8; 16]>,
    ) -> io::Result<bool> {
        let Some(pending) = self.ignition(chunks, pos, action, owner)? else {
            return Ok(false);
        };
        let old = pending.install(self, chunks)?;
        self.notify_tnt(
            chunks,
            ground,
            flow,
            pos,
            &old,
            owner.and_then(|id| self.players.current_id(id)),
        )?;
        Ok(true)
    }
}

impl World {
    pub(in crate::play) fn ignite_tnt(
        &self,
        view: &View,
        pos: Pos,
        slot: &roster::Slot,
    ) -> io::Result<bool> {
        let center = view.center;
        let (player, uuid) = (slot.id, slot.profile_id);
        if !visible(center, cell(pos))
            || (self.copied() && !self.in_place_java())
            || self.ground.get().is_none()
            || !Arc::ptr_eq(&self.live, &view.window.live)
            || self.dimension() != slot.dimension()
            || self
                .spawn_protection
                .as_ref()
                .is_some_and(|p| p.applies(pos, uuid))
        {
            return Ok(false);
        }
        let live = self.live.clone();
        let mobs = self.mobs.clone();
        let flow = self.liquid.clone();
        self.ground_call(view, Some(slot), move |ground, chunks, claim| {
            let Some(sim) = mobs.get() else {
                return claim.respond(false);
            };
            if sim.players.shot_player(player, &live) != Some(uuid)
                || !matches!(
                    sim.players.block_user(player, Some(center), pos, 1.),
                    Some(GameMode::Survival | GameMode::Creative)
                )
            {
                return claim.respond(false);
            }
            let Some(pending) = sim.ignition(chunks, pos, TntAction::Player(player), Some(uuid))?
            else {
                return claim.respond(false);
            };
            let mut old = None;
            claim.commit(|| {
                old = Some(pending.install(sim, chunks)?);
                Ok(true)
            })?;
            if let Some(old) = old {
                sim.notify_tnt(chunks, ground, flow.get(), pos, &old, Some(player))?;
            }
            Ok(())
        })
    }
}

impl Simulation {
    pub(in crate::play::world::mobs) fn ignite_projectile(
        &self,
        chunks: &mut Chunks,
        ground: &ground::Ground,
        flow: Option<&liquid::Simulation>,
        shot: &crate::thrown::Thrown,
        shooter: [u8; 16],
        contact: crate::thrown::Hit,
    ) -> io::Result<Option<BlockState>> {
        use crate::thrown::{Hit, Kind};
        let Hit::Block(pos @ [x, y, z], _) = contact else {
            return Ok(None);
        };
        if !self.clock.rules().tnt_explodes
            || !(matches!(shot.kind, Kind::Arrow(a) if a.fire > 0)
                || matches!(
                    shot.kind,
                    Kind::SmallFireball { .. } | Kind::LargeFireball { .. }
                ))
        {
            return Ok(None);
        }
        let Some(world) = self.gateway_world.get().and_then(Weak::upgrade) else {
            return Ok(None);
        };
        let key = cell(pos);
        // Projectile.mayInteract differs from mayBreak. A burning arrow need
        // not be allowed to destroy a pot to light a TNT block.
        if !world.live.owns(key)
            || !world.live.owns(shot.pose.chunk())
            || (shot.owner != 0
                && if shot.mob_owned() {
                    !self.clock.rules().mob_griefing
                } else {
                    !self.projectile_player_may_interact(&world, shot, shooter, pos)
                })
        {
            return Ok(None);
        }
        let Some(loaded) = chunks
            .get(&key)
            .filter(|c| self.gameplay_editable(c) && c.writing.strong_count() == 0)
        else {
            return Ok(None);
        };
        let snapshot = loaded.chunk.read().unwrap().clone();
        let Some(old) = snapshot
            .block(x, y, z)
            .filter(|s| *s.name() == ID && snapshot.bed_space(pos))
            .cloned()
        else {
            return Ok(None);
        };
        if let Some(callback) = &self.entity_change_block_events {
            let Some(impact) = self.projectile_snapshot(chunks, shot, shooter, contact) else {
                return Ok(None);
            };
            if !callback(EntityChangeBlockEvent {
                source: crate::play::EntityChangeSource::Projectile(Box::new(impact)),
                default_cancelled: false,
                pos,
                old: old.clone(),
                new: BlockState::new("minecraft:air"),
                chunk: snapshot.clone(),
                owner: world.live.clone(),
            }) {
                return Ok(None);
            }
        }
        drop(snapshot);
        let Some(impact) = self.projectile_snapshot(chunks, shot, shooter, contact) else {
            return Ok(None);
        };
        let owner = (shot.owner != 0 && shooter != [0; 16]).then_some(shooter);
        Ok(self
            .prime_tnt(
                chunks,
                ground,
                flow,
                pos,
                TntAction::Projectile(Box::new(impact)),
                owner,
            )?
            .then_some(old))
    }
}
