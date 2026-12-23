//! Overworld respawns and LivingEntity.stopSleeping share AbstractBedBlock's
//! search order. Only waking falls back to the space above a blocked bed.
//! Only inspect the caller's snapshots. Unknown cells are not empty space.
use super::Pose;
use crate::chunk::{Bed, BlockState};
use crate::chunk_wire::ChunkIds;
use crate::level::BuiltinDimension;
use crate::physics::sin_cos_degrees;
use crate::player_data::RespawnConfig;
use crate::registry::{BlockMetadata, CollisionBox, RegistrySnapshot};
use std::collections::HashMap;

type Pos = [i32; 3];
type BorderEdges = [[f64; 2]; 2];

#[derive(Clone, Copy)]
struct Cell<'a> {
    state: &'a crate::registry::BlockState,
    meta: &'a BlockMetadata,
}

impl Cell<'_> {
    fn name(&self) -> &str {
        &self.state.name
    }

    fn property(&self, name: &str) -> Option<&str> {
        self.state.pairs().find(|(k, _)| *k == name).map(|(_, v)| v)
    }

    // Block.isPossibleToRespawnInThis uses legacy solidity, not collision
    // or waterlogging. Against the pinned solid_states export the motion
    // tag differs only for cobweb, bamboo sapling and signs. SignBlock,
    // AbstractBannerBlock and BasePressurePlateBlock override this check.
    fn forced_free(&self) -> bool {
        let name = self.name();
        name.ends_with("_sign")
            || name.ends_with("_banner")
            || name.ends_with("_pressure_plate")
            || (!self.meta.blocks_motion
                && !matches!(
                    name,
                    "minecraft:cobweb"
                        | "minecraft:bamboo_sapling"
                        | "minecraft:water"
                        | "minecraft:lava"
                        | "minecraft:bubble_column"
                ))
    }

    fn dangerous(&self) -> bool {
        match self.name() {
            "minecraft:campfire" | "minecraft:soul_campfire" => {
                self.property("lit") == Some("true")
            }
            "minecraft:fire"
            | "minecraft:soul_fire"
            | "minecraft:lava"
            | "minecraft:magma_block"
            | "minecraft:lava_cauldron"
            | "minecraft:wither_rose"
            | "minecraft:sweet_berry_bush"
            | "minecraft:cactus"
            | "minecraft:powder_snow" => true,
            _ => false,
        }
    }

    fn invalid_inside(&self) -> bool {
        matches!(
            self.name(),
            "minecraft:end_portal" | "minecraft:end_gateway"
        )
    }

    // DismountHelper.nonClimbableShape ignores climbables and open
    // trapdoors for the floor, but they still participate in collisions.
    fn floor(&self) -> Option<f64> {
        let name = self.name();
        if matches!(
            name,
            "minecraft:ladder"
                | "minecraft:vine"
                | "minecraft:scaffolding"
                | "minecraft:weeping_vines"
                | "minecraft:weeping_vines_plant"
                | "minecraft:twisting_vines"
                | "minecraft:twisting_vines_plant"
                | "minecraft:cave_vines"
                | "minecraft:cave_vines_plant"
        ) || (name.ends_with("_trapdoor") && self.property("open") == Some("true"))
        {
            return None;
        }
        self.meta
            .collision
            .iter()
            .map(|b| b.max[1])
            .reduce(f64::max)
    }
}

fn stand<'a>(
    at: &mut impl FnMut(Pos) -> Option<Cell<'a>>,
    [x, y, z]: Pos,
    avoid: bool,
    villager: bool,
    border: BorderEdges,
) -> Option<[f64; 3]> {
    let feet = at([x, y, z])?;
    if (avoid && feet.dangerous())
        || !villager && (feet.invalid_inside() || at([x, y + 1, z])?.invalid_inside())
    {
        return None;
    }
    let below = at([x, y - 1, z])?;
    let height = match feet.floor() {
        Some(top) => top,
        None => below.floor().filter(|&top| top >= 1.)? - 1.,
    };
    if height >= 1. || (avoid && height <= 0. && below.dangerous()) {
        return None;
    }
    let pos = [
        f64::from(x) + 0.5,
        f64::from(y) + height,
        f64::from(z) + 0.5,
    ];
    let body = if villager {
        crate::mobs::Kind::Villager.body(pos)
    } else {
        CollisionBox::standing(pos)
    };
    if ![0, 2]
        .into_iter()
        .zip(border)
        .all(|(axis, [min, max])| body.min[axis] >= min && body.max[axis] - f64::from(1e-5_f32) < max)
    {
        return None;
    }
    // Include shapes extending beyond their own cell, e.g. a piston head.
    // A moving piston cannot be resolved from its palette entry alone.
    for by in y - 1..=body.max[1].floor() as i32 + 1 {
        for bx in x - 1..=x + 1 {
            for bz in z - 1..=z + 1 {
                let p = [bx, by, bz];
                let cell = at(p)?;
                if cell.name() == "minecraft:moving_piston"
                    || cell
                        .meta
                        .collision
                        .iter()
                        .any(|b| body.intersects(&b.translated(p.map(f64::from))))
                {
                    return None;
                }
            }
        }
    }
    Some(pos)
}

fn look_at([x, y, z]: Pos, pos: [f64; 3]) -> f32 {
    let dx = f64::from(x) + 0.5 - pos[0];
    let dy = f64::from(y) - pos[1];
    let dz = f64::from(z) + 0.5 - pos[2];
    let len = (dx * dx + dy * dy + dz * dz).sqrt();
    let (dx, dz) = if len < 1.0e-5 {
        (0., 0.)
    } else {
        (dx / len, dz / len)
    };
    // RespawnPosAngle casts only after subtracting 90 and wrapping.
    let yaw = crate::mobs::aim_degrees_f64(dz, dx) - 90.;
    (if yaw < -180. { yaw + 360. } else { yaw }) as f32
}

enum Purpose {
    Respawn { forced: bool },
    Wake,
    StrawWake(&'static str),
    VillagerWake,
}

pub(in crate::play::game) fn resolve(
    config: &RespawnConfig,
    border: BorderEdges,
    registry: &RegistrySnapshot,
    block: impl Fn(Pos) -> Option<BlockState>,
) -> Option<Pose> {
    let dimension = [
        BuiltinDimension::Overworld,
        BuiltinDimension::Nether,
        BuiltinDimension::End,
    ]
    .into_iter()
    .find(|dim| dim.id() == config.dimension)?;
    landing(
        dimension,
        config.pos,
        config.rotation,
        Purpose::Respawn {
            forced: config.forced,
        },
        border,
        registry,
        block,
    )
}

/// Supply the player's current yaw and the standard bed's sleeping position.
/// If the bed has disappeared or its chunk is unavailable, keep the current pose.
pub(in crate::play::game) fn wake(
    head: Pos,
    yaw: f32,
    border: BorderEdges,
    registry: &RegistrySnapshot,
    block: impl Fn(Pos) -> Option<BlockState>,
) -> Option<Pose> {
    landing(
        BuiltinDimension::Overworld,
        head,
        [yaw, 0.],
        Purpose::Wake,
        border,
        registry,
        block,
    )
}

/// LivingEntity reads the head direction before StrawBedBlock removes
/// the pair. The landing checks must still see the newly vacated cells.
pub(in crate::play::game) fn wake_after_straw(
    bed: Bed,
    yaw: f32,
    border: BorderEdges,
    registry: &RegistrySnapshot,
    block: impl Fn(Pos) -> Option<BlockState>,
) -> Option<Pose> {
    landing(
        BuiltinDimension::Overworld,
        bed.head,
        [yaw, 0.],
        Purpose::StrawWake(bed.facing),
        border,
        registry,
        block,
    )
}

pub(in crate::play) fn wake_villager(
    head: Pos,
    yaw: f32,
    border: BorderEdges,
    registry: &RegistrySnapshot,
    block: impl Fn(Pos) -> Option<BlockState>,
) -> Option<Pose> {
    landing(
        BuiltinDimension::Overworld,
        head,
        [yaw, 0.],
        Purpose::VillagerWake,
        border,
        registry,
        block,
    )
}

fn landing(
    dimension: BuiltinDimension,
    point @ [x, y, z]: Pos,
    rotation: [f32; 2],
    purpose: Purpose,
    border: BorderEdges,
    registry: &RegistrySnapshot,
    block: impl Fn(Pos) -> Option<BlockState>,
) -> Option<Pose> {
    let villager = matches!(purpose, Purpose::VillagerWake);
    let height = dimension.section_range();
    if !height.contains(&(y >> 4))
        || !super::allowed(point.map(f64::from))
        || !rotation.into_iter().all(f32::is_finite)
    {
        return None;
    }
    let mut cache = HashMap::new();
    let mut at = |p: Pos| {
        *cache.entry(p).or_insert_with(|| {
            let id = if height.contains(&(p[1] >> 4)) {
                registry.block_id(&block(p)?)?
            } else {
                registry.default_block_state("minecraft:void_air")?
            };
            Some(Cell {
                state: registry.block_state(id)?,
                meta: registry.block_metadata(id)?,
            })
        })
    };
    let origin = at(point)?;
    if dimension == BuiltinDimension::Nether && origin.name() == "minecraft:respawn_anchor" {
        if !matches!(purpose, Purpose::Respawn { forced: true })
            && origin.property("charges")? == "0"
        {
            return None;
        }
        // RespawnAnchorBlock.RESPAWN_OFFSETS is absolute and independent
        // of the player's rotation. Exhaust the safe pass before allowing
        // hazardous ground, including in the final position atop the anchor.
        const AROUND: [(i32, i32); 8] = [
            (0, -1),
            (-1, 0),
            (0, 1),
            (1, 0),
            (-1, -1),
            (1, -1),
            (-1, 1),
            (1, 1),
        ];
        for avoid in [true, false] {
            let offsets = [0, -1, 1]
                .into_iter()
                .flat_map(|dy| {
                    AROUND
                        .into_iter()
                        .map(move |(dx, dz)| [x + dx, y + dy, z + dz])
                })
                .chain([[x, y + 1, z]]);
            for candidate in offsets {
                if let Some(pos) = stand(&mut at, candidate, avoid, villager, border) {
                    return Some(Pose {
                        pos,
                        rotation: [look_at(point, pos), 0.],
                        grounded: false,
                    });
                }
            }
        }
        return None;
    }
    let waking_straw = matches!(purpose, Purpose::StrawWake(_))
        || (matches!(purpose, Purpose::Wake) && origin.name() == Bed::STRAW);
    if dimension != BuiltinDimension::Overworld || (!Bed::is_bed(origin.name()) && !waking_straw) {
        if !matches!(purpose, Purpose::Respawn { forced: true })
            || !origin.forced_free()
            || !at([x, y + 1, z])?.forced_free()
        {
            return None;
        }
        return Some(Pose {
            pos: [f64::from(x) + 0.5, f64::from(y) + 0.1, f64::from(z) + 0.5],
            rotation,
            grounded: false,
        });
    }

    let facing = match purpose {
        Purpose::StrawWake(direction) => direction,
        _ => origin.property("facing")?,
    };
    let [fx, fz] = match facing {
        "north" => [0, -1],
        "south" => [0, 1],
        "west" => [-1, 0],
        "east" => [1, 0],
        _ => return None,
    };
    let (sin, cos) = sin_cos_degrees(rotation[0]);
    let [sx, sz] = if fz as f32 * sin + fx as f32 * cos > 0. {
        [fz, -fx]
    } else {
        [-fz, fx]
    };
    let below = at([x, y - 1, z])?;
    let bunk = Bed::is_pair(below.name());
    // AbstractBedBlock: traverse the perimeter in side/forward coordinates,
    // repeat one block lower for a bunk, then try atop the head and foot.
    const AROUND: [(i32, i32); 10] = [
        (1, 0),
        (1, -1),
        (1, -2),
        (0, -2),
        (-1, -2),
        (-1, -1),
        (-1, 0),
        (-1, 1),
        (0, 1),
        (1, 1),
    ];
    for avoid in [true, false] {
        let around = (0..=i32::from(bunk)).flat_map(|depth| {
            AROUND
                .into_iter()
                .map(move |(s, f)| [x + sx * s + fx * f, y - depth, z + sz * s + fz * f])
        });
        for candidate in around.chain([point, [x - fx, y, z - fz]]) {
            if let Some(pos) = stand(&mut at, candidate, avoid, villager, border) {
                return Some(Pose {
                    pos,
                    rotation: [look_at(point, pos), 0.],
                    grounded: false,
                });
            }
        }
    }
    // LivingEntity.stopSleeping uses the center of bedPosition.above()
    // plus 0.1, even if that position is obstructed. Respawns must fail.
    (!matches!(purpose, Purpose::Respawn { .. })).then(|| {
        let pos = [
            f64::from(x) + 0.5,
            f64::from(y + 1) + 0.1,
            f64::from(z) + 0.5,
        ];
        Pose {
            pos,
            rotation: [look_at(point, pos), 0.],
            grounded: false,
        }
    })
}

#[test]
fn live_border_skips_partial_bodies_in_bed_and_anchor_search_order() {
    let mut registry = crate::registry::terrain_registry(&[
        "minecraft:stone",
        "minecraft:red_bed",
        "minecraft:respawn_anchor",
    ]);
    let floor = CollisionBox {
        min: [0.; 3],
        max: [1.; 3],
    };
    registry.test_block_shape(0, &[]);
    registry.test_block_shape(1, &[floor]);
    registry.test_block_shape(
        2,
        &[CollisionBox {
            max: [1., 9. / 16., 1.],
            ..floor
        }],
    );
    registry.test_block_shape(3, &[floor]);
    registry.test_block_property(2, "facing", "north");
    registry.test_block_property(3, "charges", "1");
    let wide = [[-10., 10.]; 2];
    let smaller = [[-1., 1.6]; 2];
    let bed = |[x, y, z]: Pos| {
        Some(match (x, y, z) {
            (0, 64, 0 | 1) => BlockState::new("minecraft:red_bed").with_property("facing", "north"),
            (_, 63, _) => BlockState::new("minecraft:stone"),
            _ => BlockState::new("minecraft:air"),
        })
    };
    let mut config = RespawnConfig {
        dimension: BuiltinDimension::Overworld.id().into(),
        pos: [0, 64, 0],
        rotation: [0.; 2],
        forced: false,
    };
    assert_eq!(
        resolve(&config, wide, &registry, bed).unwrap().pos,
        [1.5, 64., 0.5]
    );
    let expected = [-0.5, 64., 0.5];
    assert_eq!(resolve(&config, smaller, &registry, bed).unwrap().pos, expected);
    assert_eq!(wake(config.pos, 0., smaller, &registry, bed).unwrap().pos, expected);
    assert_eq!(
        wake_villager(config.pos, 0., smaller, &registry, bed).unwrap().pos,
        expected
    );

    let anchor = |[x, y, z]: Pos| {
        Some(match (x, y, z) {
            (0, 64, 0) => BlockState::new("minecraft:respawn_anchor").with_property("charges", "1"),
            (_, 63, _) => BlockState::new("minecraft:stone"),
            _ => BlockState::new("minecraft:air"),
        })
    };
    config.dimension = BuiltinDimension::Nether.id().into();
    assert_eq!(
        resolve(&config, wide, &registry, anchor).unwrap().pos,
        [0.5, 64., -0.5]
    );
    let tighter = [[-1., 1.6], [-0.6, 1.6]];
    assert_eq!(resolve(&config, tighter, &registry, anchor).unwrap().pos, expected);
    assert!(resolve(&config, [[0.3, 0.7]; 2], &registry, anchor).is_none());
}

#[test]
#[ignore = "requires the vanilla registry snapshot"]
fn bed_wake_uses_live_yaw_and_falls_back_only_for_an_existing_bed() -> std::io::Result<()> {
    let registry = RegistrySnapshot::load(crate::registry::VANILLA_SNAPSHOT)?;
    let bed = Bed::placement("minecraft:red_bed", [47, 64, 48], 180.).unwrap();
    let [foot, head] = bed.states();
    let forced = RespawnConfig {
        dimension: BuiltinDimension::Overworld.id().into(),
        pos: bed.head,
        rotation: [0., 20.],
        forced: true,
    };
    let bunk = |[x, y, z]: Pos| {
        Some(match (x, y, z) {
            (47, 63 | 64, 47) => head.clone(),
            (47, 63 | 64, 48) => foot.clone(),
            (_, 62, _) => BlockState::new("minecraft:stone"),
            _ => BlockState::new("minecraft:air"),
        })
    };
    let border = crate::level::WorldBorder::default().at(0).edges(29_999_984);
    let exit = wake(bed.head, -90., border, &registry, bunk).unwrap();
    assert_eq!(exit.pos, [46.5, 63., 47.5]);
    assert_eq!(exit.rotation, [-90., 0.]);
    let respawn = resolve(&forced, border, &registry, bunk).unwrap();
    assert_eq!(respawn.pos, [48.5, 63., 47.5]);
    assert_eq!(respawn.rotation, [89.99999, 0.]);

    let blocked = |p| {
        Some(if p == bed.head {
            head.clone()
        } else if p == bed.foot {
            foot.clone()
        } else {
            BlockState::new("minecraft:stone")
        })
    };
    assert!(resolve(&forced, border, &registry, blocked).is_none());
    let fallback = wake(bed.head, 0., border, &registry, blocked).unwrap();
    assert_eq!(fallback.pos, [47.5, 65.1, 47.5]);
    assert_eq!(fallback.rotation, [-90., 0.]);

    let empty = |_| Some(BlockState::new("minecraft:air"));
    assert!(wake(bed.head, 0., border, &registry, empty).is_none());
    let air = resolve(&forced, border, &registry, empty).unwrap();
    assert_eq!(air.pos, [47.5, 64.1, 47.5]);
    assert_eq!(air.rotation, forced.rotation);
    Ok(())
}
