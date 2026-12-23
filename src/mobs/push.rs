//! LivingEntity.pushEntities for the current region's mobs and players.
use super::{Kind, Mob};
use crate::config::EntityCollisionMode;
use crate::region::ChunkPos;
use crate::registry::CollisionBox;
use std::collections::{BTreeSet, HashMap};
use std::ops::Bound::{Excluded, Unbounded};

fn cell([x, y, z]: [f64; 3], scale: f64) -> [i32; 3] {
    [x, y * 0.5, z].map(|v| (v * scale).floor() as i32)
}

// LivingEntity.doPush calls other.push(self). Entity.push divides by the
// square root of the largest component, not the Euclidean distance.
fn separation(source: [f64; 3], other: [f64; 3]) -> Option<[f64; 3]> {
    let dx = source[0] - other[0];
    let dz = source[2] - other[2];
    let distance = dx.abs().max(dz.abs());
    if !dx.is_finite() || !dz.is_finite() || distance < f64::from(0.01f32) {
        return None;
    }
    let root = distance.sqrt();
    let power = (1. / root).min(1.);
    Some([dx, 0., dz].map(|delta| delta / root * power * f64::from(0.05f32)))
}

fn move_mob(mob: &mut Mob, impulse: [f64; 3]) {
    if !mob
        .mannequin
        .as_deref()
        .is_some_and(super::Mannequin::immovable)
    {
        for axis in [0, 2] {
            mob.pose.motion[axis] =
                crate::drops::motion::finite_or_zero(mob.pose.motion[axis]) + impulse[axis];
        }
    }
}

fn push(source: &mut Mob, other: &mut Mob) {
    if let Some(impulse) = separation(source.pose.pos, other.pose.pos) {
        move_mob(source, impulse);
        move_mob(other, impulse.map(|v| -v));
    }
}

#[derive(Debug)]
pub(crate) struct PlayerContact {
    pub id: i32,
    pub pos: [f64; 3],
    pub body: CollisionBox,
    pub vehicle: Option<i32>,
    pub team: Option<String>,
    pub rule: u8,
    pub owned: bool,
    pub impulse: [f64; 3],
}

pub(crate) fn teams_allow(a: u8, b: u8, same_team: bool) -> bool {
    let blocked = if same_team { 3 } else { 2 };
    a != 1 && b != 1 && a != blocked && b != blocked
}

fn columns(body: CollisionBox, padding: f64) -> impl Iterator<Item = ChunkPos> {
    let span = |axis: usize| {
        let min = ((body.min[axis] - padding).floor() as i32) >> 4;
        let max = ((body.max[axis] + padding).floor() as i32) >> 4;
        min..=max
    };
    let x = span(0);
    span(2).flat_map(move |z| x.clone().map(move |x| ChunkPos::new(x, z)))
}

pub(crate) fn player_pushable_mob(
    mob: &Mob,
    no_spawner_collision: bool,
    ignore_climbing: bool,
) -> bool {
    mob.health > 0.
        && mob.collidable
        && mob.kind != Kind::Shulker
        && (ignore_climbing || !mob.brain.climbing)
        && !mob.warden.as_ref().is_some_and(|w| w.buried())
        && !(no_spawner_collision && mob.from_spawner)
}

pub(crate) fn push_players<'a>(
    players: &mut [PlayerContact],
    groups: &mut HashMap<ChunkPos, Vec<Mob>>,
    mode: EntityCollisionMode,
    no_spawner_collision: bool,
    collision_limit: i32,
    player_pairs: bool,
    ticking: impl Fn(ChunkPos) -> bool,
    mob_team: impl Fn(&Mob) -> Option<(&'a str, u8)>,
) {
    if players.is_empty() || mode == EntityCollisionMode::NoCollisions {
        return;
    }
    // Index player centers once. Bounds expanded by the widest player also
    // find scaled bodies whose center is across a chunk or region boundary.
    players.sort_unstable_by_key(|player| player.id);
    let mut bins = HashMap::<_, Vec<_>>::new();
    let mut radius: f64 = 0.;
    for (i, player) in players.iter().enumerate() {
        let [x, _, z] = player.pos.map(|value| value.floor() as i32);
        bins.entry(ChunkPos::new(x >> 4, z >> 4))
            .or_default()
            .push(i);
        radius = radius.max((player.body.max[0] - player.body.min[0]) * 0.5);
    }
    let nearby = |body| {
        columns(body, radius)
            .filter_map(|key| bins.get(&key))
            .flatten()
            .copied()
    };
    let mut collisions = vec![0; players.len()];
    for i in (0..players.len()).filter(|_| player_pairs) {
        // The lower ID's owner computes this pair once and delivers both sides.
        if !players[i].owned {
            continue;
        }
        for j in nearby(players[i].body).filter(|&j| j > i) {
            if collisions[i] == collision_limit {
                break;
            }
            let Ok([a, b]) = players.get_disjoint_mut([i, j]) else {
                unreachable!("player pair uses distinct indices")
            };
            if collisions[j] == collision_limit
                || (a.vehicle.is_some() && a.vehicle == b.vehicle)
                || !teams_allow(a.rule, b.rule, a.team.is_some() && a.team == b.team)
                || !a.body.intersects_entity(&b.body)
            {
                continue;
            }
            collisions[i] += 1;
            collisions[j] += 1;
            if let Some(impulse) = separation(a.pos, b.pos) {
                for axis in [0, 2] {
                    a.impulse[axis] += impulse[axis];
                    b.impulse[axis] -= impulse[axis];
                }
            }
        }
    }

    let mut mobs: Vec<_> = groups
        .iter_mut()
        .filter(|(key, _)| ticking(**key))
        .flat_map(|(_, group)| group)
        .filter(|mob| {
            player_pushable_mob(mob, no_spawner_collision, false)
                && mob.brain.collisions < collision_limit
        })
        .collect();
    mobs.sort_unstable_by_key(|mob| mob.id);
    for mob in mobs {
        let body = mob.body(mob.pose.pos);
        let team = mob_team(mob);
        let (name, rule) = team.map_or((None, 0), |(name, rule)| (Some(name), rule));
        let vehicle = mob.brain.cart.or(mob.brain.mob_mount).unwrap_or(mob.id);
        let moves = mob.passenger().is_none() && mob.brain.jockey_rider.is_none();
        for i in nearby(body) {
            if mob.brain.collisions == collision_limit {
                break;
            }
            let player = &mut players[i];
            if collisions[i] == collision_limit
                || player
                    .vehicle
                    .is_some_and(|id| id == vehicle || id == mob.id)
                || !teams_allow(
                    player.rule,
                    rule,
                    name.is_some() && name == player.team.as_deref(),
                )
                || !body.intersects_entity(&player.body)
            {
                continue;
            }
            collisions[i] += 1;
            mob.brain.collisions += 1;
            if let Some(impulse) = separation(mob.pose.pos, player.pos) {
                for axis in [0, 2] {
                    player.impulse[axis] -= impulse[axis];
                }
                if moves {
                    move_mob(mob, impulse);
                }
            }
        }
    }
}

pub(crate) fn cramming_limit(max: i32) -> Option<usize> {
    usize::try_from(max).ok().filter(|&limit| limit > 0)
}

pub(crate) fn cramming_candidate(mob: &Mob, count_climbing: bool) -> bool {
    mob.health > 0.
        && !mob.invulnerable
        && mob.brain.cart.is_none()
        && mob.brain.mob_mount.is_none()
        && !mob.warden.as_ref().is_some_and(|w| w.buried())
        && mob.kind != Kind::Shulker
        && (count_climbing || !mob.brain.climbing)
}

pub(crate) fn push_groups(
    registry: &crate::registry::RegistrySnapshot,
    groups: &mut HashMap<ChunkPos, Vec<Mob>>,
    mode: EntityCollisionMode,
    spawned_entities_have_no_collision: bool,
    max_cramming: i32,
    collision_limit: i32,
    only_players: bool,
    count_climbing: bool,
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
                && (count_climbing || !m.brain.climbing)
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
    for bin in bins
        .values()
        .filter(|bin| bin.len() > collision_limit as usize)
    {
        for &i in bin {
            dense
                .entry(cell(mobs[i].pose.pos, subdivisions))
                .or_default()
                .insert(i);
        }
    }
    dense.retain(|_, occupants| occupants.len() > collision_limit as usize);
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
                .filter(|&&j| {
                    !only_players
                        && i != j
                        && pushable[j]
                        && bounds[i].intersects_entity(&bounds[j])
                })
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
        if only_players || mobs[i].brain.climbing || mobs[i].brain.collisions >= collision_limit {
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
                if i == j || mobs[j].brain.climbing || !bounds[i].intersects_entity(&bounds[j]) {
                    continue;
                }
                let Ok([source, other]) = mobs.get_disjoint_mut([i, j]) else {
                    continue;
                };
                source.brain.collisions += 1;
                other.brain.collisions += 1;
                push(source, other);
                for (index, mob) in [(i, source), (j, other)] {
                    if mob.brain.collisions == collision_limit {
                        if let Some(bin) = available.get_mut(&cell(mob.pose.pos, 1.)) {
                            bin.remove(&index);
                        }
                        if let Some(bin) = dense.get_mut(&cell(mob.pose.pos, subdivisions)) {
                            bin.remove(&index);
                        }
                    }
                }
                if mobs[i].brain.collisions == collision_limit {
                    break;
                }
            }
            if mobs[i].brain.collisions == collision_limit {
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
            8,
            false,
            false,
            |_| true,
            |_, _, _| 0,
            |_, _| Ok(()),
        )?;
        for mob in &groups[&key] {
            assert!(mob.brain.collisions <= 8);
            assert_eq!(mob.health, if mob.id >= 100 { 10. } else { health });
            if mob.health == 4. {
                assert_eq!(mob.damage_type, "minecraft:cramming");
            }
        }
    }
    Ok(())
}

#[test]
fn player_pairs_receive_reciprocal_pushes_and_respect_team_and_vehicle_rules() {
    let modes = [
        EntityCollisionMode::Vanilla,
        EntityCollisionMode::OnlyPushablePlayersSmall,
        EntityCollisionMode::OnlyPushablePlayersLarge,
        EntityCollisionMode::NoCollisions,
    ];
    for mode in modes {
        for (rule, same_team, shared_vehicle, allowed) in [
            (0, false, false, true),
            (1, false, false, false),
            (2, false, false, false),
            (2, true, false, true),
            (3, true, false, false),
            (3, false, false, true),
            (0, false, true, false),
        ] {
            let contact = |id, x, name: &str, rule| {
                let pos = [x, 64., 0.];
                PlayerContact {
                    id,
                    pos,
                    body: super::motion::body([0.6, 1.8], pos),
                    vehicle: shared_vehicle.then_some(10),
                    team: Some(name.to_owned()),
                    rule,
                    owned: id == 1,
                    impulse: [0.; 3],
                }
            };
            let mut players = [
                contact(1, 15.875, "red", 0),
                contact(2, 16.125, if same_team { "red" } else { "blue" }, rule),
            ];
            push_players(
                &mut players,
                &mut HashMap::new(),
                mode,
                false,
                8,
                true,
                |_| true,
                |_| None,
            );
            let expected = if allowed && mode != EntityCollisionMode::NoCollisions {
                0.025f32 as f64
            } else {
                0.
            };
            assert_eq!(players[0].impulse, [-expected, 0., 0.]);
            assert_eq!(players[1].impulse, [expected, 0., 0.]);
        }
    }
}

#[test]
fn mob_pushes_player_even_across_owner_boundary_and_excludes_ineligible_pairs() {
    let mut mob = Mob::with_uuid(12, [12; 16], Kind::Cow, Default::default(), false);
    mob.pose.pos = [15.875, 64., 0.];
    let pos = [16.125, 64., 0.];
    for (collidable, from_spawner, riding, ticking, rule, allowed) in [
        (true, false, false, true, 0, true),
        (false, false, false, true, 0, false),
        (true, true, false, true, 0, false),
        (true, false, true, true, 0, false),
        (true, false, false, false, 0, false),
        (true, false, false, true, 2, false),
    ] {
        mob.collidable = collidable;
        mob.from_spawner = from_spawner;
        let chunk = mob.pose.chunk();
        let mut groups = HashMap::from([(chunk, vec![mob.clone()])]);
        let mut player = PlayerContact {
            id: 1,
            pos,
            body: super::motion::body([0.6, 1.8], pos),
            vehicle: riding.then_some(mob.id),
            team: None,
            rule: 0,
            owned: false,
            impulse: [0.; 3],
        };
        push_players(
            std::slice::from_mut(&mut player),
            &mut groups,
            EntityCollisionMode::OnlyPushablePlayersLarge,
            true,
            8,
            true,
            |_| ticking,
            |_| Some(("red", rule)),
        );
        let impulse = if allowed { 0.025f32 as f64 } else { 0. };
        assert_eq!(groups[&chunk][0].pose.motion, [-impulse, 0., 0.]);
        assert_eq!(player.impulse, [impulse, 0., 0.]);
    }
}

#[test]
fn paper_collision_budget_and_player_only_mode_limit_live_pushes() -> std::io::Result<()> {
    let key = ChunkPos::new(0, 0);
    let registry = crate::registry::terrain_registry(&[]);
    for (limit, only_players, expected) in [(0, false, 0), (1, false, 1), (8, true, 0)] {
        let cows = (1..=2)
            .map(|id| {
                let mut mob =
                    Mob::with_uuid(id, [id as u8; 16], Kind::Cow, Default::default(), false);
                mob.pose.pos = [0.125 * f64::from(id), 64., 0.];
                mob
            })
            .collect();
        let mut groups = HashMap::from([(key, cows)]);
        push_groups(
            &registry,
            &mut groups,
            EntityCollisionMode::Vanilla,
            false,
            0,
            limit,
            only_players,
            false,
            |_| true,
            |_, _, _| 0,
            |_, _| Ok(()),
        )?;
        assert_eq!(groups[&key][0].brain.collisions, expected);
        assert_eq!(groups[&key][0].pose.motion[0] < 0., expected != 0);
    }
    Ok(())
}
