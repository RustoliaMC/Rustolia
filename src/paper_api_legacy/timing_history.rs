//! Historical record structures and the Aikar report representation.

use std::collections::BTreeMap;

use super::super::aikar_util::{JsonObject, JsonUtil, JsonValue};
use JsonValue::{Array, Integer, Number, Object};

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct TimingData {
    pub count: i64,
    pub total_nanos: i64,
    pub lag_count: i64,
    pub lag_total_nanos: i64,
    current_count: i64,
    current_total: i64,
}

impl TimingData {
    pub fn record(&mut self, elapsed_nanos: i64) {
        self.current_count = self.current_count.saturating_add(1);
        self.current_total = self.current_total.saturating_add(elapsed_nanos);
    }
    pub fn current_tick_count(&self) -> i64 {
        self.current_count
    }
    pub fn current_tick_total(&self) -> i64 {
        self.current_total
    }
    pub fn has_data(&self) -> bool {
        self.count > 0
    }
    pub fn process_tick(&mut self, violated: bool) {
        self.count = self.count.saturating_add(self.current_count);
        self.total_nanos = self.total_nanos.saturating_add(self.current_total);
        if violated {
            self.lag_count = self.lag_count.saturating_add(self.current_count);
            self.lag_total_nanos = self.lag_total_nanos.saturating_add(self.current_total);
        }
        self.current_count = 0;
        self.current_total = 0;
    }
    pub fn reset(&mut self) {
        *self = Self::default();
    }
    pub fn snapshot(&self) -> Self {
        Self {
            current_count: 0,
            current_total: 0,
            ..self.clone()
        }
    }
    pub fn export(&self, id: u64) -> Vec<JsonValue> {
        let mut values = vec![
            Integer(id.min(i64::MAX as u64) as i64),
            Integer(self.count),
            Integer(self.total_nanos),
        ];
        if self.lag_count > 0 {
            values.extend([Integer(self.lag_count), Integer(self.lag_total_nanos)]);
        }
        values
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct TimingHistoryEntry {
    pub id: u64,
    pub data: TimingData,
    pub children: BTreeMap<u64, TimingData>,
}

impl TimingHistoryEntry {
    pub fn export(&self) -> JsonValue {
        let mut values = self.data.export(self.id);
        if !self.children.is_empty() {
            values.push(Array(
                self.children
                    .iter()
                    .map(|(&id, data)| Array(data.export(id)))
                    .collect(),
            ));
        }
        Array(values)
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct TickCounts {
    pub timed: i64,
    pub player: i64,
    pub entity: i64,
    pub activated_entity: i64,
    pub tile_entity: i64,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct MinuteReport {
    pub time_seconds: i64,
    pub ticks_per_second: f64,
    pub average_ping: f64,
    pub server_tick: TimingHistoryEntry,
    pub ticks: TickCounts,
    pub used_memory: f64,
    pub free_memory: f64,
    pub system_load: f64,
}

impl MinuteReport {
    pub fn export(&self) -> JsonValue {
        let round = |value: f64| (value * 100. + 0.5).floor() / 100.;
        Array(vec![
            Integer(self.time_seconds),
            Number(round(self.ticks_per_second)),
            Number(round(self.average_ping)),
            Array(self.server_tick.data.export(self.server_tick.id)),
            Array(vec![
                Integer(self.ticks.timed),
                Integer(self.ticks.player),
                Integer(self.ticks.entity),
                Integer(self.ticks.activated_entity),
                Integer(self.ticks.tile_entity),
            ]),
            Number(self.used_memory),
            Number(self.free_memory),
            Number(self.system_load),
        ])
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct RegionData {
    pub entity_counts: BTreeMap<i32, i64>,
    pub tile_entity_counts: BTreeMap<i32, i64>,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct TimingHistory {
    pub started_seconds: i64,
    pub ended_seconds: i64,
    pub total_nanos: i64,
    pub entries: Vec<TimingHistoryEntry>,
    pub minute_reports: Vec<MinuteReport>,
    pub worlds: BTreeMap<i32, BTreeMap<[i32; 2], RegionData>>,
}

impl TimingHistory {
    pub fn region_mut(&mut self, world: i32, [x, z]: [i32; 2]) -> &mut RegionData {
        self.worlds
            .entry(world)
            .or_default()
            .entry([x & !31, z & !31])
            .or_default()
    }
    pub fn total_ticks(&self) -> i64 {
        self.minute_reports
            .iter()
            .fold(0_i64, |sum, report| sum.saturating_add(report.ticks.timed))
    }
    pub fn export(&self) -> JsonObject {
        let counts = |counts: &BTreeMap<i32, i64>| {
            Object(JsonUtil::create_object(
                counts
                    .iter()
                    .map(|(&key, &count)| JsonUtil::pair(key, Integer(count))),
            ))
        };
        let worlds = JsonUtil::create_object(self.worlds.iter().map(|(&id, regions)| {
            JsonUtil::pair(
                id,
                Array(
                    regions
                        .iter()
                        .map(|(&[x, z], data)| {
                            Array(vec![
                                Integer(i64::from(x)),
                                Integer(i64::from(z)),
                                counts(&data.entity_counts),
                                counts(&data.tile_entity_counts),
                            ])
                        })
                        .collect(),
                ),
            )
        }));
        JsonUtil::create_object([
            JsonUtil::pair("s", Integer(self.started_seconds)),
            JsonUtil::pair("e", Integer(self.ended_seconds)),
            JsonUtil::pair("tk", Integer(self.total_ticks())),
            JsonUtil::pair("tm", Integer(self.total_nanos)),
            JsonUtil::pair("w", Object(worlds)),
            JsonUtil::pair(
                "h",
                Array(
                    self.entries
                        .iter()
                        .filter(|entry| entry.data.has_data())
                        .map(TimingHistoryEntry::export)
                        .collect(),
                ),
            ),
            JsonUtil::pair(
                "mp",
                Array(
                    self.minute_reports
                        .iter()
                        .map(MinuteReport::export)
                        .collect(),
                ),
            ),
        ])
    }
}
