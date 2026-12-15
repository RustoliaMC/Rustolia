//! Animal.setInLove fires only for an adult whose love timer has expired.
use super::*;

pub(super) struct Hook {
    callback: Option<LoveEvents>,
    retain: bool,
    owner: Arc<TickWorld>,
    entity_id: i32,
    offhand: bool,
    food: Item,
}

impl Hook {
    pub(super) fn capture(world: &World, request: &AnimalUse<'_>) -> Option<Self> {
        if !matches!(request.action, AnimalAction::Feed) {
            return None;
        }
        Self::food(world, request.actor.id, request.offhand, request.stack)
    }

    pub(super) fn food(world: &World, entity_id: i32, offhand: bool, stack: &Item) -> Option<Self> {
        let retain = world
            .mobs
            .get()
            .is_some_and(|sim| sim.breed_events.is_some() || sim.fertilize_events.is_some());
        if !retain && world.love_events.is_none() {
            return None;
        }
        Some(Self {
            callback: world.love_events.clone(),
            retain,
            owner: world.live.clone(),
            entity_id,
            offhand,
            food: stack.clone(),
        })
    }
}

pub(super) fn feed(hook: Option<Hook>, chunks: &Chunks, mob: &mut Mob, uuid: [u8; 16]) -> bool {
    if mob.kind == Kind::HappyGhast {
        return mob.feed(uuid);
    }
    if mob.turtle.as_ref().is_some_and(|t| t.has_egg) {
        return false;
    }
    let Some(hook) = hook.filter(|_| mob.age == 0 && mob.in_love <= 0) else {
        return mob.feed(uuid);
    };
    let Some(callback) = hook.callback else {
        if !mob.feed(uuid) {
            return false;
        }
        mob.brain.breed_item = Some(Arc::new(hook.food));
        return true;
    };
    let Some(entry) = chunks.get(&mob.pose.chunk()) else {
        return false;
    };
    // Release the chunk read lock before calling into the host. The caller
    // holds a detached mob until it commits the result on this owner.
    let chunk = entry.chunk.read().unwrap().clone();
    let food = hook.retain.then(|| Arc::new(hook.food.clone()));
    match callback(LoveEvent {
        uuid,
        entity_id: hook.entity_id,
        offhand: hook.offhand,
        food: hook.food,
        animal_id: mob.id,
        animal_uuid: mob.uuid,
        kind: mob.kind.id(),
        pose: mob.pose,
        health: mob.health,
        previous_ticks: mob.in_love,
        previous_cause: mob.love_cause,
        chunk,
        owner: hook.owner,
    }) {
        None => false,
        // The player still feeds the animal and hears the eating sound.
        Some(LoveReply::Cancel) => {
            mob.brain.breed_item = None;
            true
        }
        Some(LoveReply::Ticks(ticks)) => {
            if !mob.feed(uuid) {
                return false;
            }
            mob.in_love = ticks;
            mob.brain.breed_item = food;
            true
        }
    }
}
