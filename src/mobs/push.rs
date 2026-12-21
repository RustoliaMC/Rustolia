//! LivingEntity.pushEntities for the current region's unmounted mobs.
use super::{Kind, Mob};
use crate::config::EntityCollisionMode;
use crate::region::ChunkPos;
use crate::registry::CollisionBox;
use std::collections::{BTreeSet, HashMap};
use std::ops::Bound::{Excluded, Unbounded};

const LIMIT: i32 = 8; // Paper maxEntityCollisions

fn cell([x, y, z]: [f64; 3], scale: f64) -> [i32; 3] {
    [x, y * 0.5, z].map(|v| (v * scale).floor() as i32)
}

// LivingEntity.doPush calls other.push(self). Entity.push divides by the
// square root of the largest component, not the Euclidean distance.
fn push(source: &mut Mob, other: &mut Mob) {
    let dx = source.pose.pos[0] - other.pose.pos[0];
    let dz = source.pose.pos[2] - other.pose.pos[2];
    let distance = dx.abs().max(dz.abs());
    if !dx.is_finite() || !dz.is_finite() || distance < f64::from(0.01f32) {
        return;
    }
    let root = distance.sqrt();
    let power = (1. / root).min(1.);
    let source_moves = !source
        .mannequin
        .as_deref()
        .is_some_and(super::Mannequin::immovable);
    let other_moves = !other
        .mannequin
        .as_deref()
        .is_some_and(super::Mannequin::immovable);
    for (axis, delta) in [(0, dx), (2, dz)] {
        let impulse = delta / root * power * f64::from(0.05f32);
        if source_moves {
            source.pose.motion[axis] =
                crate::drops::motion::finite_or_zero(source.pose.motion[axis]) + impulse;
        }
        if other_moves {
            other.pose.motion[axis] =
                crate::drops::motion::finite_or_zero(other.pose.motion[axis]) - impulse;
        }
    }
}

pub(crate) fn cramming_limit(max: i32) -> Option<usize> {
    usize::try_from(max).ok().filter(|&limit| limit > 0)
}

pub(crate) fn cramming_candidate(mob: &Mob) -> bool {
    mob.health > 0.
        && !mob.invulnerable
        && mob.brain.cart.is_none()
        && mob.brain.mob_mount.is_none()
        && !mob.warden.as_ref().is_some_and(|w| w.buried())
        && mob.kind != Kind::Shulker
        && !mob.brain.climbing
}

pub(crate) fn push_groups(
    registry: &crate::registry::RegistrySnapshot,
    groups: &mut HashMap<ChunkPos, Vec<Mob>>,
    mode: EntityCollisionMode,
    spawned_entities_have_no_collision: bool,
    max_cramming: i32,
    ticking: impl Fn(ChunkPos) -> bool,
    other_overlaps: impl Fn(ChunkPos, CollisionBox, usize) -> usize,
    mut crammed: impl FnMut(&mut Mob, u32) -> std::io::Result<()>,
) -> std::io::Result<()> {
    for mob in groups.values_mut().flatten() {
        mob.brain.collisions = 0;
    }
    if mode != EntityCollisionMode::Vanilla {
        return Ok(());
    }
    let mut mobs: Vec<_> = groups
        .iter_mut()
        .filter(|(pos, group)| !group.is_empty() && ticking(**pos))
        .flat_map(|(_, group)| group.iter_mut())
        .filter(|m| {
            m.health > 0.
                && m.brain.cart.is_none()
                && m.brain.mob_mount.is_none()
                && !m.warden.as_ref().is_some_and(|w| w.buried())
                && m.kind != Kind::Shulker
                && !m.brain.climbing
                && !(spawned_entities_have_no_collision && m.from_spawner)
        })
        .collect();
    if mobs.is_empty() {
        return Ok(());
    }
    mobs.sort_unstable_by_key(|m| m.id);
    let max_radius = mobs
        .iter()
        .map(|mob| mob.dimensions()[0] * 0.5)
        .fold(0., f64::max);
    let max_height = mobs
        .iter()
        .map(|mob| mob.dimensions()[1])
        .fold(0., f64::max);
    let mut bins = HashMap::<_, Vec<usize>>::new();
    let mut bounds = Vec::with_capacity(mobs.len());
    for (i, mob) in mobs.iter().enumerate() {
        bins.entry(cell(mob.pose.pos, 1.)).or_default().push(i);
        bounds.push(mob.body(mob.pose.pos));
    }
    // Keep the packed subcell smaller than every body on all three axes.
    // A baby chicken is only 0.3 x 0.4 x 0.3, so thirds no longer guarantee
    // that the first nine occupants include eight overlaps in every case.
    let subdivisions = if mobs.iter().any(|mob| mob.baby()) {
        6.
    } else {
        3.
    };
    let mut dense = HashMap::<_, BTreeSet<usize>>::new();
    for bin in bins.values().filter(|bin| bin.len() > LIMIT as usize) {
        for &i in bin {
            dense
                .entry(cell(mobs[i].pose.pos, subdivisions))
                .or_default()
                .insert(i);
        }
    }
    dense.retain(|_, occupants| occupants.len() > LIMIT as usize);
    let mut available: HashMap<_, BTreeSet<_>> = bins
        .iter()
        .map(|(&key, indices)| (key, indices.iter().copied().collect()))
        .collect();
    let limit = cramming_limit(max_cramming);
    let pushable: Vec<_> = mobs.iter().map(|mob| !mob.invulnerable).collect();
    for i in 0..mobs.len() {
        let pos = mobs[i].pose.pos;
        // A 1.4-wide spider can touch another body two bins away.
        let span = |axis: usize| {
            (bounds[i].min[axis] - max_radius).floor() as i32
                ..=(bounds[i].max[axis] + max_radius).floor() as i32
        };
        let y_min = ((bounds[i].min[1] - max_height) * 0.5).floor() as i32;
        let y_max = (bounds[i].max[1] * 0.5).floor() as i32;
        let adjacent = span(2)
            .flat_map(|cz| span(0).flat_map(move |cx| (y_min..=y_max).map(move |cy| [cx, cy, cz])));
        if let Some(limit) = limit
            && pushable[i]
        {
            let overlaps = adjacent
                .clone()
                .filter_map(|key| bins.get(&key))
                .flatten()
                .filter(|&&j| i != j && pushable[j] && bounds[i].intersects_entity(&bounds[j]))
                .take(limit)
                .count();
            if overlaps == limit
                || other_overlaps(mobs[i].pose.chunk(), bounds[i], limit - overlaps)
                    >= limit - overlaps
            {
                let mob = &mut mobs[i];
                let previous = mob.damage_sequence;
                if mob.hazard(registry, 6., "minecraft:cramming") {
                    crammed(mob, previous)?;
                }
            }
        }
        if mobs[i].brain.collisions >= LIMIT {
            continue;
        }
        let packed_key = cell(pos, subdivisions);
        let packed = dense.contains_key(&packed_key);
        let cells = std::iter::once(packed_key)
            .filter(|_| packed)
            .chain(adjacent.filter(|_| !packed));
        for key in cells {
            let mut next = if packed {
                &dense[&key]
            } else if let Some(indices) = available.get(&key) {
                indices
            } else {
                continue;
            }
            .first()
            .copied();
            while let Some(j) = next {
                next = if packed {
                    &dense[&key]
                } else {
                    &available[&key]
                }
                .range((Excluded(j), Unbounded))
                .next()
                .copied();
                if i == j || !bounds[i].intersects_entity(&bounds[j]) {
                    continue;
                }
                let Ok([source, other]) = mobs.get_disjoint_mut([i, j]) else {
                    continue;
                };
                source.brain.collisions += 1;
                other.brain.collisions += 1;
                push(source, other);
                for (index, mob) in [(i, source), (j, other)] {
                    if mob.brain.collisions == LIMIT {
                        if let Some(bin) = available.get_mut(&cell(mob.pose.pos, 1.)) {
                            bin.remove(&index);
                        }
                        if let Some(bin) = dense.get_mut(&cell(mob.pose.pos, subdivisions)) {
                            bin.remove(&index);
                        }
                    }
                }
                if mobs[i].brain.collisions == LIMIT {
                    break;
                }
            }
            if mobs[i].brain.collisions == LIMIT {
                break;
            }
        }
    }
    Ok(())
}

#[test]
fn cramming_counts_overlaps_before_the_push_limit() -> std::io::Result<()> {
    for (limit, neighbors, health) in [(24, 23, 10.), (24, 24, 4.), (24, 25, 4.), (0, 25, 10.)] {
        let key = ChunkPos::new(0, 0);
        let mut group: Vec<_> = (1..=neighbors + 1)
            .map(|id| Mob::with_uuid(id, [id as u8; 16], Kind::Cow, Default::default(), false))
            .collect();
        let mut exempt = group[0].clone();
        exempt.id = 100;
        exempt.invulnerable = true;
        let mut rider = group[0].clone();
        rider.id = 101;
        rider.brain.mob_mount = Some(100);
        group.extend([exempt, rider]);
        let mut groups = HashMap::from([(key, group)]);
        push_groups(
            &crate::registry::terrain_registry(&[]),
            &mut groups,
            EntityCollisionMode::Vanilla,
            false,
            limit,
            |_| true,
            |_, _, _| 0,
            |_, _| Ok(()),
        )?;
        for mob in &groups[&key] {
            assert!(mob.brain.collisions <= LIMIT);
            assert_eq!(mob.health, if mob.id >= 100 { 10. } else { health });
            if mob.health == 4. {
                assert_eq!(mob.damage_type, "minecraft:cramming");
            }
        }
    }
    Ok(())
}
