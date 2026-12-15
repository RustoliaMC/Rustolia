//! Villager movement, social behavior, work, and raid reactions.

mod poi;
mod trade;
pub use poi::*;
pub use trade::*;

use std::collections::BTreeMap;

use super::*;
use movement::{has_no_blocks_above, visible_find};
use utility::look_at_entity;

struct CelebrateRaid {
    raid: Option<RaidId>,
}
impl BehaviorHooks for CelebrateRaid {
    fn check_start(&mut self, c: &mut Context<'_>) -> bool {
        self.raid = c.world.raid_at(c.block());
        self.raid
            .is_some_and(|id| c.world.raid_state(id) == RaidState::Victory)
            && has_no_blocks_above(c, c.block())
    }
    fn can_continue(&mut self, c: &mut Context<'_>) -> bool {
        self.raid
            .is_some_and(|id| c.world.raid_state(id) != RaidState::Stopped)
    }
    fn stop(&mut self, c: &mut Context<'_>) {
        self.raid = None;
        c.emit(Command::UpdateActivityFromSchedule);
    }
    fn tick(&mut self, c: &mut Context<'_>) {
        const COLORS: [u32; 16] = [
            0xf0f0f0, 0xeb8844, 0xc354cd, 0x6689d3, 0xdecf2a, 0x41cd34, 0xd88198, 0x434343,
            0xababab, 0x287697, 0x7b2fbe, 0x253192, 0x51301a, 0x3b511a, 0xb3312c, 0x1e1b1b,
        ];
        if c.random().below(100) == 0 {
            c.emit(Command::CelebrateSound);
        }
        if c.random().below(200) == 0 && has_no_blocks_above(c, c.block()) {
            let random = c.random();
            let color = COLORS[random.below(16) as usize];
            let flight = random.below(3) as u8;
            c.emit(Command::Firework {
                position: c.entity().eye(),
                color,
                flight,
            });
        }
    }
}
pub fn celebrate_villagers_survived_raid(duration: IntRange) -> impl BehaviorControl {
    Behavior::new(
        "CelebrateVillagersSurvivedRaid",
        [],
        duration,
        CelebrateRaid { raid: None },
    )
}

pub fn reset_raid_status() -> OneShot {
    BehaviorBuilder::checked("ResetRaidStatus", [], |c| {
        if c.world.level_random().below(20) != 0 {
            return false;
        }
        if c.world.raid_at(c.block()).is_none_or(|raid| {
            matches!(
                c.world.raid_state(raid),
                RaidState::Stopped | RaidState::Loss
            )
        }) {
            c.emit(Command::DefaultActivity("idle"));
            c.emit(Command::UpdateActivityFromSchedule);
        }
        true
    })
}
pub fn ring_bell() -> OneShot {
    BehaviorBuilder::checked("RingBell", [MEETING_POINT.present()], |c| {
        if c.world.level_random().float() <= 0.95 {
            return false;
        }
        if let Some(meeting) = c
            .memory
            .get(MEETING_POINT)
            .filter(|m| m.pos.distance_squared(c.block()) < 9. && c.world.block(m.pos).bell)
        {
            c.emit(Command::RingBell(meeting.pos));
        }
        true
    })
}
pub fn set_hidden_state(seconds: i32, close: i32) -> OneShot {
    let mut hidden = 0i32;
    let stay = seconds.wrapping_mul(20);
    BehaviorBuilder::checked(
        "SetHiddenState",
        [HIDING_PLACE.present(), HEARD_BELL_TIME.present()],
        move |c| {
            let (Some(hiding), Some(&heard)) =
                (c.memory.get(HIDING_PLACE), c.memory.get(HEARD_BELL_TIME))
            else {
                return false;
            };
            if hidden <= stay && heard.wrapping_add(300) > c.timestamp {
                if hiding.pos.distance_squared(c.block()) < f64::from(close).powi(2) {
                    hidden = hidden.saturating_add(1);
                }
            } else {
                c.memory.erase(HEARD_BELL_TIME);
                c.memory.erase(HIDING_PLACE);
                c.emit(Command::UpdateActivityFromSchedule);
                hidden = 0;
            }
            true
        },
    )
}

pub fn villager_calm_down() -> OneShot {
    BehaviorBuilder::checked(
        "VillagerCalmDown",
        [
            HURT_BY.registered(),
            HURT_BY_ENTITY.registered(),
            HOSTILE.registered(),
        ],
        |c| {
            if !c.memory.has(HURT_BY)
                && !c.memory.has(HOSTILE)
                && !c
                    .memory
                    .get(HURT_BY_ENTITY)
                    .is_some_and(|&id| c.distance_squared(id) <= 36.)
            {
                c.memory.erase(HURT_BY);
                c.memory.erase(HURT_BY_ENTITY);
                c.emit(Command::UpdateActivityFromSchedule);
            }
            true
        },
    )
}
struct PanicTrigger;
impl BehaviorHooks for PanicTrigger {
    fn can_continue(&mut self, c: &mut Context<'_>) -> bool {
        is_hurt(c) || has_hostile(c)
    }
    fn start(&mut self, c: &mut Context<'_>) {
        if is_hurt(c) || has_hostile(c) {
            if !c.world.is_activity_active(c.actor, "panic") {
                for key in [PATH.0, WALK.0, LOOK.0, BREED.0, INTERACTION.0] {
                    c.memory.erase_name(key);
                }
            }
            c.emit(Command::ActivateActivity("panic"));
        }
    }
    fn tick(&mut self, c: &mut Context<'_>) {
        if c.timestamp % 100 == 0 {
            c.emit(Command::SpawnGolemIfNeeded(c.timestamp, 3));
        }
    }
}
pub fn is_hurt(c: &Context<'_>) -> bool {
    c.memory.has(HURT_BY)
}
pub fn has_hostile(c: &Context<'_>) -> bool {
    c.memory.has(HOSTILE)
}
pub fn villager_panic_trigger() -> impl BehaviorControl {
    Behavior::new("VillagerPanicTrigger", [], DEFAULT_DURATION, PanicTrigger)
}

pub fn go_to_closest_village(speed: f32, close: i32) -> OneShot {
    BehaviorBuilder::checked("GoToClosestVillage", [WALK.absent()], move |c| {
        if c.world.is_village(c.block()) {
            return false;
        }
        let distance = c.world.sections_to_village(c.block().section());
        let mut target = None;
        for _ in 0..5 {
            if let Some(pos) = c.random_position(RandomPosition::LandVillage {
                horizontal: 15,
                vertical: 7,
            }) {
                let closer = c.world.sections_to_village(pos.block().section());
                if closer <= distance {
                    target = Some(pos);
                }
                if closer < distance {
                    break;
                }
            }
        }
        if let Some(pos) = target {
            c.memory.set(WALK, WalkTarget::new(pos, speed, close));
        }
        true
    })
}
pub fn village_bound_random_stroll(speed: f32, horizontal: i32, vertical: i32) -> OneShot {
    BehaviorBuilder::checked("VillageBoundRandomStroll", [WALK.absent()], move |c| {
        let block = c.block();
        let section = block.section();
        let closest = if c.world.is_village(block) {
            section
        } else {
            utility::find_section_closest_to_village(c.world, section, 2)
        };
        let request = if closest == section {
            RandomPosition::Land {
                horizontal,
                vertical,
            }
        } else {
            RandomPosition::Towards {
                horizontal,
                vertical,
                target: closest.section_center().bottom_center(),
            }
        };
        let position = c.random_position(request);
        c.memory
            .set_or_erase(WALK, position.map(|p| WalkTarget::new(p, speed, 0)));
        true
    })
}
pub fn socialize_at_bell() -> OneShot {
    BehaviorBuilder::checked(
        "SocializeAtBell",
        [
            WALK.registered(),
            LOOK.registered(),
            MEETING_POINT.present(),
            VISIBLE.present(),
            INTERACTION.absent(),
        ],
        |c| {
            let Some(&meeting) = c.memory.get(MEETING_POINT) else {
                return false;
            };
            if c.world.level_random().below(100) != 0
                || meeting.dimension != c.entity().dimension
                || meeting.pos.center().distance_squared(c.position()) >= 16.
                || visible_find(c, |_, entity| entity.kind == "villager").is_none()
            {
                return false;
            }
            if let Some(id) = visible_find(c, |id, entity| {
                entity.kind == "villager" && c.distance_squared(id) <= 32.
            }) {
                c.memory.set(INTERACTION, id);
                look_at_entity(c.memory, id);
                c.memory
                    .set(WALK, WalkTarget::new(EntityTracker::new(id, false), 0.3, 1));
            }
            true
        },
    )
}
pub fn play_tag_with_other_kids() -> OneShot {
    BehaviorBuilder::checked(
        "PlayTagWithOtherKids",
        [
            VISIBLE_BABIES.present(),
            WALK.absent(),
            LOOK.registered(),
            INTERACTION.registered(),
        ],
        |c| {
            if c.world.level_random().below(10) != 0 {
                return false;
            }
            let Some(friends) = c.memory.get(VISIBLE_BABIES) else {
                return false;
            };
            let mut chasers = BTreeMap::new();
            for &friend in friends {
                if let Some(&target) = c
                    .world
                    .brain(friend)
                    .and_then(|brain| brain.get(INTERACTION))
                {
                    *chasers.entry(target).or_insert(0) += 1;
                }
            }
            if chasers.contains_key(&c.actor) {
                for _ in 0..10 {
                    if let Some(pos) = c
                        .random_position(RandomPosition::Land {
                            horizontal: 20,
                            vertical: 8,
                        })
                        .filter(|p| c.world.is_village(p.block()))
                    {
                        c.memory.set(WALK, WalkTarget::new(pos, 0.6, 0));
                        break;
                    }
                }
            } else if let Some(id) = chasers
                .into_iter()
                .filter(|&(_, n)| n <= 5)
                .min_by_key(|&(_, n)| n)
                .map(|(id, _)| id)
                .or_else(|| friends.first().copied())
            {
                c.memory.set(INTERACTION, id);
                look_at_entity(c.memory, id);
                c.memory
                    .set(WALK, WalkTarget::new(EntityTracker::new(id, false), 0.6, 1));
            }
            true
        },
    )
}

struct JumpOnBed {
    speed: f32,
    bed: Option<BlockPos>,
    travel: i32,
    jumps: i32,
    cooldown: i32,
}
fn jumpable(c: &Context<'_>, pos: BlockPos) -> bool {
    c.world.owns_block(pos) && c.world.block_in_tag(pos, "jumpable_bed")
}
fn on_or_over_bed(c: &Context<'_>) -> bool {
    jumpable(c, c.block()) || jumpable(c, c.block().below())
}
impl BehaviorHooks for JumpOnBed {
    fn check_start(&mut self, c: &mut Context<'_>) -> bool {
        c.entity().baby && (on_or_over_bed(c) || c.memory.has(BED))
    }
    fn start(&mut self, c: &mut Context<'_>) {
        if let Some(&bed) = c.memory.get(BED) {
            self.bed = Some(bed);
            self.travel = 100;
            self.jumps = 3 + c.world.level_random().below(4) as i32;
            self.cooldown = 0;
            c.memory.set(WALK, WalkTarget::new(bed, self.speed, 0));
        }
    }
    fn can_continue(&mut self, c: &mut Context<'_>) -> bool {
        c.entity().baby
            && self.bed.is_some_and(|bed| jumpable(c, bed))
            && if on_or_over_bed(c) {
                self.jumps > 0
            } else {
                self.travel > 0
            }
    }
    fn tick(&mut self, c: &mut Context<'_>) {
        if !on_or_over_bed(c) {
            self.travel -= 1;
        } else if self.cooldown > 0 {
            self.cooldown -= 1;
        } else if jumpable(c, c.block()) {
            c.emit(Command::Jump);
            self.jumps -= 1;
            self.cooldown = 5;
        }
    }
    fn stop(&mut self, _: &mut Context<'_>) {
        self.bed = None;
        self.travel = 0;
        self.jumps = 0;
        self.cooldown = 0;
    }
}
pub fn jump_on_bed(speed: f32) -> impl BehaviorControl {
    Behavior::new(
        "JumpOnBed",
        [BED.present(), WALK.absent()],
        DEFAULT_DURATION,
        JumpOnBed {
            speed,
            bed: None,
            travel: 0,
            jumps: 0,
            cooldown: 0,
        },
    )
    .without_timeout()
}

struct Bonemeal {
    next: Tick,
    last: Tick,
    worked: i32,
    crop: Option<BlockPos>,
}
impl Bonemeal {
    fn pick(c: &mut Context<'_>) -> Option<BlockPos> {
        let center = c.block();
        let mut count = 0;
        let mut crop = None;
        for x in -1..=1 {
            for y in -1..=1 {
                for z in -1..=1 {
                    let pos = center.offset(x, y, z);
                    if c.world.block(pos).immature_crop {
                        count += 1;
                        if c.world.level_random().below(count) == 0 {
                            crop = Some(pos);
                        }
                    }
                }
            }
        }
        crop
    }
    fn set_target(&self, c: &mut Context<'_>) {
        if let Some(pos) = self.crop {
            c.memory.set(LOOK, pos.into());
            c.memory.set(WALK, WalkTarget::new(pos, 0.5, 1));
        }
    }
}
impl BehaviorHooks for Bonemeal {
    fn check_start(&mut self, c: &mut Context<'_>) -> bool {
        let ticks = c.entity().tick_count;
        if ticks % 10 != 0
            || (self.last != 0 && self.last.wrapping_add(160) > ticks)
            || !c
                .world
                .inventory(c.actor)
                .iter()
                .any(|item| item.item == "bone_meal" && item.count > 0)
        {
            return false;
        }
        self.crop = Self::pick(c);
        self.crop.is_some()
    }
    fn start(&mut self, c: &mut Context<'_>) {
        self.set_target(c);
        c.emit(Command::ShowMainHand(Some(ItemStack {
            item: "bone_meal",
            count: 1,
            max_stack: 64,
            villager_food: false,
        })));
        self.next = c.timestamp;
        self.worked = 0;
    }
    fn can_continue(&mut self, _: &mut Context<'_>) -> bool {
        self.worked < 80 && self.crop.is_some()
    }
    fn tick(&mut self, c: &mut Context<'_>) {
        let Some(pos) = self.crop.filter(|pos| {
            c.timestamp >= self.next && pos.center().distance_squared(c.position()) < 1.
        }) else {
            return;
        };
        if let Some(slot) = c
            .world
            .inventory(c.actor)
            .iter()
            .position(|item| item.item == "bone_meal" && item.count > 0)
        {
            if c.world.grow_crop(c.actor, slot, pos) {
                c.emit(Command::PlantGrowth(pos, 15));
                self.crop = Self::pick(c);
                self.set_target(c);
                self.next = c.timestamp.wrapping_add(40);
            }
        }
        self.worked += 1;
    }
    fn stop(&mut self, c: &mut Context<'_>) {
        c.emit(Command::ShowMainHand(None));
        self.last = c.entity().tick_count;
    }
}
pub fn use_bonemeal() -> impl BehaviorControl {
    Behavior::new(
        "UseBonemeal",
        [LOOK.absent(), WALK.absent()],
        DEFAULT_DURATION,
        Bonemeal {
            next: 0,
            last: 0,
            worked: 0,
            crop: None,
        },
    )
}
