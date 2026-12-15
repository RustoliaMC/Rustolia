use super::*;

pub fn update_activity_from_schedule() -> OneShot {
    BehaviorBuilder::checked("UpdateActivityFromSchedule", [], |c| {
        c.emit(Command::UpdateActivityFromSchedule);
        true
    })
}
pub fn copy_memory_with_expiry<T: Clone + 'static>(
    source: MemoryKey<T>,
    target: MemoryKey<T>,
    duration: IntRange,
    predicate: impl Fn(&Context<'_>) -> bool + 'static,
) -> OneShot {
    BehaviorBuilder::present(source)
        .group(BehaviorBuilder::absent(target))
        .apply("CopyMemoryWithExpiry", move |(source, target), c| {
            if !predicate(c) {
                return false;
            }
            let Some(value) = source.value().cloned() else {
                return false;
            };
            target.set_with_expiry(
                c.memory,
                value,
                i64::from(duration.sample(c.world.level_random())),
            );
            true
        })
}
pub fn erase_memory_if<T: 'static>(
    key: MemoryKey<T>,
    predicate: impl Fn(&Context<'_>) -> bool + 'static,
) -> OneShot {
    BehaviorBuilder::checked("EraseMemoryIf", [key.present()], move |c| {
        if !predicate(c) {
            return false;
        }
        c.memory.erase(key);
        true
    })
}
struct CountDown(MemoryKey<i32>);
impl BehaviorHooks for CountDown {
    fn can_continue(&mut self, c: &mut Context<'_>) -> bool {
        c.memory.get(self.0).is_some_and(|&n| n > 0)
    }
    fn tick(&mut self, c: &mut Context<'_>) {
        if let Some(&n) = c.memory.get(self.0) {
            c.memory.set(self.0, n.saturating_sub(1));
        }
    }
    fn stop(&mut self, c: &mut Context<'_>) {
        c.memory.erase(self.0);
    }
}
pub fn count_down_cooldown_ticks(memory: MemoryKey<i32>) -> impl BehaviorControl {
    Behavior::new(
        "CountDownCooldownTicks",
        [memory.present()],
        DEFAULT_DURATION,
        CountDown(memory),
    )
    .without_timeout()
}

pub fn look_at_entity(memory: &mut Memories, target: EntityId) {
    memory.set(LOOK, EntityTracker::new(target, true).into());
}
pub fn walk_and_look(
    c: &mut Context<'_>,
    target: impl Into<PositionTracker>,
    speed: f32,
    close: i32,
) {
    let target = target.into();
    if target
        .current_block_position(c.world)
        .is_some_and(|pos| c.world.owns_block(pos))
    {
        c.memory.set(LOOK, target);
        c.memory.set(WALK, WalkTarget::new(target, speed, close));
    }
}
pub fn lock_gaze_and_walk_to_each_other(
    c: &mut Context<'_>,
    other: EntityId,
    speed: f32,
    close: i32,
) {
    look_at_entity(c.memory, other);
    let actor_target = EntityTracker::new(c.actor, true);
    let owned = c.world.owns_block(c.block());
    if let Some(memory) = c.world.brain_mut(other) {
        look_at_entity(memory, c.actor);
        if owned {
            memory.set(WALK, WalkTarget::new(actor_target, speed, close));
        }
    }
    walk_and_look(c, EntityTracker::new(other, true), speed, close);
}
pub fn target_is_valid(c: &Context<'_>, key: MemoryKey<EntityId>, kind: &str) -> bool {
    c.memory.get(key).is_some_and(|&id| {
        c.visible(id)
            && c.world
                .entity(id)
                .is_some_and(|e| e.alive && e.kind == kind)
    })
}
pub fn is_within_attack_range(c: &Context<'_>, target: EntityId, margin: i32) -> bool {
    c.entity().projectile_range.map_or_else(
        || c.world.melee_range(c.actor, target),
        |r| c.closer_than(target, f64::from(r.wrapping_sub(margin))),
    )
}
pub fn other_target_much_farther(c: &Context<'_>, target: EntityId, margin: f64) -> bool {
    c.memory.get(ATTACK).is_some_and(|&current| {
        c.distance_squared(target) > c.distance_squared(current) + margin * margin
    })
}
pub fn nearest_target(c: &Context<'_>, first: Option<EntityId>, second: EntityId) -> EntityId {
    first
        .filter(|&id| c.distance_squared(id) < c.distance_squared(second))
        .unwrap_or(second)
}
pub fn living_entity_from_uuid_memory(c: &Context<'_>, key: MemoryKey<u128>) -> Option<EntityId> {
    let id = c.world.entity_by_uuid(*c.memory.get(key)?)?;
    c.world.entity(id).filter(|e| e.living).map(|_| id)
}
pub fn random_swimmable_position(
    c: &mut Context<'_>,
    horizontal: i32,
    vertical: i32,
) -> Option<Vec3> {
    for attempt in 0..=10 {
        let position = c.random_position(RandomPosition::Default {
            horizontal,
            vertical,
        })?;
        if attempt == 10 || c.world.block(position.block()).water_pathfindable {
            return Some(position);
        }
    }
    None
}
pub fn is_breeding(c: &Context<'_>) -> bool {
    c.memory.has(BREED)
}
pub fn entity_is_visible(c: &Context<'_>, target: EntityId) -> bool {
    c.visible(target)
}
pub fn can_see(c: &Context<'_>, target: EntityId) -> bool {
    c.visible(target)
}
pub fn throw_item(c: &mut Context<'_>, item: ItemStack, target: Vec3) {
    let power = f64::from(0.3f32);
    throw_item_with_velocity(c, item, target, Vec3::new(power, power, power), power);
}
pub fn throw_item_with_velocity(
    c: &mut Context<'_>,
    item: ItemStack,
    target: Vec3,
    scale: Vec3,
    hand_offset: f64,
) {
    if item.count == 0 {
        return;
    }
    let body = c.entity();
    let vector = (target - body.position).normalized();
    c.emit(Command::ThrowItem {
        item,
        position: body.eye() - Vec3::new(0., hand_offset, 0.),
        velocity: Vec3::new(vector.x * scale.x, vector.y * scale.y, vector.z * scale.z),
        pickup_delay: 10,
    });
}
pub fn find_section_closest_to_village(
    world: &dyn World,
    center: BlockPos,
    radius: i32,
) -> BlockPos {
    let mut best = center;
    let mut distance = world.sections_to_village(center);
    for x in -radius..=radius {
        for z in -radius..=radius {
            for y in -radius..=radius {
                let candidate = center.offset(x, y, z);
                let score = world.sections_to_village(candidate);
                if score < distance {
                    best = candidate;
                    distance = score;
                }
            }
        }
    }
    best
}
