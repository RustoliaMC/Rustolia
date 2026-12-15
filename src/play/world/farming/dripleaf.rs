//! SmallDripleafBlock and the two block types of a big dripleaf column.
use super::*;
use crate::play::{EntityChangeBlockEvent, EntityChangeSource, PlateEntity};
use crate::random::RandomSource;

pub(super) const SMALL: &str = "minecraft:small_dripleaf";
pub(in crate::play::world) const BIG: &str = "minecraft:big_dripleaf";
pub(super) const STEM: &str = "minecraft:big_dripleaf_stem";

pub(super) fn member(name: &str) -> bool {
    matches!(name, BIG | STEM)
}

fn water(patch: &Patch<'_>, state: &BlockState) -> bool {
    patch
        .registry
        .chunk_metadata(state)
        .and_then(|m| patch.registry.fluid_state(m.fluid_state))
        .is_some_and(|f| f.name == "minecraft:water")
}

fn direction(s: &BlockState) -> String {
    s.property("facing")
        .map(|f| f.to_string_lossy())
        .unwrap_or_else(|| "north".to_owned())
}

fn big(name: &str, facing: &str, wet: bool) -> BlockState {
    let s = BlockState::new(name)
        .with_property("facing", facing)
        .with_property("waterlogged", wet.to_string());
    if name == BIG {
        s.with_property("tilt", "none")
    } else {
        s
    }
}

fn soil(state: &BlockState) -> bool {
    matches!(
        state.name().to_string_lossy().as_str(),
        "minecraft:clay"
            | "minecraft:moss_block"
            | "minecraft:dirt"
            | "minecraft:grass_block"
            | "minecraft:podzol"
            | "minecraft:coarse_dirt"
            | "minecraft:mycelium"
            | "minecraft:rooted_dirt"
            | "minecraft:mud"
            | "minecraft:muddy_mangrove_roots"
            | "minecraft:farmland"
    )
}

pub(super) fn small_soil(patch: &Patch<'_>, below: &BlockState, old: &BlockState) -> bool {
    *below.name() == "minecraft:clay"
        || *below.name() == "minecraft:moss_block"
        || (water(patch, old) && plant::supports_vegetation(&below.name().to_string_lossy()))
}

pub(super) fn place(
    patch: &mut Patch<'_>,
    pos: Pos,
    id: &str,
    old: &BlockState,
    facing: &str,
) -> io::Result<bool> {
    let below = offset(pos, 0);
    let Some(support) = patch.block(below) else {
        return Ok(false);
    };
    if id == SMALL {
        let above = offset(pos, 1);
        let Some(other) = patch.block(above) else {
            return Ok(false);
        };
        if !small_soil(patch, &support, old)
            || !plant::replaceable(patch.registry, &other)
            || *other.name() == SMALL
        {
            return Ok(false);
        }
        let small = |half: &str, wet: bool| {
            BlockState::new(SMALL)
                .with_property("half", half)
                .with_property("facing", facing)
                .with_property("waterlogged", wet.to_string())
        };
        return Ok(patch.set(pos, small("lower", water(patch, old)))?
            && patch.set(above, small("upper", water(patch, &other)))?);
    }
    let facing = if member(&support.name().to_string_lossy()) {
        direction(&support)
    } else if soil(&support) {
        facing.to_owned()
    } else {
        return Ok(false);
    };
    if !patch.set(pos, big(BIG, &facing, water(patch, old)))? {
        return Ok(false);
    }
    if *support.name() == BIG {
        patch.set(below, big(STEM, &facing, water(patch, &support)))?;
    }
    Ok(true)
}

fn replace(patch: &Patch<'_>, pos: Pos) -> Option<BlockState> {
    let old = patch.block(pos)?;
    (patch.registry.is_air(&old) || *old.name() == "minecraft:water" || *old.name() == SMALL)
        .then_some(old)
}

pub(super) fn bonemeal(
    patch: &mut Patch<'_>,
    pos: Pos,
    s: &BlockState,
    random: &mut impl RandomSource,
) -> io::Result<bool> {
    let facing = direction(s);
    let root = if *s.name() == SMALL && s.property("half").is_some_and(|h| *h == "upper") {
        offset(pos, 0)
    } else {
        pos
    };
    let mut leaf = root;
    if *s.name() == SMALL {
        if ![root, offset(root, 1)]
            .into_iter()
            .all(|p| patch.block(p).is_some_and(|s| *s.name() == SMALL))
        {
            return Ok(false);
        }
        let count = random.next_int_inclusive(2, 5);
        for _ in 1..count {
            let next = offset(leaf, 1);
            if replace(patch, next).is_none() {
                break;
            }
            leaf = next;
        }
    } else {
        loop {
            let Some(state) = patch.block(leaf) else {
                return Ok(false);
            };
            if *state.name() == BIG {
                break;
            }
            if *state.name() != STEM {
                return Ok(false);
            }
            leaf = offset(leaf, 1);
        }
        let Some(next) = replace(patch, offset(leaf, 1)) else {
            return Ok(false);
        };
        let old = patch.block(leaf).unwrap();
        if !patch.set(leaf, big(STEM, &facing, water(patch, &old)))? {
            return Ok(false);
        }
        return patch.set(offset(leaf, 1), big(BIG, &facing, water(patch, &next)));
    }
    for y in root[1]..=leaf[1] {
        let p = [root[0], y, root[2]];
        let Some(old) = patch.block(p) else {
            return Ok(false);
        };
        let name = if p == leaf { BIG } else { STEM };
        if !patch.set(p, big(name, &facing, water(patch, &old)))? {
            return Ok(false);
        }
    }
    Ok(true)
}

pub(super) fn survives(patch: &Patch<'_>, pos: Pos, s: &BlockState, unknown: bool) -> bool {
    let Some(below) = patch.block(offset(pos, 0)) else {
        return unknown && pos[1] > patch.sim.dimension.build_range().start;
    };
    if *s.name() == STEM {
        let above = offset(pos, 1);
        (*below.name() == STEM || soil(&below))
            && patch.sim.dimension.build_range().contains(&above[1])
            && patch
                .block(above)
                .map_or(unknown, |b| member(&b.name().to_string_lossy()))
    } else {
        member(&below.name().to_string_lossy()) || soil(&below)
    }
}

fn tilt(s: &BlockState) -> String {
    s.property("tilt")
        .map(|v| v.to_string_lossy())
        .unwrap_or_else(|| "none".to_owned())
}

pub(super) struct Effect {
    pos: Pos,
    up: bool,
    vibration: bool,
}

impl Effect {
    pub(super) fn publish(
        self,
        chunks: &mut Chunks,
        sim: &mobs::Simulation,
        power: &circuit::Simulation,
    ) -> io::Result<()> {
        if self.vibration {
            power.game_event(
                chunks,
                self.pos.map(|n| f64::from(n) + 0.5),
                "minecraft:block_change",
                None,
            );
        }
        let sound = if self.up {
            "minecraft:block.big_dripleaf.tilt_up"
        } else {
            "minecraft:block.big_dripleaf.tilt_down"
        };
        if let Some(id) = sim.registry.id("minecraft:sound_event", sound) {
            let pitch =
                precipitation::with_level_random(|r| Ok(0.8 + r.next_float() * (1.2 - 0.8)))?;
            chunks[&cell(self.pos)]
                .effects
                .block_sound(self.pos, id, 1., pitch, None);
        }
        Ok(())
    }
}

fn change(
    patch: &mut Patch<'_>,
    pos: Pos,
    old: &BlockState,
    to: &str,
    source: Option<EntityChangeSource>,
) -> io::Result<bool> {
    let new = big(BIG, &direction(old), water(patch, old)).with_property("tilt", to);
    if let Some(source) = source
        && let Some(handler) = &patch.sim.entity_change_block_events
    {
        let Some(owner) = patch.sim.owner.upgrade() else {
            return Ok(false);
        };
        if !handler(EntityChangeBlockEvent {
            source,
            default_cancelled: false,
            pos,
            old: old.clone(),
            new: new.clone(),
            chunk: patch.terrain[&cell(pos)].clone(),
            owner,
        }) {
            return Ok(false);
        }
    }
    let changed = tilt(old) != to;
    if changed && !patch.set(pos, new)? {
        return Ok(false);
    }
    if to != "unstable" && (changed || to != "none") {
        patch.batch.tilt.push(Effect {
            pos,
            up: to == "none",
            vibration: changed,
        });
    }
    if to != "none" {
        patch
            .batch
            .plant_ticks
            .push((pos, BIG, if to == "full" { 100 } else { 10 }));
    }
    Ok(true)
}

pub(super) fn refresh(
    patch: &mut Patch<'_>,
    chunks: &Chunks,
    power: &circuit::Simulation,
    pos: Pos,
    old: &BlockState,
    due: bool,
) -> io::Result<()> {
    if *old.name() == STEM {
        if !survives(patch, pos, old, true) {
            if due {
                patch.check_support(pos)?;
            } else {
                patch.batch.plant_ticks.push((pos, STEM, 1));
            }
        }
        return Ok(());
    }
    if !survives(patch, pos, old, true) {
        return patch.check_support(pos);
    }
    if !due
        && patch
            .block(offset(pos, 1))
            .is_some_and(|s| *s.name() == BIG)
    {
        patch.set(pos, big(STEM, &direction(old), water(patch, old)))?;
        return Ok(());
    }
    let current = tilt(old);
    if current == "none" {
        return Ok(());
    }
    let Some(powered) = power.supply_at(chunks, pos) else {
        if due {
            patch.batch.plant_ticks.push((pos, BIG, 1));
        }
        return Ok(());
    };
    if powered {
        change(patch, pos, old, "none", None)?;
    } else if due {
        let to = match current.as_str() {
            "unstable" => "partial",
            "partial" => "full",
            "full" => "none",
            _ => return Ok(()),
        };
        change(patch, pos, old, to, None)?;
    }
    Ok(())
}

pub(in crate::play::world) fn subject(
    sim: &mobs::Simulation,
    live: &TickWorld,
    pos: Pos,
    actor: &PlateEntity,
) -> Option<EntityChangeSource> {
    let threshold = f64::from(pos[1]) + 0.6875;
    match actor {
        PlateEntity::Player(id) => {
            let player = sim.players.state(*id)?;
            if !player.grounded || player.location.pos[1] <= threshold {
                return None;
            }
            Some(EntityChangeSource::Player(
                sim.players.shot_player(*id, live)?,
            ))
        }
        PlateEntity::Mob(id, mob) if mob.pose.grounded && mob.pose.pos[1] > threshold => {
            Some(EntityChangeSource::Mob(*id, mob.clone()))
        }
        PlateEntity::Stand(stand) => match stand.as_ref() {
            crate::play::PickTarget::Stand {
                id,
                uuid,
                pose,
                health,
                ..
            } if pose.grounded && pose.pos[1] > threshold => Some(EntityChangeSource::Mob(
                *id,
                crate::play::HitMob {
                    uuid: *uuid,
                    pose: *pose,
                    health: *health,
                    kind: "minecraft:armor_stand",
                },
            )),
            _ => None,
        },
        _ => None,
    }
}

pub(in crate::play::world) fn press(
    chunks: &mut Chunks,
    ground: &ground::Ground,
    sim: &mobs::Simulation,
    power: &circuit::Simulation,
    pos: Pos,
    source: Option<EntityChangeSource>,
    projectile: bool,
) -> io::Result<bool> {
    let mut patch = Patch::new(sim, chunks, ground);
    let Some(old) = patch.block(pos) else {
        return Ok(false);
    };
    if *old.name() != BIG || !projectile && tilt(&old) != "none" {
        return Ok(false);
    }
    let next = if projectile { "full" } else { "unstable" };
    if !change(&mut patch, pos, &old, next, source)? {
        return Ok(false);
    }
    patch
        .finish(chunks)?
        .publish(sim, chunks, ground, None, Some(power))?;
    Ok(true)
}
