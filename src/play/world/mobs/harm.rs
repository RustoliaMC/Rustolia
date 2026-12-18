//! Re-resolve the UUID inside its owning region. Target positions are only
//! routing hints and never authorize writes to a moved or replacement actor.
use super::*;
use crate::armor::tags;
use crate::commands::data::{Candidate, Selector};
use crate::play::game::command::mailbox::harm::Hit as CommandHit;

impl World {
    pub(in crate::play) fn other_candidates(
        &self,
        selector: &Selector,
        origin: [f64; 3],
        output: &mut Vec<Candidate>,
    ) {
        let Some(sim) = self.mobs.get() else { return };
        let mut consider =
            |pos, id, uuid, kind| selector.consider(output, origin, pos, id, uuid, kind, None);
        if let Some(d) = self.dragon().filter(|d| d.health > 0.) {
            consider(d.pose.pos, d.id, d.uuid, "minecraft:ender_dragon");
        }
        for frame in sim.frames.lock().unwrap().values().flatten() {
            consider(frame.pose().pos, frame.id, frame.uuid, frame.kind());
        }
        for p in sim.paintings.lock().unwrap().values() {
            consider(p.pose.pos, p.id, p.uuid, "minecraft:painting");
        }
        for c in sim.cushions.lock().unwrap().values() {
            consider(c.pose.pos, c.id, c.uuid, "minecraft:cushion");
        }
        for c in sim.all_crystals() {
            consider(c.pose.pos, c.id, c.uuid, "minecraft:end_crystal");
        }
        for t in sim.tnt.lock().unwrap().values().flatten() {
            consider(t.pose.pos, t.id, t.uuid, "minecraft:tnt");
        }
        for b in sim.bullets.lock().unwrap().values().flatten() {
            consider(b.pose.pos, b.id, b.uuid, "minecraft:shulker_bullet");
        }
        for f in sim.fangs.lock().unwrap().iter() {
            consider(f.pose.pos, f.id, f.uuid, "minecraft:evoker_fangs");
        }
        for group in sim.falls.lock().unwrap().values() {
            for f in group.iter() {
                consider(f.pose.pos, f.id, f.uuid, "minecraft:falling_block");
            }
        }
        for group in sim.clouds.lock().unwrap().values() {
            for c in group.iter() {
                consider(c.pos, c.id, c.uuid, "minecraft:area_effect_cloud");
            }
        }
    }

    pub(in crate::play) fn harm_entity(
        &self,
        target: Candidate,
        source: Arc<CommandHit>,
    ) -> io::Result<Option<bool>> {
        if self.copied() && !self.in_place_java() {
            return Err(invalid("Cannot modify copied entity data"));
        }
        if target.kind == "minecraft:ender_dragon" {
            return self.command_dragon(target, source);
        }
        let key = EntityPose {
            pos: target.pos,
            ..Default::default()
        }
        .chunk();
        let live = self.live.clone();
        let simulation = self.mobs.clone();
        let ground = self.ground.clone();
        let flow = self.liquid.clone();
        self.call(key, move |chunks| {
            let Some(sim) = simulation.get() else {
                return Ok(None);
            };
            if !live.owns(key)
                || !live
                    .chunk_state(key)
                    .is_some_and(|s| s.status == FullChunkStatus::EntityTicking)
                || !chunks
                    .get(&key)
                    .is_some_and(|c| sim.gameplay_editable(c) && c.writing.strong_count() == 0)
            {
                return Ok(None);
            }
            let ground = ground.get();
            let mob = sim
                .state
                .lock()
                .unwrap()
                .by_chunk
                .get(&key)
                .and_then(|list| {
                    list.iter()
                        .enumerate()
                        .find(|(_, m)| m.id == target.id && m.uuid == target.uuid && m.health > 0.)
                        .map(|(i, m)| (i, m.clone()))
                });
            if let Some((index, mut mob)) = mob {
                let sequence = mob.damage_sequence;
                let attacker = source.cause.as_ref().map(|t| t.actor.id);
                if !mob.command_damage(source.amount, source.kind, source.origin(), attacker) {
                    return Ok(Some(false));
                }
                let player = source.cause_player().map(|t| t.actor.uuid);
                sim.commit_impacts(
                    chunks,
                    ground,
                    player,
                    vec![Impact {
                        pos: key,
                        index,
                        mob,
                        sequence,
                    }],
                )?;
                return Ok(Some(true));
            }
            match target.kind {
                "minecraft:item" | "minecraft:experience_orb" => {
                    return Ok(ground.and_then(|g| {
                        g.command_hurt(chunks, sim, key, target, source.kind, source.amount)
                    }));
                }
                "minecraft:painting"
                | "minecraft:item_frame"
                | "minecraft:glow_item_frame"
                | "minecraft:cushion" => {
                    return sim.command_decoration(chunks, ground, key, target, &source);
                }
                armor_stands::ID => return sim.command_stand(chunks, ground, key, target, &source),
                "minecraft:end_crystal" => {
                    let Some(c) = sim.all_crystals().into_iter().find(|c| {
                        c.pose.chunk() == key && c.id == target.id && c.uuid == target.uuid
                    }) else {
                        return Ok(None);
                    };
                    let player = source.cause_player().map(|t| t.actor.id);
                    if !source.kill
                        && ((c.invulnerable && !tags::bypasses_invulnerability(source.kind))
                            || source
                                .cause
                                .as_ref()
                                .is_some_and(|t| t.actor.kind == "minecraft:ender_dragon"))
                    {
                        return Ok(Some(false));
                    }
                    if let Some(attacker) = player
                        && let Some(event) = &sim.crystal_hit_events
                        && !event(crate::play::events::CrystalHitEvent {
                            entity: c.id,
                            uuid: c.uuid,
                            attacker,
                            center: c.pose.pos,
                            dimension: sim.dimension,
                            showing_base: c.showing_base,
                            damage: source.amount,
                            owner: live.clone(),
                        })
                    {
                        return Ok(Some(false));
                    }
                    let prime = if source.kill || tags::is_explosion(source.kind) {
                        None
                    } else {
                        if ground.is_none()
                            || !(-1..=1).all(|dx| {
                                (-1..=1).all(|dz| {
                                    let k = ChunkPos::new(key.x + dx, key.z + dz);
                                    live.owns(k)
                                        && chunks.get(&k).is_some_and(|v| {
                                            sim.gameplay_editable(v)
                                                && v.writing.strong_count() == 0
                                        })
                                })
                            })
                        {
                            return Ok(Some(false));
                        }
                        let Some(prime) =
                            sim.prime_crystal(chunks, c, player.map(|id| (id, source.amount)))
                        else {
                            return Ok(Some(false));
                        };
                        Some(prime)
                    };
                    if !sim.remove_crystal(c.id) {
                        return Ok(None);
                    }
                    let attacker = player.unwrap_or(-1);
                    let result = if let (Some(prime), Some(ground)) = (prime, ground) {
                        farming::blast::crystal(
                            sim,
                            chunks,
                            ground,
                            flow.get(),
                            c.pose.pos,
                            &c,
                            attacker,
                            prime,
                        )
                    } else {
                        Ok(())
                    };
                    sim.dragon_crystal_destroyed(c.id, attacker);
                    result?;
                    return Ok(Some(true));
                }
                _ => {}
            }
            if let Some(result) = sim.command_vehicle(chunks, ground, key, target, &source)? {
                return Ok(Some(result));
            }
            Ok(sim.command_transient(key, target, source.kill))
        })?
    }
}

impl Simulation {
    fn command_transient(&self, key: ChunkPos, target: Candidate, kill: bool) -> Option<bool> {
        let same = |id, uuid| id == target.id && uuid == target.uuid;
        macro_rules! remove {
            ($list:expr, $actor:ident, $test:expr, $allowed:expr) => {{
                let list = $list;
                let index = list.iter().position(|$actor| $test)?;
                if !$allowed {
                    return Some(false);
                }
                list.remove(index);
                Some(true)
            }};
        }
        match target.kind {
            "minecraft:tnt" => {
                let mut groups = self.tnt.lock().unwrap();
                remove!(groups.get_mut(&key)?, a, same(a.id, a.uuid), kill)
            }
            "minecraft:shulker_bullet" => {
                let mut groups = self.bullets.lock().unwrap();
                remove!(groups.get_mut(&key)?, a, same(a.id, a.uuid), true)
            }
            "minecraft:evoker_fangs" => {
                let mut list = self.fangs.lock().unwrap();
                remove!(
                    &mut *list,
                    a,
                    a.pose.chunk() == key && same(a.id, a.uuid),
                    kill
                )
            }
            "minecraft:falling_block" => {
                let mut groups = self.falls.lock().unwrap();
                remove!(
                    Arc::make_mut(groups.get_mut(&key)?),
                    a,
                    same(a.id, a.uuid),
                    kill
                )
            }
            "minecraft:area_effect_cloud" => {
                let mut groups = self.clouds.lock().unwrap();
                remove!(
                    Arc::make_mut(groups.get_mut(&key)?),
                    a,
                    same(a.id, a.uuid),
                    kill
                )
            }
            _ => {
                let mut groups = self.shots.lock().unwrap();
                remove!(
                    Arc::make_mut(groups.get_mut(&key)?),
                    a,
                    same(a.shot.id, a.shot.uuid),
                    kill
                )
            }
        }
    }
}
