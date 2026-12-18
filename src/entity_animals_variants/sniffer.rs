//! Sniffer entity state, explored-position memory and brain behaviors.

use super::{BlockPos, Dimensions, RandomSource, Sound};
use std::collections::VecDeque;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
#[repr(u8)]
pub enum State {
    #[default]
    Idling,
    FeelingHappy,
    Scenting,
    Sniffing,
    Searching,
    Digging,
    Rising,
}

impl State {
    pub const ALL: [Self; 7] = [
        Self::Idling,
        Self::FeelingHappy,
        Self::Scenting,
        Self::Sniffing,
        Self::Searching,
        Self::Digging,
        Self::Rising,
    ];
    pub const fn id(self) -> u8 {
        self as u8
    }

    pub fn by_id(id: i32) -> Self {
        usize::try_from(id)
            .ok()
            .and_then(|id| Self::ALL.get(id))
            .copied()
            .unwrap_or_default()
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct GlobalPos {
    pub dimension: String,
    pub pos: BlockPos,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Event {
    Sound(Sound),
    DiggingSound,
    RefreshDimensions,
    DropLoot {
        table: &'static str,
        at: BlockPos,
    },
    DigParticles {
        at: BlockPos,
        count: u8,
    },
    LocalBlockHit {
        at: BlockPos,
        volume: f32,
        pitch: f32,
    },
    EntityAction(BlockPos),
}

pub trait DigWorld {
    fn dimension(&self) -> &str;
    fn inside_world_border(&self, pos: BlockPos) -> bool;
    fn is_diggable(&self, pos: BlockPos) -> bool;
    fn can_reach(&self, pos: BlockPos, accuracy: u8) -> bool;
    fn random_land_position(
        &mut self,
        horizontal_range: i32,
        vertical_range: i32,
    ) -> Option<BlockPos>;

    /// Canvas ignores explored locations when their region is owned by a different tick thread.
    fn owns_explored_position(&self, _pos: &GlobalPos) -> bool {
        true
    }
}

fn below([x, y, z]: BlockPos) -> BlockPos {
    [x, y.saturating_sub(1), z]
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Conditions {
    pub tempted: bool,
    pub panicking: bool,
    pub in_water: bool,
    pub in_love: bool,
    pub on_ground: bool,
    pub passenger: bool,
    pub leashed: bool,
}

impl Conditions {
    pub fn can_sniff(self) -> bool {
        self.on_ground
            && !self.tempted
            && !self.panicking
            && !self.in_water
            && !self.in_love
            && !self.passenger
            && !self.leashed
    }
}

#[derive(Clone, Debug, Default)]
pub struct Sniffer {
    pub baby: bool,
    state: State,
    state_since: u64,
    drop_seed_at: Option<u64>,
    explored: VecDeque<GlobalPos>,
}

impl Sniffer {
    pub const MOVEMENT_SPEED: f64 = 0.1_f32 as f64;
    pub const MAX_HEALTH: f64 = 14.0;
    pub const BABY_START_AGE: i32 = -48_000;
    pub const MAX_EXPLORED: usize = 20;
    pub const FOOD_TAG: &str = "minecraft:sniffer_food";
    pub const DIGGABLE_BLOCK_TAG: &str = "minecraft:sniffer_diggable_block";
    pub const EXPLORED_MEMORY: &str = "minecraft:sniffer_explored_positions";
    pub const DIGGING_LOOT: &str = "minecraft:gameplay/sniffer_digging";
    pub const HEAD_YAW_LIMIT: u8 = 50;
    pub const CAN_FLOAT: bool = true;
    pub const CAUTIOUS_DAMAGE_MALUS: f32 = -1.0;
    pub const ON_POWDER_SNOW_MALUS: f32 = -1.0;

    pub fn die(&mut self, tick: u64, events: &mut Vec<Event>) {
        self.transition_to(State::Idling, tick, events);
    }

    pub fn jump_forward_impulse(speed_modifier: f64, horizontal_speed_squared: f64) -> Option<f32> {
        (speed_modifier > 0.0 && horizontal_speed_squared < 0.01).then_some(0.1)
    }

    pub const QUAD_LEASH_OFFSETS: [f64; 4] = [-0.01, 0.63, 0.38, 1.15];

    pub fn state(&self) -> State {
        self.state
    }

    pub(crate) fn seed_drop_tick(&self) -> i32 {
        self.drop_seed_at.unwrap_or(0) as i32
    }
    pub fn is_searching(&self) -> bool {
        self.state == State::Searching
    }
    pub fn can_play_digging_sound(&self) -> bool {
        matches!(self.state, State::Digging | State::Searching)
    }

    pub fn ambient_sound(&self) -> Option<&'static str> {
        (!self.can_play_digging_sound()).then_some("minecraft:entity.sniffer.idle")
    }

    pub const HURT_SOUND: &str = "minecraft:entity.sniffer.hurt";
    pub const DEATH_SOUND: &str = "minecraft:entity.sniffer.death";
    pub const STEP_SOUND: Sound = Sound::new("minecraft:entity.sniffer.step", 0.15, 1.0);

    pub fn eating_sound(random_float: f32) -> Sound {
        Sound::new(
            "minecraft:entity.sniffer.eat",
            1.0,
            0.8 + random_float * (1.2 - 0.8),
        )
    }

    pub fn breeding_egg(
        fertilize_allowed: bool,
        first_float: f32,
        second_float: f32,
    ) -> Option<(&'static str, Sound)> {
        fertilize_allowed.then_some((
            "minecraft:sniffer_egg",
            Sound::new(
                "minecraft:block.sniffer_egg.plop",
                1.0,
                (first_float - second_float) * 0.2 + 0.5,
            ),
        ))
    }

    pub fn water_pathfinding_malus(
        pathfinding_started: bool,
        on_fire: bool,
        in_water: bool,
    ) -> f32 {
        if pathfinding_started && (on_fire || in_water) {
            0.0
        } else {
            -1.0
        }
    }

    pub fn head_block(position: [f64; 3], forward: [f64; 3]) -> BlockPos {
        [
            (position[0] + forward[0] * 2.25).floor() as i32,
            (position[1] + f64::from(0.2_f32)).floor() as i32,
            (position[2] + forward[2] * 2.25).floor() as i32,
        ]
    }

    pub fn dimensions(&self, age_scale: f32) -> Dimensions {
        let digging = self.state == State::Digging;
        Dimensions {
            width: 1.9 * age_scale,
            height: (if digging { 1.75 - 0.4 } else { 1.75 }) * age_scale,
            eye_height: (if digging { 0.81 } else { 1.05 }) * age_scale,
            passenger_y: Some((if digging { 1.75 - 0.4 } else { 2.09375 }) * age_scale),
        }
    }

    pub fn can_mate(&self, partner: &Self, base_can_mate: bool) -> bool {
        let ready = |state| matches!(state, State::Idling | State::Scenting | State::FeelingHappy);
        base_can_mate && ready(self.state) && ready(partner.state)
    }

    pub fn transition_to(&mut self, state: State, tick: u64, events: &mut Vec<Event>) {
        let sound = match state {
            State::FeelingHappy => Some(("minecraft:entity.sniffer.happy", 1.0)),
            State::Scenting => Some((
                "minecraft:entity.sniffer.scenting",
                if self.baby { 1.3 } else { 1.0 },
            )),
            State::Sniffing => Some(("minecraft:entity.sniffer.sniffing", 1.0)),
            State::Rising => Some(("minecraft:entity.sniffer.digging_stop", 1.0)),
            _ => None,
        };
        if let Some((id, pitch)) = sound.filter(|_| state != State::Scenting) {
            events.push(Event::Sound(Sound::new(id, 1.0, pitch)));
        }
        if self.state != state {
            self.state = state;
            self.state_since = tick;
            events.push(Event::RefreshDimensions);
        }
        if let Some((id, pitch)) = sound.filter(|_| state == State::Scenting) {
            events.push(Event::Sound(Sound::new(id, 1.0, pitch)));
        }
        self.drop_seed_at = if state == State::Digging {
            events.push(Event::DiggingSound);
            tick.checked_add(120)
        } else {
            None
        };
    }

    pub fn tick_effects(
        &mut self,
        tick: u64,
        head: BlockPos,
        client: bool,
        block_visible: bool,
        events: &mut Vec<Event>,
    ) {
        if self.is_searching() && client && tick.is_multiple_of(20) {
            events.push(Event::Sound(Sound::new(
                "minecraft:entity.sniffer.searching",
                1.0,
                1.0,
            )));
        }
        if self.state != State::Digging {
            return;
        }
        let elapsed = tick.saturating_sub(self.state_since);
        if (35..120).contains(&elapsed) && block_visible {
            events.push(Event::DigParticles {
                at: head,
                count: 30,
            });
            if tick.is_multiple_of(10) {
                events.push(Event::LocalBlockHit {
                    at: below(head),
                    volume: 0.5,
                    pitch: 0.5,
                });
            }
        }
        if tick.is_multiple_of(10) {
            events.push(Event::EntityAction(head));
        }
        if !client && self.drop_seed_at == Some(tick) {
            self.drop_seed_at = None;
            events.push(Event::DropLoot {
                table: Self::DIGGING_LOOT,
                at: head,
            });
            events.push(Event::Sound(Sound::new(
                "minecraft:entity.sniffer.drop_seed",
                1.0,
                1.0,
            )));
        }
    }

    pub fn explored_positions(&self) -> impl ExactSizeIterator<Item = &GlobalPos> {
        self.explored.iter()
    }

    pub fn restore_explored_positions(&mut self, saved: impl IntoIterator<Item = GlobalPos>) {
        self.explored = saved.into_iter().take(Self::MAX_EXPLORED).collect();
    }

    pub fn store_explored_position(&mut self, dimension: &str, pos: BlockPos) {
        self.explored.push_front(GlobalPos {
            dimension: dimension.into(),
            pos,
        });
        self.explored.truncate(Self::MAX_EXPLORED);
    }

    pub fn on_digging_complete(&mut self, success: bool, dimension: &str, on_pos: BlockPos) {
        if success {
            self.store_explored_position(dimension, on_pos);
        }
    }

    pub fn can_dig_at(&self, world: &impl DigWorld, pos: BlockPos) -> bool {
        world.is_diggable(pos)
            && !self.explored.iter().any(|entry| {
                entry.pos == pos
                    && entry.dimension == world.dimension()
                    && world.owns_explored_position(entry)
            })
            && world.can_reach(pos, 1)
    }

    pub fn can_dig(&self, world: &impl DigWorld, conditions: Conditions, head: BlockPos) -> bool {
        conditions.on_ground
            && !conditions.panicking
            && !conditions.tempted
            && !self.baby
            && !conditions.in_water
            && !conditions.passenger
            && self.can_dig_at(world, below(head))
    }

    pub fn calculate_dig_position(&self, world: &mut impl DigWorld) -> Option<BlockPos> {
        for distance in [10, 12, 14, 16, 18] {
            if let Some(pos) = world.random_land_position(distance, 3)
                && world.inside_world_border(pos)
                && self.can_dig_at(world, below(pos))
            {
                return Some(below(pos));
            }
        }
        None
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Activity {
    Dig,
    Sniff,
    #[default]
    Idle,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct WalkTarget {
    pub pos: BlockPos,
    pub speed: f32,
    pub close_enough: u8,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum IdleBehavior {
    WalkFromLookTarget,
    Scent,
    Sniff,
    LookAtPlayer,
    Stroll,
    DoNothing,
}

pub trait AiWorld: DigWorld {
    /// Attempt one of the generic idle behaviors using the caller's navigation and sensors.
    fn try_idle_behavior(
        &mut self,
        behavior: IdleBehavior,
        speed: f32,
        distance: u8,
        walk_target: &mut Option<WalkTarget>,
    ) -> bool;
}

#[derive(Clone, Copy, Debug, Default)]
pub struct AiInput {
    pub conditions: Conditions,
    pub head: BlockPos,
    pub on_pos: BlockPos,
    pub breed_target: bool,
    pub panic_started: bool,
    pub breeding_started: bool,
    pub temptation_started: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Running {
    Scenting,
    Sniffing,
    Searching,
    Digging,
    Rising,
    Happy,
    Waiting,
}

#[derive(Clone, Debug, Default)]
pub struct SnifferAi {
    pub activity: Activity,
    pub walk_target: Option<WalkTarget>,
    pub sniffing_target: Option<BlockPos>,
    pub digging: bool,
    pub happy: bool,
    pub sniff_cooldown_until: Option<u64>,
    running: Option<(Running, u64)>,
    idle_order: Option<[(IdleBehavior, u8); 6]>,
}

impl SnifferAi {
    pub const SENSORS: [&str; 4] = [
        "nearest_living_entities",
        "hurt_by",
        "nearest_players",
        "food_temptations",
    ];
    pub const SWIM_CHANCE: f32 = 0.8;
    pub const PANIC_SPEED: f32 = 2.0;
    pub const TRAVEL_SPEED: f32 = 1.25;
    pub const MOVE_SINK_RETRY_TICKS: (u32, u32) = (500, 700);
    pub const LOOK_SINK_ANGLE: (u8, u8) = (45, 90);
    pub const SNIFF_COOLDOWN_TICKS: u64 = 9600;
    pub const IDLE_CHOICES: [(IdleBehavior, u8); 6] = [
        (IdleBehavior::WalkFromLookTarget, 2),
        (IdleBehavior::Scent, 1),
        (IdleBehavior::Sniff, 1),
        (IdleBehavior::LookAtPlayer, 1),
        (IdleBehavior::Stroll, 1),
        (IdleBehavior::DoNothing, 2),
    ];

    pub fn temptation_distance(baby: bool) -> f64 {
        if baby { 2.5 } else { 3.5 }
    }

    pub fn update_activity(&mut self, panicking: bool) {
        if !panicking && self.walk_target.is_none() && self.digging {
            self.activity = Activity::Dig;
        } else if !panicking && self.walk_target.is_some() && self.sniffing_target.is_some() {
            self.activity = Activity::Sniff;
        } else if !self.digging {
            self.activity = Activity::Idle;
        }
    }

    pub fn reset_sniffing(&mut self, sniffer: &mut Sniffer, tick: u64, events: &mut Vec<Event>) {
        self.digging = false;
        self.sniffing_target = None;
        sniffer.transition_to(State::Idling, tick, events);
    }

    fn start(&mut self, kind: Running, tick: u64, duration: u64) {
        self.running = Some((kind, tick.saturating_add(duration)));
    }

    fn try_start_idle(
        &mut self,
        sniffer: &mut Sniffer,
        tick: u64,
        input: AiInput,
        world: &mut impl AiWorld,
        random: &mut impl RandomSource,
        events: &mut Vec<Event>,
    ) {
        if self.happy {
            self.start(Running::Happy, tick, sample(random, 40, 100));
            sniffer.transition_to(State::FeelingHappy, tick, events);
            return;
        }
        let mut choices = self
            .idle_order
            .unwrap_or(Self::IDLE_CHOICES)
            .map(|(choice, weight)| {
                let uniform = random.index(1 << 24) as f32 / (1 << 24) as f32;
                (
                    (choice, weight),
                    -f64::from(uniform).powf(f64::from(1.0 / f32::from(weight))),
                )
            });
        choices.sort_by(|a, b| a.1.total_cmp(&b.1));
        self.idle_order = Some(choices.map(|(entry, _)| entry));
        for ((choice, _), _) in choices {
            match choice {
                IdleBehavior::Scent
                    if !input.conditions.panicking
                        && !input.conditions.tempted
                        && !self.digging
                        && self.sniffing_target.is_none()
                        && !input.breed_target =>
                {
                    self.start(Running::Scenting, tick, sample(random, 40, 80));
                    sniffer.transition_to(State::Scenting, tick, events);
                    break;
                }
                IdleBehavior::Sniff
                    if self.walk_target.is_none()
                        && self.sniffing_target.is_none()
                        && self.sniff_cooldown_until.is_none()
                        && !sniffer.baby
                        && input.conditions.can_sniff() =>
                {
                    self.start(Running::Sniffing, tick, sample(random, 40, 80));
                    sniffer.transition_to(State::Sniffing, tick, events);
                    break;
                }
                IdleBehavior::DoNothing => {
                    self.start(Running::Waiting, tick, sample(random, 5, 20));
                    break;
                }
                IdleBehavior::WalkFromLookTarget | IdleBehavior::Stroll
                    if self.walk_target.is_none() =>
                {
                    let distance = if choice == IdleBehavior::WalkFromLookTarget {
                        3
                    } else {
                        0
                    };
                    if world.try_idle_behavior(choice, 1.0, distance, &mut self.walk_target) {
                        break;
                    }
                }
                IdleBehavior::LookAtPlayer
                    if world.try_idle_behavior(choice, 0.0, 6, &mut self.walk_target) =>
                {
                    break;
                }
                _ => {}
            }
        }
    }

    /// Step the sniffer-specific brain. The caller updates navigation and generic
    /// behavior memories before calling, and applies the returned entity events.
    pub fn tick(
        &mut self,
        sniffer: &mut Sniffer,
        tick: u64,
        input: AiInput,
        world: &mut impl AiWorld,
        random: &mut impl RandomSource,
    ) -> Vec<Event> {
        let mut events = Vec::new();
        if self.sniff_cooldown_until.is_some_and(|until| tick > until) {
            self.sniff_cooldown_until = None;
        }
        if input.panic_started || input.breeding_started || input.temptation_started {
            self.reset_sniffing(sniffer, tick, &mut events);
        }
        let can_sniff = input.conditions.can_sniff();
        if self.running.is_none() {
            match self.activity {
                Activity::Dig
                    if self.digging
                        && self.walk_target.is_none()
                        && !input.conditions.panicking =>
                {
                    if self.sniff_cooldown_until.is_some() {
                        self.start(Running::Rising, tick, 40);
                        sniffer.transition_to(State::Rising, tick, &mut events);
                    } else if can_sniff {
                        self.start(Running::Digging, tick, sample(random, 160, 180));
                        sniffer.transition_to(State::Digging, tick, &mut events);
                    }
                }
                Activity::Sniff
                    if can_sniff
                        && self.sniffing_target.is_some()
                        && self.walk_target.is_some() =>
                {
                    self.start(Running::Searching, tick, 600);
                    sniffer.transition_to(State::Searching, tick, &mut events);
                }
                Activity::Idle if !self.digging => {
                    self.try_start_idle(sniffer, tick, input, world, random, &mut events)
                }
                _ => {}
            }
        }
        if let Some((running, end)) = self.running {
            let timed_out = tick > end;
            let can_dig =
                |sniffer: &Sniffer, world: &_| sniffer.can_dig(world, input.conditions, input.head);
            let continue_running = !timed_out
                && match running {
                    Running::Sniffing => can_sniff,
                    Running::Searching => {
                        can_sniff
                            && self.sniffing_target.is_some()
                            && self.sniffing_target == self.walk_target.map(|target| target.pos)
                    }
                    Running::Digging => {
                        self.digging && !input.conditions.in_love && can_dig(sniffer, world)
                    }
                    Running::Rising => self.digging,
                    _ => true,
                };
            if !continue_running {
                self.running = None;
                match running {
                    Running::Scenting => sniffer.transition_to(State::Idling, tick, &mut events),
                    Running::Happy => {
                        sniffer.transition_to(State::Idling, tick, &mut events);
                        self.happy = false;
                    }
                    Running::Sniffing => {
                        sniffer.transition_to(State::Idling, tick, &mut events);
                        if timed_out && let Some(pos) = sniffer.calculate_dig_position(world) {
                            self.sniffing_target = Some(pos);
                            self.walk_target = Some(WalkTarget {
                                pos,
                                speed: Self::TRAVEL_SPEED,
                                close_enough: 0,
                            });
                        }
                    }
                    Running::Searching => {
                        if !timed_out && !can_sniff {
                            sniffer.transition_to(State::Idling, tick, &mut events);
                        }
                        if can_dig(sniffer, world) && can_sniff {
                            self.digging = true;
                        }
                        self.walk_target = None;
                        self.sniffing_target = None;
                    }
                    Running::Digging => {
                        if timed_out {
                            self.sniff_cooldown_until =
                                Some(tick.saturating_add(Self::SNIFF_COOLDOWN_TICKS));
                        } else {
                            self.reset_sniffing(sniffer, tick, &mut events);
                        }
                    }
                    Running::Rising => {
                        sniffer.transition_to(State::Idling, tick, &mut events);
                        sniffer.on_digging_complete(timed_out, world.dimension(), input.on_pos);
                        self.digging = false;
                        self.happy = true;
                    }
                    Running::Waiting => {}
                }
            }
        }
        self.update_activity(input.conditions.panicking);
        events
    }
}

fn sample(random: &mut impl RandomSource, min: u64, max: u64) -> u64 {
    let count = (max - min + 1) as usize;
    min + random.index(count).min(count - 1) as u64
}
