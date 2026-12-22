//! Runtime activity and particle sequences. Only the villager's long-lived
//! Brain memories belong in its entity data.
#[derive(Clone, Debug, Default)]
pub(crate) struct VillagerAi {
    pub sleeping: Option<[i32; 3]>,
    pub speed: f64,
    pub happy: u32,
    pub unhappy: u32,
    pub hearts: u32,
    pub bell: Option<i64>,
    pub golem_ttl: u16,
    plan: Option<Box<Plan>>,
}

#[derive(Clone, Debug, Default)]
pub(crate) struct Plan {
    pub chasing: Option<i32>,
    pub jump_bed: Option<[i32; 3]>,
    pub walk_ticks: u8,
    pub jumps: u8,
    pub jump_cooldown: u8,
    pub scan: [i64; 3],
    /// Active BREED_TARGET and birth time, plus the current walk and gaze targets.
    pub pair: Option<(i32, i64)>,
    pub gaze: Option<([f64; 3], [f64; 3])>,
    pub next_partner: i64,
    pub retry: Vec<([i32; 3], i64, i64)>,
    pub assigned: Option<i64>,
    pub work_check: i64,
    pub golem_scan: u8,
    pub hostile_scan: u8,
    pub plot: Option<[i32; 3]>,
    pub farm_next: i64,
    pub farm_until: i64,
    pub stroll_next: i64,
    pub wanted: Option<i32>,
    pub wanted_scan: i64,
    pub activity: u8,
    pub next_activity: i64,
    pub hiding_place: Option<[i32; 3]>,
    pub next_hide_search: i64,
    pub ring: Option<[i32; 3]>,
    pub celebrating: bool,
    pub rocket: Option<(u8, u8)>,
    pub player_scan: i64,
    pub nearest_player: Option<i32>,
    // WORK, MEET and IDLE each own one GiveGiftToHero behavior.
    pub gift_delays: Option<[u16; 3]>,
    pub giving: Option<(usize, i64)>,
    pub gift: Option<(i32, [f64; 3])>,
    pub door_node: Option<[i32; 3]>,
    pub door_delay: u8,
    pub doors: Vec<[i32; 3]>,
    pub last_gossip: i64,
    pub summon: bool,
}

impl VillagerAi {
    pub(crate) fn hiding(&self, now: i64) -> bool {
        self.bell
            .is_some_and(|heard| now < heard.saturating_add(300))
    }

    pub(crate) fn current_plan(&self) -> Option<&Plan> {
        self.plan.as_deref()
    }

    pub(crate) fn plan(&mut self) -> &mut Plan {
        self.plan.get_or_insert_with(Default::default)
    }
}
