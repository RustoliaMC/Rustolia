//! Block callbacks run without world locks. A mob uses the terrain held
//! throughout its tick. Item contacts read the region after block ticks.
use super::*;
use crate::experience::Orb;
use crate::play::PortalActor;
use crate::thrown::{Hit, Kind as ProjectileKind, Thrown};
use std::borrow::Cow;

enum Columns<'a> {
    Mobs(&'a Terrain, &'a Chunks),
    Loaded(&'a Chunks),
}

#[test]
fn tracked_mobs_obey_the_non_player_nether_portal_setting() -> io::Result<()> {
    for blocked in [false, true] {
        let dir = tempfile::tempdir()?;
        let settings = PlaySettings {
            blacklist_non_player_entities_from_entering_nether_portals: blocked,
            ..Default::default()
        };
        let (world, executor, _, _) = farming::dispense::tests::world(dir.path(), settings)?;
        let (_view, _) = world.watch(CENTER)?;
        let mobs = world.mobs.clone();
        world.call(CENTER, move |chunks| -> io::Result<()> {
            let sim = mobs.get().unwrap();
            let pos = [40.5, 75., 40.5];
            let pose = EntityPose {
                pos,
                ..Default::default()
            };
            let mut chunk = (**chunks[&CENTER].chunk.read().unwrap()).clone();
            chunk
                .set_block(
                    40,
                    75,
                    40,
                    BlockState::new("minecraft:nether_portal").with_property("axis", "x"),
                )
                .map_err(io::Error::other)?;
            let terrain = [(CENTER, Arc::new(chunk))].into_iter().collect();
            let columns = Columns::Mobs(&terrain, chunks);
            let mut raider = Mob::new(1, Kind::Pillager, pose, false)?;
            raider.brain.raid = Some(crate::mobs::RaidMember {
                id: 1,
                wave: 1,
                leader: false,
            });
            let mut trial = Mob::new(2, Kind::Zombie, pose, true)?;
            trial.from_spawner = true;
            trial.trial_spawned = true;
            for mob in [&raider, &trial] {
                assert_eq!(
                    sim.portal_entry(Actor::Mob(mob), pos, &columns).is_some(),
                    !blocked,
                );
            }
            Ok(())
        })??;
        executor.shutdown().unwrap();
    }
    Ok(())
}

impl Columns<'_> {
    fn get(&self, key: ChunkPos) -> Option<Cow<'_, Arc<ChunkData>>> {
        match self {
            Self::Mobs(terrain, _) => terrain.get(&key).map(Cow::Borrowed),
            Self::Loaded(chunks) => {
                let cell = chunks.get(&key)?;
                (cell.editable && !cell.copied)
                    .then(|| Cow::Owned(cell.chunk.read().unwrap().clone()))
            }
        }
    }

    fn gateway(&self, pos: [i32; 3]) -> Option<(&Loaded, gateway::Gateway)> {
        let chunks = match self {
            Self::Mobs(_, chunks) | Self::Loaded(chunks) => *chunks,
        };
        let cell = chunks.get(&ChunkPos::new(pos[0] >> 4, pos[2] >> 4))?;
        if cell.copied || !cell.editable {
            return None;
        }
        let data = cell.chunk.read().unwrap();
        Some((cell, cell.open_gateway(&data, pos)?))
    }
}

#[derive(Clone, Copy)]
pub(super) enum Actor<'a> {
    Mob(&'a Mob),
    Item(&'a GroundItem),
    Orb(&'a Orb),
    Object(objects::Subject<'a>),
    Projectile(&'a Thrown, [u8; 16], &'a Chunks, &'a [[i32; 3]]),
}
impl Actor<'_> {
    fn pose(self) -> EntityPose {
        match self {
            Self::Mob(mob) => mob.pose,
            Self::Item(item) => item.tracking_pose().pose,
            Self::Orb(orb) => orb.tracking_pose().pose,
            Self::Projectile(shot, ..) => shot.pose,
            Self::Object(obj) => obj.identity().2,
        }
    }
    fn id(self) -> i32 {
        match self {
            Self::Mob(mob) => mob.id,
            Self::Item(item) => item.id(),
            Self::Orb(orb) => orb.id(),
            Self::Projectile(shot, ..) => shot.id,
            Self::Object(obj) => obj.identity().0,
        }
    }
    fn uuid(self) -> [u8; 16] {
        match self {
            Self::Mob(mob) => mob.uuid,
            Self::Item(item) => item.uuid(),
            Self::Orb(orb) => orb.uuid(),
            Self::Projectile(shot, ..) => shot.uuid,
            Self::Object(obj) => obj.identity().1,
        }
    }
}

impl Simulation {
    pub(in crate::play::world::mobs) fn portal_contact(
        &self,
        mob: &mut Mob,
        source: &Mob,
        terrain: &Terrain,
        chunks: &Chunks,
    ) -> Option<Departure> {
        if mob.creaking_home.is_some() {
            return None;
        }
        let mut cooldown = mob.portal_cooldown;
        // AI teleports do not sweep their intervening terrain.
        let from = if mob.brain.enderman.teleports != source.brain.enderman.teleports
            || mob.wolf.teleports != source.wolf.teleports
            || mob.kind == Kind::Shulker
        {
            mob.pose.pos
        } else {
            source.pose.pos
        };
        let result = self.contact(
            Actor::Mob(mob),
            from,
            &mut cooldown,
            Columns::Mobs(terrain, chunks),
        );
        mob.portal_cooldown = cooldown;
        result
    }

    pub(in crate::play::world) fn item_portal(
        &self,
        item: &mut GroundItem,
        from: [f64; 3],
        chunks: &Chunks,
    ) -> Option<Departure> {
        let mut cooldown = item.portal_cooldown;
        let result = self.contact(
            Actor::Item(item),
            from,
            &mut cooldown,
            Columns::Loaded(chunks),
        );
        item.portal_cooldown = cooldown;
        result
    }

    pub(in crate::play::world) fn orb_portal(
        &self,
        orb: &mut Orb,
        from: [f64; 3],
        chunks: &Chunks,
    ) -> Option<Departure> {
        let mut cooldown = orb.portal_cooldown;
        let result = self.contact(
            Actor::Orb(orb),
            from,
            &mut cooldown,
            Columns::Loaded(chunks),
        );
        orb.portal_cooldown = cooldown;
        result
    }

    pub(in crate::play::world::mobs) fn object_portal<T: objects::Traveler>(
        &self,
        object: &mut T,
        from: [f64; 3],
        chunks: &Chunks,
    ) -> Option<Departure> {
        let mut cooldown = *object.cooldown();
        let actor = Actor::Object(object.subject());
        let result = self.contact(actor, from, &mut cooldown, Columns::Loaded(chunks));
        *object.cooldown() = cooldown;
        result
    }

    pub(in crate::play::world::mobs) fn shot_portal(
        &self,
        shot: &mut Thrown,
        shooter: [u8; 16],
        chunks: &Chunks,
        crossed: &[[i32; 3]],
    ) -> Option<Departure> {
        if crossed.is_empty() {
            shot.portal_cooldown = shot.portal_cooldown.saturating_sub(1);
            return None;
        }
        let mut cooldown = i32::from(shot.portal_cooldown);
        let actor = Actor::Projectile(shot, shooter, chunks, crossed);
        let result = self.contact(actor, shot.pose.pos, &mut cooldown, Columns::Loaded(chunks));
        shot.portal_cooldown = cooldown as u16;
        result
    }

    pub(super) fn portal_event(
        &self,
        actor: Actor<'_>,
        entry: Entry,
        action: MobPortalAction,
        chunk: &Arc<ChunkData>,
    ) -> Option<MobPortalDecision> {
        let Some(callback) = &self.portals.events else {
            // A native gateway-only listener predates the general entity
            // hook. Its first call combines inside and enter in one reply.
            if let (Some(callback), Some(hop), Actor::Projectile(shot, shooter, chunks, _)) =
                (&self.gateway_events, entry.gateway, actor)
                && matches!(action, MobPortalAction::Inside | MobPortalAction::Transfer)
            {
                let owner = self.owner.upgrade()?;
                if !owner.owns(chunk.pos()) || !owner.owns(shot.pose.chunk()) {
                    return None;
                }
                let transfer = matches!(action, MobPortalAction::Transfer);
                let can_enter = transfer
                    || !self.reload.get(self.block_gateways, |s| {
                        s.blacklist_non_player_entities_from_entering_gateway_portals
                    }) && Columns::Loaded(chunks).gateway(entry.pos).is_some();
                let pos = callback(GatewayEvent {
                    impact: self.projectile_snapshot(
                        chunks,
                        shot,
                        shooter,
                        Hit::Block(entry.pos, 1),
                    )?,
                    pos: entry.pos,
                    destination: transfer.then_some(hop.target.pos),
                    can_enter,
                })?;
                return Some(MobPortalDecision {
                    to: entry.to,
                    destination: transfer.then_some(PlayerLocation { pos, ..hop.target }),
                });
            }
            return Some(MobPortalDecision {
                to: entry.to,
                destination: None,
            });
        };
        let owner = self.owner.upgrade()?;
        if !owner.owns(chunk.pos()) || !owner.owns(actor.pose().chunk()) {
            return None;
        }
        callback(MobPortalEvent {
            action,
            id: actor.id(),
            uuid: actor.uuid(),
            kind: match actor {
                Actor::Mob(mob) => mob.kind.id(),
                Actor::Item(_) => "minecraft:item",
                Actor::Orb(_) => "minecraft:experience_orb",
                Actor::Projectile(shot, ..) => shot.kind.id(),
                Actor::Object(subject) => subject.kind(),
            },
            pose: actor.pose(),
            health: match actor {
                Actor::Mob(mob) => mob.health,
                Actor::Item(item) => item.health.into(),
                Actor::Orb(orb) => orb.health.into(),
                Actor::Object(objects::Subject::Stand(stand)) => stand.health,
                Actor::Projectile(..) | Actor::Object(..) => 1.,
            },
            actor: match actor {
                Actor::Mob(_) => PortalActor::Mob,
                Actor::Object(subject) => subject.actor(),
                Actor::Item(item) => PortalActor::Item(Box::new(item.clone())),
                Actor::Orb(orb) => PortalActor::Orb(Box::new(orb.clone())),
                Actor::Projectile(shot, shooter, _, _)
                    if shot.kind == ProjectileKind::DragonFireball =>
                {
                    PortalActor::DragonFireball {
                        shooter,
                        ticks: shot.ticks,
                        left_owner: shot.left_owner,
                    }
                }
                Actor::Projectile(shot, shooter, chunks, _) => {
                    let impact =
                        self.projectile_snapshot(chunks, shot, shooter, Hit::Block(entry.pos, 1))?;
                    if !impact.chunks.contains_key(&shot.pose.chunk()) {
                        return None;
                    }
                    PortalActor::Projectile(Box::new(impact))
                }
            },
            origin: entry.origin,
            gateway: entry.gateway.map(|g| g.target),
            end: entry.end,
            from: entry.from,
            to: entry.to,
            pos: entry.pos,
            chunk: chunk.clone(),
            owner,
        })
    }

    fn portal_entry(
        &self,
        actor: Actor<'_>,
        from: [f64; 3],
        terrain: &Columns<'_>,
    ) -> Option<(Entry, Arc<ChunkData>)> {
        let body = match actor {
            Actor::Mob(mob) => mob.body(mob.pose.pos),
            Actor::Item(item) => item.bounds(),
            Actor::Orb(orb) => orb.bounds(),
            Actor::Projectile(shot, ..) => shot.body(),
            Actor::Object(subject) => subject.bounds(),
        };
        let pos = actor.pose().pos;
        // ShulkerBullet advances in a single diagonal segment. Living
        // movement and gravity are resolved one axis at a time.
        let diagonal = matches!(actor, Actor::Object(objects::Subject::Bullet(_)))
            && from != pos
            && (0..3).all(|i| (from[i] - pos[i]).abs() <= 16.);
        let mut contact: Option<(Entry, Arc<ChunkData>)> = None;
        let mut visited = Vec::new();
        let mut visit = |[x, y, z]: [i32; 3], touches_end: bool| {
            let Some(chunk) = terrain.get(ChunkPos::new(x >> 4, z >> 4)) else {
                return;
            };
            let Some(state) = chunk.block(x, y, z) else {
                return;
            };
            let gateway = *state.name() == "minecraft:end_gateway";
            let (end, blocked, target) = if gateway {
                let blocked = self.reload.get(self.block_gateways, |s| {
                    s.blacklist_non_player_entities_from_entering_gateway_portals
                });
                (false, blocked, self.dimension)
            } else if *state.name() == "minecraft:nether_portal" {
                let blocked = self.reload.get(self.portals.block_nether, |s| {
                    s.blacklist_non_player_entities_from_entering_nether_portals
                });
                (false, blocked, Dimension::Nether)
            } else if *state.name() == "minecraft:end_portal" && touches_end {
                let blocked = self.reload.get(self.portals.block_end, |s| {
                    s.blacklist_non_player_entities_from_entering_end_portals
                });
                (true, blocked, Dimension::End)
            } else {
                return;
            };
            if visited.contains(&[x, y, z]) {
                return;
            }
            visited.push([x, y, z]);
            let mut entry = Entry {
                pos: [x, y, z],
                end,
                from: self.dimension,
                to: if !gateway && self.dimension == target {
                    Dimension::Overworld
                } else {
                    target
                },
                origin: PlayerLocation {
                    pos,
                    rotation: actor.pose().rotation,
                },
                gateway: gateway.then(|| GatewayHop {
                    target: PlayerLocation {
                        pos: [x, y, z].map(|v| f64::from(v) + 0.5),
                        rotation: match actor {
                            Actor::Projectile(shot, ..) if shot.kind == ProjectileKind::Pearl => {
                                [0.; 2]
                            }
                            _ => actor.pose().rotation,
                        },
                    },
                    exact: false,
                    linked: false,
                }),
            };
            if self
                .portal_event(actor, entry, MobPortalAction::Inside, &chunk)
                .is_none()
                || blocked
                || !match actor {
                    Actor::Mob(mob) => {
                        mob.brain.mob_mount.is_none()
                            && transferable(mob)
                            && [mob.brain.rider.upgrade(), mob.camel.rear.upgrade()]
                                .into_iter()
                                .flatten()
                                .all(|seat| {
                                    self.owner.upgrade().is_some_and(|live| {
                                        self.players.shot_player(seat.player, &live)
                                            == Some(seat.uuid)
                                    })
                                })
                    }
                    Actor::Item(item) => !item.is_removed(),
                    Actor::Orb(orb) => !orb.is_removed(),
                    Actor::Projectile(..) => true,
                    Actor::Object(subject @ objects::Subject::Vehicle(boat)) => {
                        subject.allowed()
                            && boat.driver_seats().all(|seat| {
                                self.owner.upgrade().is_some_and(|live| {
                                    self.players.shot_player(seat.player, &live) == Some(seat.uuid)
                                })
                            })
                    }
                    Actor::Object(subject) => subject.allowed(),
                }
            {
                return;
            }
            let available = if gateway {
                let Some(available) = terrain.gateway(entry.pos) else {
                    return;
                };
                Some(available)
            } else {
                None
            };
            if self
                .portal_event(actor, entry, MobPortalAction::Enter, &chunk)
                .is_none()
            {
                return;
            }
            if let Some((cell, gate)) = available {
                cell.enter_gateway(entry.pos, &self.dirty);
                if let Some((exit, exact)) = gate.exit
                    && let Some(hop) = &mut entry.gateway
                {
                    hop.target.pos = exit.map(|v| f64::from(v) + 0.5);
                    hop.exact = exact;
                    hop.linked = true;
                }
            }
            if contact
                .as_ref()
                .is_none_or(|(first, _)| first.end != end || first.gateway.is_some() != gateway)
            {
                contact = Some((entry, chunk.into_owned()));
            }
        };
        // Thrown bodies can pass through the entire portal between ticks.
        // The projectile solver already clipped these cells to the exact
        // inside shape, including the End portal's partial height.
        if let Actor::Projectile(_, _, _, crossed) = actor {
            for &pos in crossed {
                visit(pos, true);
            }
        } else if diagonal {
            geometry::visit_segment(from, pos, body, visit);
        } else {
            geometry::visit_movement(from, pos, body, visit);
        }
        contact
    }

    fn contact(
        &self,
        actor: Actor<'_>,
        from: [f64; 3],
        cooldown: &mut i32,
        terrain: Columns<'_>,
    ) -> Option<Departure> {
        let contact = self.portal_entry(actor, from, &terrain);
        // Entity.getDimensionChangingDelay delegates to its first player
        // passenger. The rider's own contact never transfers it separately.
        let delay = match actor {
            Actor::Mob(mob) if mob.passenger().is_some() => 10,
            Actor::Object(objects::Subject::Vehicle(boat))
                if boat.driver_seats().next().is_some() =>
            {
                10
            }
            _ => i32::from(DELAY),
        };
        // setAsInsidePortal refreshes a positive cooldown. handlePortal
        // then decrements it before processing the zero-delay mob entry.
        if *cooldown > 0 {
            if contact.is_some() {
                *cooldown = delay;
            }
            *cooldown -= 1;
            return None;
        }
        let (mut entry, chunk) = contact?;
        // The final fuse tick still processes entityInside and gateway
        // activation, but removes the actor before handlePortal.
        if let Actor::Object(objects::Subject::Tnt(tnt)) = actor
            && tnt.fuse <= 1
        {
            return None;
        }
        // AbstractArrow.stepMoveAndHit handles the portal before the
        // impact. Other terminal hits remove the projectile first.
        if let Actor::Projectile(shot, ..) = actor
            && shot.hit.is_some()
            && !matches!(shot.kind, ProjectileKind::Arrow(_))
        {
            return None;
        }
        *cooldown = delay;
        let queue = self.portals.queue.get()?;
        let world = self.gateway_world.get()?.upgrade()?;
        let origin = actor.pose().chunk();
        if terrain.get(origin).is_none() || !world.live.owns(origin) {
            return None;
        }
        if let Some(hop) = entry.gateway {
            if !world.live.owns(chunk.pos()) {
                return None;
            }
            if !hop.linked {
                // Linking is asynchronous. The actor stays here this tick.
                let pos = entry.pos;
                if self.dimension == Dimension::End
                    && let Err(err) = world.gateway_job(pos, move |world| world.link_gateway(pos))
                {
                    eprintln!("Gateway search failed to start: {err}");
                }
                return None;
            }
            if !game::allowed(hop.target.pos) {
                return None;
            }
        }
        let gateway = entry.gateway.is_some();
        let permitted = |to| {
            queue.mounted(to)
                && (gateway
                    || to != Dimension::Nether
                    || self.clock.rules().allow_entering_nether_using_portals)
        };
        if !permitted(entry.to) {
            return None;
        }
        let decision = self.portal_event(actor, entry, MobPortalAction::Transfer, &chunk)?;
        entry.to = decision.to;
        if let (Some(hop), Some(target)) = (&mut entry.gateway, decision.destination) {
            if !game::allowed(target.pos) || !target.rotation.into_iter().all(f32::is_finite) {
                return None;
            }
            hop.target = target;
        }
        if !permitted(entry.to) {
            return None;
        }
        let frame = if entry.end || gateway {
            None
        } else {
            geometry::rectangle(entry.pos, self.dimension.build_range(), |[x, y, z]| {
                terrain
                    .get(ChunkPos::new(x >> 4, z >> 4))?
                    .block(x, y, z)
                    .cloned()
            })
            .ok()?
            .map(|frame| {
                let pos = actor.pose().pos;
                let entry_pos = match actor {
                    Actor::Mob(_)
                    | Actor::Object(objects::Subject::Stand(_) | objects::Subject::Vehicle(_)) => {
                        frame.centered_source(pos)
                    }
                    _ => pos,
                };
                (frame, entry_pos)
            })
        };
        Some(Departure {
            hold: Hold::acquire(&world, origin)?,
            id: actor.id(),
            uuid: actor.uuid(),
            riders: match actor {
                Actor::Mob(mob) => mob_seats(mob),
                _ => [None; 2],
            },
            pos: actor.pose().pos,
            entry,
            scale_search: self.portals.settings.scale_search,
            frame,
            source_world: Arc::downgrade(&world),
        })
    }
}
