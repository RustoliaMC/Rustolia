//! Portal search runs off-owner for players and mobs. The caller retains
//! the search tickets until the destination window has been attached.
use super::*;
use crate::level::BorderState;
use crate::play::world::PortalSnapshot;
use crate::portal::{self as geometry, Axis, Frame, Search};
use crate::registry::CollisionBox;
use std::collections::HashMap;

pub(in crate::play::game) struct Exit {
    pub(in crate::play::game) pose: Pose,
    pub(in crate::play::game) velocity: [f64; 3],
    _guard: PortalSnapshot,
}

impl Exit {
    pub(super) fn end(player: &Player, destination: &World) -> io::Result<Option<Self>> {
        if destination.dimension() != BuiltinDimension::End {
            return Ok(destination
                .redirected_end_spawn()?
                .map(|(guard, pos)| Self {
                    pose: Pose { pos, ..player.pose },
                    velocity: player.attack.known_movement(),
                    _guard: guard,
                }));
        }
        let Some(guard) = destination.prepare_end_spawn()? else {
            return Ok(None);
        };
        let old = player.pose.rotation;
        let (velocity, _) =
            geometry::exit_motion(player.attack.known_movement(), old, 90. - old[0]);
        Ok(Some(Self {
            pose: Pose {
                pos: [100.5, 49., 0.5],
                rotation: [90., old[1]],
                grounded: player.pose.grounded,
            },
            velocity,
            _guard: guard,
        }))
    }
}

fn source_frame(
    session: &Session<'_>,
    entry: [i32; 3],
) -> Result<Option<Frame>, geometry::Unavailable> {
    // Hold one published revision per chunk through the whole scan.
    let mut chunks = HashMap::new();
    geometry::rectangle(
        entry,
        session.world.dimension().build_range(),
        |[x, y, z]| {
            let coord = ChunkPos::new(x >> 4, z >> 4);
            chunks
                .entry(coord)
                .or_insert_with(|| session.view.chunk(coord))
                .as_ref()?
                .block(x, y, z)
                .cloned()
        },
    )
}

// Level.findFreePosition filters whole voxel shapes by WorldBorder before
// flattening them to boxes. A dynamic shape needs a live collision context.
#[cfg(test)]
fn shapes<'a>(
    registry: &'a RegistrySnapshot,
    border: BorderState,
    pos: [i32; 3],
    state: &BlockState,
) -> Option<&'a [CollisionBox]> {
    bounded_shapes(registry, border, pos, state, 29_999_984)
}

fn bounded_shapes<'a>(
    registry: &'a RegistrySnapshot,
    border: BorderState,
    [x, _, z]: [i32; 3],
    state: &BlockState,
    absolute_size: i32,
) -> Option<&'a [CollisionBox]> {
    let metadata = registry.chunk_metadata(state)?;
    if metadata.dynamic_shape {
        return None;
    }
    let inside = |center: f64, base: i32, low: f64, high: f64| {
        let limit = f64::from(absolute_size);
        let start = (center - border.size / 2.).clamp(-limit, limit);
        let end = (center + border.size / 2.).clamp(-limit, limit);
        f64::from(base) + low >= start && f64::from(base) + high - f64::from(1.0e-5f32) < end
    };
    if metadata.collision.iter().all(|b| {
        inside(border.center_x, x, b.min[0], b.max[0])
            && inside(border.center_z, z, b.min[2], b.max[2])
    }) {
        Some(&metadata.collision)
    } else {
        Some(&[])
    }
}

impl Player {
    pub(in crate::play::game) fn portal_destination(
        &self,
        session: &Session<'_>,
        destination: &World,
        entry: [i32; 3],
    ) -> io::Result<Option<Exit>> {
        let Ok(source) = source_frame(session, entry) else {
            return Ok(None);
        };
        let body = self.geometry().body([0.; 3]);
        let size = [(body.max[0] * 2.) as f32, body.max[1] as f32];
        let pose = crate::auxiliary::EntityPose {
            pos: self.pose.pos,
            motion: self.attack.known_movement(),
            rotation: self.pose.rotation,
            grounded: self.pose.grounded,
        };
        Ok(destination
            .nether_exit(
                session.registry,
                session.world.dimension(),
                source.map(|frame| (frame, frame.centered_source(pose.pos))),
                pose,
                size,
                session.world.portal_settings.scale_search,
            )?
            .map(|(pose, snapshot)| Exit {
                pose: Pose {
                    pos: pose.pos,
                    rotation: pose.rotation,
                    grounded: pose.grounded,
                },
                velocity: pose.motion,
                _guard: snapshot,
            }))
    }
}

impl World {
    pub(in crate::play) fn nether_exit(
        &self,
        registry: &RegistrySnapshot,
        from: BuiltinDimension,
        source: Option<(Frame, [f64; 3])>,
        pose: crate::auxiliary::EntityPose,
        size: [f32; 2],
        scale_search: bool,
    ) -> io::Result<Option<(crate::auxiliary::EntityPose, PortalSnapshot)>> {
        let destination = self;
        let clock = destination
            .time
            .as_ref()
            .ok_or_else(|| invalid("destination clock unavailable"))?;
        let border = destination.border_at(clock.game_time());
        let mut search = Search::new(
            from,
            destination.dimension(),
            pose.pos,
            border,
            destination.border.limit,
        );
        let settings = self.portal_settings;
        search.radius = if scale_search && self.dimension() == BuiltinDimension::Nether {
            (f64::from(settings.search_radius) / self.dimension().coordinate_scale()) as i32
        } else {
            settings.search_radius
        };
        search.ceiling = settings.ceiling(self.dimension());
        // An unsupported footprint cannot be searched partially. A partial
        // negative lookup would create duplicate portals near its edges.
        if !(0..=Search::MAX_SEARCH_RADIUS).contains(&search.radius) {
            return Ok(None);
        }
        let mut first = destination.portal_snapshot(&search)?;
        let (snapshot, frame, creation) = match first.find(&search) {
            Err(_) => return Ok(None),
            Ok(Some(frame)) => (first, frame, None),
            Ok(None) => {
                // Keep the first tickets until the second scan has coverage,
                // but drop decoded chunk snapshots before loading/generating
                // the creation footprint to avoid holding two search areas.
                // A different traveler may already have made a portal here.
                if !(0..=Search::MAX_CREATE_RADIUS).contains(&settings.create_radius) {
                    return Ok(None);
                }
                first.release_data();
                let ready = destination.portal_creation_snapshot(&search)?;
                drop(first);
                match ready.find(&search) {
                    Err(_) => return Ok(None),
                    Ok(Some(frame)) => (ready, frame, None),
                    Ok(None) => {
                        let Some(fluids) = destination.portal_fluids() else {
                            return Ok(None);
                        };
                        let axis = source.map_or(Axis::X, |(f, _)| f.axis);
                        match search.create(axis, settings.create_radius, registry, fluids, |c| {
                            ready.chunk(c)
                        }) {
                            Err(_) => return Ok(None),
                            Ok(Some(plan)) => (ready, plan.frame, Some(plan)),
                            // A complete, unsuccessful creation search has
                            // its own absolute fallback transition in Entity.
                            Ok(None) => {
                                let pos = search.target.map(|n| f64::from(n) + 0.5);
                                return Ok(allowed(pos).then_some((
                                    crate::auxiliary::EntityPose {
                                        pos,
                                        motion: [0.; 3],
                                        rotation: [90., 0.],
                                        grounded: pose.grounded,
                                    },
                                    ready,
                                )));
                            }
                        }
                    }
                }
            }
        };
        let bounds = destination.dimension().build_range();
        // Use the proposed frame for clearance, so missing or unsupported
        // collision data can defer a transfer before any blocks are changed.
        let entry_pos = source.map_or(pose.pos, |(_, pos)| pos);
        let result = frame.landing(
            source.map(|(frame, _)| frame),
            entry_pos,
            size,
            |pos @ [x, y, z]| {
                if !bounds.contains(&y) {
                    return Some(&[][..]);
                }
                let state = creation
                    .as_ref()
                    .and_then(|plan| plan.edits.iter().rev().find(|edit| edit.pos == pos))
                    .map(|edit| &edit.state)
                    .or_else(|| {
                        snapshot
                            .chunk(ChunkPos::new(x >> 4, z >> 4))?
                            .block(x, y, z)
                    })?;
                bounded_shapes(registry, border, pos, state, destination.border.limit)
            },
        );
        let Ok((pos, yaw)) = result else {
            return Ok(None);
        };
        if !allowed(pos) {
            return Ok(None);
        }
        let (velocity, rotation) = geometry::exit_motion(pose.motion, pose.rotation, yaw);
        if let Some(plan) = creation
            && !destination.publish_portal(&snapshot, &plan)?
        {
            return Ok(None);
        }
        Ok(Some((
            crate::auxiliary::EntityPose {
                pos,
                motion: velocity,
                rotation,
                grounded: pose.grounded,
            },
            snapshot,
        )))
    }
}

#[test]
#[ignore = "requires the vanilla registry snapshot"]
fn portal_collision_rejects_dynamic_shapes_and_filters_by_border() -> io::Result<()> {
    let registry = RegistrySnapshot::load(crate::registry::VANILLA_SNAPSHOT)?;
    let border = BorderState {
        size: 16.,
        ..crate::level::WorldBorder::default().at(0)
    };
    let stone = BlockState::new("minecraft:stone");
    let at = |x| shapes(&registry, border, [x, 64, 0], &stone);
    assert_eq!(at(-8).unwrap().len(), 1);
    assert_eq!(at(7).unwrap().len(), 1);
    assert_eq!(at(8), Some(&[][..]));
    assert_eq!(at(-9), Some(&[][..]));
    for name in ["minecraft:moving_piston", "minecraft:powder_snow"] {
        assert!(shapes(&registry, border, [0, 64, 0], &BlockState::new(name)).is_none());
    }
    Ok(())
}
