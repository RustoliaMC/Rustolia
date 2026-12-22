use super::*;
use crate::play::world::PistonSweep;
use crate::play::world::farming::blast::BlastSource;

pub(in crate::play::world::mobs) struct Broken(Vec<Loss>);

impl Broken {
    pub(in crate::play::world::mobs) fn publish(
        self,
        sim: &Simulation,
        chunks: &mut Chunks,
        ground: &ground::Ground,
    ) {
        for mut loss in self.0 {
            if loss.publish(sim, ground) {
                loss.feedback(sim, chunks);
            }
        }
    }
}

impl Simulation {
    pub(in crate::play::world::mobs) fn projectile_crystals(
        &self,
        chunks: &Chunks,
        live: &TickWorld,
        center: ChunkPos,
    ) -> Vec<Crystal> {
        self.local_crystals(chunks)
            .into_iter()
            .filter(|c| {
                let key = c.pose.chunk();
                visible(center, key)
                    && live.owns(key)
                    && chunks.get(&key).is_some_and(|cell| {
                        self.gameplay_editable(cell) && cell.writing.strong_count() == 0
                    })
            })
            .collect()
    }

    #[allow(clippy::too_many_arguments)]
    pub(in crate::play::world::mobs) fn hit_projectile_fixture(
        &self,
        chunks: &mut Chunks,
        live: &TickWorld,
        ground: &ground::Ground,
        shot: &Thrown,
        shooter: [u8; 16],
        damage: f32,
        vehicle: Option<&Boat>,
        crystal: Option<Crystal>,
        pending: &mut Vec<([f64; 3], BlastSource<'static>)>,
    ) -> io::Result<Option<bool>> {
        let attacker = if self.players.shot_player(shot.owner, live) == Some(shooter) {
            shot.owner
        } else {
            -1
        };
        if let Some(vehicle) = vehicle {
            let burning = matches!(shot.kind, crate::thrown::Kind::Arrow(a) if a.fire > 0);
            if burning
                && vehicle.kind == Boat::TNT_CART
                && self.shot_cart(
                    chunks,
                    live,
                    vehicle.clone(),
                    shooter,
                    shot.pose.motion,
                    pending,
                )?
            {
                return Ok(Some(true));
            }
            let live_vehicle = self
                .boats
                .lock()
                .unwrap()
                .get(&vehicle.pose.chunk())
                .and_then(|group| {
                    group
                        .iter()
                        .find(|boat| boat.id == vehicle.id && boat.uuid == vehicle.uuid)
                })
                .cloned();
            let Some(vehicle) = live_vehicle else {
                return Ok(Some(false));
            };
            return self
                .hit_projectile_vehicle(chunks, live, ground, vehicle, damage, attacker, shooter)
                .map(Some);
        }
        let Some(c) = crystal else {
            return Ok(None);
        };
        if c.invulnerable
            || self.crystal_hit_events.as_ref().is_some_and(|event| {
                self.owner.upgrade().is_none_or(|owner| {
                    !event(crate::play::CrystalHitEvent {
                        entity: c.id,
                        uuid: c.uuid,
                        attacker,
                        center: c.pose.pos,
                        dimension: self.dimension,
                        showing_base: c.showing_base,
                        damage,
                        owner,
                    })
                })
            })
        {
            return Ok(Some(false));
        }
        let Some((radius, fire)) =
            self.prime_crystal(chunks, c, (attacker > 0).then_some((attacker, damage)))
        else {
            return Ok(Some(false));
        };
        if !self.remove_crystal(c.id) {
            return Ok(Some(false));
        }
        pending.push((
            c.pose.pos,
            BlastSource::Crystal {
                entity: c.id,
                uuid: c.uuid,
                showing_base: c.showing_base,
                attacker,
                radius,
                fire,
            },
        ));
        Ok(Some(true))
    }

    fn decorations_near(&self, center: ChunkPos, range: u32) -> Vec<Attached> {
        let near =
            |key: ChunkPos| center.x.abs_diff(key.x) <= range && center.z.abs_diff(key.z) <= range;
        let mut candidates = Vec::new();
        let range_blocks = i64::from(range) * 16;
        let x = i64::from(center.x) * 16;
        let first = (
            [
                i32::try_from(x - range_blocks).unwrap_or(i32::MIN),
                i32::MIN,
                i32::MIN,
            ],
            0,
        );
        let end = (
            [
                i32::try_from(x + range_blocks + 16).unwrap_or(i32::MAX),
                i32::MIN,
                i32::MIN,
            ],
            0,
        );
        {
            let frames = self.frames.lock().unwrap();
            for f in frames.range(first..end).filter_map(|(_, f)| f.as_ref()) {
                if near(f.pose().chunk()) {
                    candidates.push(Attached::Frame(f.clone()));
                }
            }
        }
        candidates.extend(
            self.paintings
                .lock()
                .unwrap()
                .nearby(center, range)
                .cloned()
                .map(Attached::Painting),
        );
        candidates.extend(
            self.cushions
                .lock()
                .unwrap()
                .nearby(center, range)
                .cloned()
                .map(Attached::Cushion),
        );
        candidates
    }

    pub(in crate::play::world::mobs) fn decoration(
        &self,
        id: i32,
        center: ChunkPos,
    ) -> Option<Attached> {
        if !(FIRST_ID..END_ID).contains(&id) {
            return None;
        }
        if let Some(p) = self.paintings.lock().unwrap().get(&id) {
            return Some(Attached::Painting(p.clone()));
        }
        if let Some(c) = self.cushions.lock().unwrap().get(&id) {
            return Some(Attached::Cushion(c.clone()));
        }
        let first = ([16 * (center.x - 2), i32::MIN, i32::MIN], 0);
        let end = ([16 * (center.x + 3), i32::MIN, i32::MIN], 0);
        self.frames
            .lock()
            .unwrap()
            .range(first..end)
            .filter_map(|(_, f)| f.as_ref())
            .find(|f| f.id == id)
            .cloned()
            .map(Attached::Frame)
    }

    pub(in crate::play::world::mobs) fn stationary_targets(
        &self,
        chunks: &Chunks,
        live: &TickWorld,
        center: ChunkPos,
    ) -> Vec<(i32, CollisionBox)> {
        let mut targets = self.stand_targets(chunks, live, center);
        for d in self.decorations_near(center, 2) {
            if d.live(self, chunks, live) {
                targets.push((d.id(), d.body()));
            }
        }
        targets
    }

    /// Projectile.preHitTarget ran first. Only projectiles which call
    /// Entity.hurt on impact reach this path (including zero damage).
    pub(in crate::play::world::mobs) fn hit_decoration(
        &self,
        chunks: &mut Chunks,
        live: &TickWorld,
        ground: &ground::Ground,
        shot: &Thrown,
        shooter: [u8; 16],
        damage: f32,
    ) -> io::Result<Option<bool>> {
        let Some(contact @ Contact::Entity(id)) = shot.hit else {
            return Ok(None);
        };
        let Some(d) = self.decoration(id, shot.pose.chunk()) else {
            return Ok(None);
        };
        if !d.live(self, chunks, live) {
            return Ok(Some(false));
        }
        let player = if self.players.shot_player(shot.owner, live) == Some(shooter) {
            shot.owner
        } else {
            -1
        };
        let mode = (player > 0)
            .then(|| self.players.state(player))
            .flatten()
            .map(|p| p.mode);
        if matches!(d, Attached::Cushion(_))
            && player > 0
            && (mode.is_none_or(|m| !m.may_build())
                || self
                    .gateway_world
                    .get()
                    .and_then(Weak::upgrade)
                    .is_some_and(|world| {
                        world
                            .spawn_protection
                            .as_ref()
                            .is_some_and(|guard| guard.applies(d.anchor(), shooter))
                    }))
        {
            return Ok(Some(false));
        }
        let filled = matches!(&d,Attached::Frame(f) if f.item.is_some());
        // The item-removal branch in ItemFrame.hurtServer precedes
        // BlockAttachedEntity's mobGriefing guard.
        if !filled && !self.clock.rules().mob_griefing && (FIRST_ID..END_ID).contains(&shot.owner) {
            return Ok(Some(false));
        }
        let displayed = if self.decoration_events.is_some() {
            let Some(mut projectile) = self.projectile_snapshot(chunks, shot, shooter, contact)
            else {
                return Ok(Some(false));
            };
            if let Some(arrow) = &mut projectile.arrow {
                arrow.damage = damage;
            }
            let Some(contents) = self.decoration_event(
                chunks,
                d.target()?,
                4,
                player,
                0,
                damage,
                Some(Box::new(projectile)),
            ) else {
                // The native hurt method consumes the projectile even when
                // the damage or break listener cancels removal.
                return Ok(Some(true));
            };
            contents
        } else {
            d.displayed()
        };
        let mut loss = d.prepare(
            self,
            chunks,
            ground,
            Cause::Projectile,
            player,
            mode == Some(GameMode::Creative),
            displayed,
        )?;
        // tick_shots holds the checkpoint guard here.
        if loss.publish(self, ground) {
            loss.feedback(self, chunks);
        }
        Ok(Some(true))
    }

    pub(in crate::play::world::mobs) fn blast_decorations(
        &self,
        chunks: &Chunks,
        live: &TickWorld,
        ground: &ground::Ground,
        gust: &Gust<'_>,
        source: BlastSource,
    ) -> io::Result<Broken> {
        let mut losses = Vec::new();
        if !self.clock.rules().mob_griefing
            && matches!(
                source,
                BlastSource::Creeper { .. } | BlastSource::Fireball { .. } | BlastSource::Pillar
            )
        {
            return Ok(Broken(losses));
        }
        let [x, _, z] = gust.center.map(|v| v.floor() as i32);
        let center = ChunkPos::new(x >> 4, z >> 4);
        if matches!(source, BlastSource::Creeper { .. })
            && chunks.get(&center).is_some_and(|c| {
                let data = c.chunk.read().unwrap();
                data.block(x, gust.center[1].floor() as i32, z)
                    .is_some_and(|state| {
                        *state.name() == "minecraft:water"
                            || state.property("waterlogged").is_some_and(|v| *v == "true")
                    })
            })
        {
            return Ok(Broken(losses));
        }
        let reach = (f64::from(gust.radius) / 8.).ceil() as u32;
        for d in self.decorations_near(center, reach.max(2)) {
            if !d.live(self, chunks, live) {
                continue;
            }
            let pos = d.pose().pos;
            let Some((damage, _)) = gust.impact(pos, pos, d.body(), 1.) else {
                continue;
            };
            if self
                .decoration_event(chunks, d.target()?, 6, -1, 0, damage, None)
                .is_some()
            {
                let contents = d.displayed();
                losses.push(d.prepare(self, chunks, ground, Cause::Blast, -1, false, contents)?);
            }
        }
        Ok(Broken(losses))
    }

    pub(in crate::play::world::mobs) fn push_decorations(
        &self,
        chunks: &Chunks,
        live: &TickWorld,
        ground: &ground::Ground,
        sweep: &PistonSweep,
    ) -> io::Result<Broken> {
        let mut losses = Vec::new();
        let [x, _, z] = sweep.pos;
        for d in self.decorations_near(ChunkPos::new(x >> 4, z >> 4), 1) {
            if !sweep.strips.iter().any(|s| s.intersects_entity(&d.body()))
                || !d.live(self, chunks, live)
            {
                continue;
            }
            if !matches!(d, Attached::Cushion(_))
                && self
                    .decoration_event(chunks, d.target()?, 7, -1, 0, 0., None)
                    .is_none()
            {
                continue;
            }
            let contents = d.displayed();
            losses.push(d.prepare(self, chunks, ground, Cause::Piston, -1, false, contents)?);
        }
        Ok(Broken(losses))
    }

    pub(in crate::play::world::mobs) fn lightning_cushions(
        &self,
        chunks: &mut Chunks,
        live: &TickWorld,
        ground: &ground::Ground,
        bounds: CollisionBox,
    ) -> io::Result<()> {
        let seats = self
            .cushions
            .lock()
            .unwrap()
            .values()
            .filter(|c| bounds.intersects_entity(&c.body()))
            .cloned()
            .collect::<Vec<_>>();
        for c in seats {
            let d = Attached::Cushion(c);
            if !d.live(self, chunks, live) {
                continue;
            }
            let mut loss = d.prepare(self, chunks, ground, Cause::Lightning, -1, false, None)?;
            {
                let _guard = self.rewards.read().unwrap();
                if !loss.publish(self, ground) {
                    continue;
                }
            }
            loss.feedback(self, chunks);
        }
        Ok(())
    }
}

impl Attached {
    fn displayed(&self) -> Option<Item> {
        if let Self::Frame(f) = self {
            f.item.clone()
        } else {
            None
        }
    }
}
