//! LivingEntity.pushEntities for the current region's unmounted mobs.
use super::{Kind, Mob};
use crate::config::EntityCollisionMode;
use crate::region::ChunkPos;
use std::collections::HashMap;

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
    if distance < f64::from(0.01f32) {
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
            source.pose.motion[axis] += impulse;
        }
        if other_moves {
            other.pose.motion[axis] -= impulse;
        }
    }
}

pub(crate) fn push_groups(
    groups: &mut HashMap<ChunkPos, Vec<Mob>>,
    mode: EntityCollisionMode,
    spawned_entities_have_no_collision: bool,
    ticking: impl Fn(ChunkPos) -> bool,
) {
    if mode != EntityCollisionMode::Vanilla {
        return;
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
    if mobs.len() < 2 {
        return;
    }
    mobs.sort_unstable_by_key(|m| m.id);
    let max_radius = if mobs.iter().any(|m| m.kind == Kind::Giant) {
        Kind::Giant.dimensions()[0] * 0.5
    } else if mobs.iter().any(|m| m.kind == Kind::Ravager) {
        Kind::Ravager.dimensions()[0] * 0.5
    } else if mobs.iter().any(|m| m.kind == Kind::Spider) {
        Kind::Spider.dimensions()[0] * 0.5
    } else {
        Kind::Cow.dimensions()[0] * 0.5
    };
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
    let mut dense = HashMap::<_, Vec<usize>>::new();
    for bin in bins.values().filter(|bin| bin.len() > LIMIT as usize) {
        for &i in bin {
            dense
                .entry(cell(mobs[i].pose.pos, subdivisions))
                .or_default()
                .push(i);
        }
    }
    for i in 0..mobs.len() {
        let pos = mobs[i].pose.pos;
        let [_, y, _] = cell(pos, 1.);
        let packed = dense
            .get(&cell(pos, subdivisions))
            .filter(|v| v.len() > LIMIT as usize);
        // A 1.4-wide spider can touch another body two bins away.
        let span = |axis: usize| {
            (bounds[i].min[axis] - max_radius).floor() as i32
                ..=(bounds[i].max[axis] + max_radius).floor() as i32
        };
        let adjacent = span(2)
            .flat_map(|cz| span(0).flat_map(move |cx| (y - 1..=y + 1).map(move |cy| [cx, cy, cz])));
        let nearby = adjacent.filter_map(|key| bins.get(&key));
        let candidates = packed
            .into_iter()
            .chain(nearby.take_while(|_| packed.is_none()));
        let mut started = false;
        for &j in candidates.flatten() {
            if i == j || !bounds[i].intersects_entity(&bounds[j]) {
                continue;
            }
            let [source, other] = mobs.get_disjoint_mut([i, j]).unwrap();
            if !started {
                source.brain.collisions = (source.brain.collisions - LIMIT).max(0);
                started = true;
            }
            if source.brain.collisions >= LIMIT {
                break;
            }
            source.brain.collisions += 1;
            other.brain.collisions = other.brain.collisions.wrapping_add(1);
            push(source, other);
            if source.brain.collisions >= LIMIT {
                break;
            }
        }
    }
}
