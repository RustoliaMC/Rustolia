//! Persistent fields of AbstractVillager and Villager. Brain memories use
//! block positions within the owning dimension, never live POI references.
mod food;

use super::{Kind, Mob};
use crate::level::BuiltinDimension;
use std::collections::BTreeMap;
use std::sync::Arc;

pub(crate) type Reputation = BTreeMap<[u8; 16], [u8; 5]>;
use crate::player_data::Item;

#[derive(Clone, Debug)]
pub(crate) struct Villager {
    pub biome: &'static str,
    pub profession: &'static str,
    pub level: i32,
    pub xp: i32,
    pub food: i32,
    pub inventory: Vec<Option<Item>>,
    pub home: Option<[i32; 3]>,
    pub job: Option<[i32; 3]>,
    pub meeting: Option<[i32; 3]>,
    pub potential_job: Option<[i32; 3]>,
    pub last_slept: Option<i64>,
    pub last_woken: Option<i64>,
    pub last_worked: Option<i64>,
    pub trades: crate::trading::Trades,
    pub ai: super::VillagerAi,
    pub unhappy_ticks: i32,
    pub curer: Option<[u8; 16]>,
    pub murderer: Option<[u8; 16]>,
    pub cure_sequence: u32,
    pub(super) dimension: BuiltinDimension,
    pub(crate) gossip: Option<Arc<Reputation>>,
    pub(super) last_decay: i64,
    last_customer: Option<[u8; 16]>,
}

impl Mob {
    pub(crate) fn credit_player_hit(&mut self, uuid: [u8; 16]) {
        self.kill_credit = Some((uuid, 100));
        if self.kind == Kind::Villager {
            self.villager.hurt_by(uuid);
            if self.health <= 0. {
                self.villager.murderer = Some(uuid);
            }
            if self.health > 0. {
                self.villager.ai.unhappy = self.villager.ai.unhappy.wrapping_add(1);
            }
        }
    }
}

impl Villager {
    // GossipType, in declaration order. GossipContainer discards values < 2.
    pub(super) const GOSSIP: [&'static str; 5] = [
        "major_negative",
        "minor_negative",
        "minor_positive",
        "major_positive",
        "trading",
    ];
    pub(super) const CAPS: [u8; 5] = [100, 200, 25, 20, 25];

    pub(crate) fn roll_profession(&mut self, random: &mut impl crate::random::RandomSource) {
        self.profession = Self::JOBS[random.next_bounded(Self::JOBS.len() as i32) as usize];
    }

    /// Both Zombie.convertVillagerToZombieVillager and finishConversion
    /// transfer these fields only. Jobs, home tickets, customer leases and
    /// restock timers belong to the retired entity.
    pub(crate) fn inherit(&mut self, old: &Self) {
        self.biome = old.biome;
        self.profession = old.profession;
        self.level = old.level;
        self.xp = old.xp;
        self.trades.offers = old.trades.offers.clone();
        self.gossip = old.gossip.clone();
    }

    pub(crate) fn cured_by(&mut self, player: [u8; 16]) {
        self.add(player, 3, 20);
        self.add(player, 2, 25);
    }

    pub(crate) fn reputation(&self, player: [u8; 16]) -> i32 {
        let Some(values) = self.gossip.as_ref().and_then(|rep| rep.get(&player)) else {
            return 0;
        };
        values
            .iter()
            .zip([-5, -1, 1, 5, 1])
            .map(|(&v, w)| i32::from(v) * w)
            .sum()
    }

    pub(crate) fn hurt_by(&mut self, attacker: [u8; 16]) {
        self.add(attacker, 1, 25);
    }

    pub(crate) fn witness(&mut self, killer: [u8; 16]) {
        self.add(killer, 0, 25);
    }

    // GossipContainer.transferFrom takes ten weighted samples with
    // replacement. Merging uses max, so duplicate draws are idempotent.
    pub(crate) fn hear(&mut self, from: &Reputation, rng: &mut impl crate::random::RandomSource) {
        let mut entries = Vec::new();
        let mut total = 0i32;
        for (&id, scores) in from {
            for (i, &value) in scores.iter().enumerate().filter(|(_, v)| **v > 0) {
                let Some(weight) = total.checked_add(i32::from(value) * [5, 1, 1, 5, 1][i]) else {
                    return;
                };
                total = weight;
                entries.push((weight, id, i, value));
            }
        }
        if total == 0 {
            return;
        }
        for _ in 0..10 {
            let draw = rng.next_bounded(total);
            let (_, id, i, value) = entries[entries.partition_point(|entry| entry.0 <= draw)];
            let decayed = value.saturating_sub([10, 20, 5, 20, 20][i]);
            if decayed >= 2 {
                let map = Arc::make_mut(self.gossip.get_or_insert_with(Default::default));
                let slot = &mut map.entry(id).or_default()[i];
                *slot = (*slot).max(decayed);
            }
        }
    }

    fn add(&mut self, player: [u8; 16], index: usize, amount: u8) {
        let scores = Arc::make_mut(self.gossip.get_or_insert_with(Default::default));
        let value = &mut scores.entry(player).or_default()[index];
        *value = value.saturating_add(amount).min(Self::CAPS[index]);
    }

    /// rewardTradeXp records a single lastTradedPlayer. Bulk trades before
    /// the next brain tick cause one reputation change, not one per item.
    pub(crate) fn trade_gossip(&mut self, player: [u8; 16]) {
        self.last_customer = Some(player);
    }

    pub(crate) fn decay_gossip(&mut self, now: i64) {
        if let Some(player) = self.last_customer.take() {
            self.add(player, 4, 2);
            self.ai.happy = self.ai.happy.wrapping_add(1);
        }
        if self.last_decay == 0 {
            self.last_decay = now;
        } else if now.saturating_sub(self.last_decay) >= 24000 {
            self.last_decay = now;
            if let Some(rep) = self.gossip.as_mut() {
                Arc::make_mut(rep).retain(|_, values| {
                    for (value, decay) in values.iter_mut().zip([10, 20, 1, 0, 2]) {
                        *value = value.saturating_sub(decay);
                        if *value < 2 {
                            *value = 0;
                        }
                    }
                    *values != [0; 5]
                });
            }
        }
    }

    pub(crate) fn set_dimension(&mut self, dimension: BuiltinDimension) -> std::io::Result<()> {
        if dimension != self.dimension
            && [self.home, self.job, self.meeting, self.potential_job]
                .iter()
                .any(Option::is_some)
        {
            return Err(crate::protocol::invalid(
                "villager POI outside this dimension",
            ));
        }
        self.dimension = dimension;
        Ok(())
    }

    // Static registry order from VillagerType.bootstrap and VillagerProfession.bootstrap.
    pub const TYPES: [&'static str; 7] = [
        "minecraft:desert",
        "minecraft:jungle",
        "minecraft:plains",
        "minecraft:savanna",
        "minecraft:snow",
        "minecraft:swamp",
        "minecraft:taiga",
    ];
    pub const JOBS: [&'static str; 15] = [
        "minecraft:none",
        "minecraft:armorer",
        "minecraft:butcher",
        "minecraft:cartographer",
        "minecraft:cleric",
        "minecraft:farmer",
        "minecraft:fisherman",
        "minecraft:fletcher",
        "minecraft:leatherworker",
        "minecraft:librarian",
        "minecraft:mason",
        "minecraft:nitwit",
        "minecraft:shepherd",
        "minecraft:toolsmith",
        "minecraft:weaponsmith",
    ];

    pub(super) fn new(kind: Kind) -> Self {
        Self {
            biome: "minecraft:plains",
            profession: "minecraft:none",
            level: 1,
            xp: 0,
            food: 0,
            inventory: if kind == Kind::Villager {
                vec![None; 8]
            } else {
                Vec::new()
            },
            home: None,
            job: None,
            meeting: None,
            potential_job: None,
            last_slept: None,
            last_woken: None,
            last_worked: None,
            trades: Default::default(),
            ai: Default::default(),
            unhappy_ticks: 0,
            curer: None,
            murderer: None,
            cure_sequence: 0,
            dimension: BuiltinDimension::Overworld,
            gossip: None,
            last_decay: 0,
            last_customer: None,
        }
    }

    pub(crate) fn biome(name: &str) -> Option<&'static str> {
        Self::TYPES.into_iter().find(|&s| s == name)
    }
    pub(crate) fn profession(name: &str) -> Option<&'static str> {
        Self::JOBS.into_iter().find(|&s| s == name)
    }

    pub(crate) fn for_biome(name: &str) -> &'static str {
        match name.strip_prefix("minecraft:").unwrap_or(name) {
            "badlands" | "desert" | "eroded_badlands" | "wooded_badlands" => "minecraft:desert",
            "bamboo_jungle" | "jungle" | "sparse_jungle" => "minecraft:jungle",
            "savanna_plateau" | "savanna" | "windswept_savanna" => "minecraft:savanna",
            "deep_frozen_ocean" | "frozen_ocean" | "frozen_river" | "ice_spikes"
            | "snowy_beach" | "snowy_taiga" | "snowy_plains" | "grove" | "snowy_slopes"
            | "frozen_peaks" | "jagged_peaks" => "minecraft:snow",
            "swamp" | "mangrove_swamp" => "minecraft:swamp",
            "old_growth_spruce_taiga"
            | "old_growth_pine_taiga"
            | "windswept_gravelly_hills"
            | "windswept_hills"
            | "taiga"
            | "windswept_forest" => "minecraft:taiga",
            _ => "minecraft:plains",
        }
    }
}
