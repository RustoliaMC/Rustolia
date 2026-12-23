use super::{DAY, TIMELINES, Timeline, WorldClocks, invalid, named};
use crate::nbt::{self, Compound, Limits, Tag};
use crate::protocol::{read_string, varint};
use crate::registry::RegistrySnapshot;
use std::io;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct TimelineTime {
    pub total_ticks: i64,
    pub current_ticks: i64,
    pub period_count: i32,
    pub period_ticks: Option<i32>,
}

impl Timeline {
    pub(super) fn time(&self, total_ticks: i64) -> TimelineTime {
        let (current_ticks, period_count) = match self.period {
            Some(period) => (
                total_ticks % i64::from(period),
                (total_ticks / i64::from(period)) as i32,
            ),
            None => (total_ticks, 0),
        };
        TimelineTime {
            total_ticks,
            current_ticks,
            period_count,
            period_ticks: self.period,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct TimerMove {
    pub current_time: i64,
    pub target_time: i64,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct TimeMarker {
    pub ticks: i32,
    pub period_ticks: Option<i32>,
    pub show_in_commands: bool,
}

impl TimeMarker {
    fn parse(value: &Tag, period_ticks: Option<i32>) -> io::Result<Self> {
        let (ticks, show_in_commands) = match value {
            Tag::Int(ticks) => (*ticks, false),
            Tag::Compound(fields) => {
                let Some(&Tag::Int(ticks)) = fields.get("ticks") else {
                    return Err(invalid("missing marker ticks"));
                };
                let show = match fields.get("show_in_commands") {
                    Some(&Tag::Byte(v)) => v != 0,
                    None => false,
                    _ => return Err(invalid("invalid marker visibility")),
                };
                (ticks, show)
            }
            _ => return Err(invalid("invalid timeline marker")),
        };
        if ticks < 0 || period_ticks.is_some_and(|period| ticks >= period) {
            return Err(invalid("marker outside timeline period"));
        }
        Ok(Self {
            ticks,
            period_ticks,
            show_in_commands,
        })
    }

    pub fn occurs_at(&self, total: i64) -> bool {
        self.period_ticks
            .map_or(total, |period| total % i64::from(period))
            == i64::from(self.ticks)
    }

    pub fn repetition_count(&self, total: i64) -> i64 {
        let ticks = i64::from(self.ticks);
        let Some(period) = self.period_ticks.map(i64::from) else {
            return i64::from(total >= ticks);
        };
        (total / period).wrapping_add(i64::from(total % period >= ticks))
    }

    pub fn next_time(&self, total: i64) -> i64 {
        let ticks = i64::from(self.ticks);
        let Some(period) = self.period_ticks.map(i64::from) else {
            return ticks;
        };
        let duration = ticks - total % period;
        total.wrapping_add(if duration > 0 {
            duration
        } else {
            period + duration
        })
    }
}

impl WorldClocks {
    pub(super) fn load_timelines(&mut self, registry: &RegistrySnapshot) -> io::Result<()> {
        // ClientboundRegistryDataPacket carries Timeline.NETWORK_CODEC. The
        // codec filters tracks but retains period, owning clock and markers.
        let names = registry
            .entries(TIMELINES)
            .ok_or_else(|| invalid("missing timeline registry"))?;
        for packet in registry
            .configuration_packets()
            .iter()
            .filter(|p| p.id == 7)
        {
            let mut bytes = packet.payload.as_slice();
            if read_string(&mut bytes, 32767)? != TIMELINES {
                continue;
            }
            if varint(&mut bytes, 5)? as usize != names.len() {
                return Err(invalid("incomplete timeline packet"));
            }
            for name in names {
                if read_string(&mut bytes, 32767)? != name || bytes.first() != Some(&1) {
                    return Err(invalid("missing timeline registry value"));
                }
                let (tag, used) = nbt::read_network_prefix(&bytes[1..], Limits::default())
                    .map_err(|e| invalid(e.to_string()))?;
                bytes = &bytes[1 + used..];
                let Tag::Compound(fields) = tag else {
                    return Err(invalid("invalid timeline registry value"));
                };
                self.add_timeline(name, &fields)?;
            }
            if !bytes.is_empty() {
                return Err(invalid("trailing timeline data"));
            }
            return Ok(());
        }
        Err(invalid("missing timeline packet"))
    }

    fn add_timeline(&mut self, name: &str, fields: &Compound) -> io::Result<()> {
        let Some(Tag::String(clock)) = fields.get("clock") else {
            return Err(invalid("missing timeline clock"));
        };
        let clock = self.index(&clock.to_string_lossy())?;
        let period = match fields.get("period_ticks") {
            Some(&Tag::Int(period)) if period > 0 => Some(period),
            None => None,
            _ => return Err(invalid("invalid timeline period")),
        };
        if let Some(markers) = fields.get("time_markers") {
            let Tag::Compound(markers) = markers else {
                return Err(invalid("invalid timeline markers"));
            };
            for (id, marker) in markers.iter() {
                let marker = TimeMarker::parse(marker, period)?;
                if self.clocks[clock]
                    .markers
                    .insert(id.to_string_lossy(), marker)
                    .is_some()
                {
                    return Err(invalid("duplicate marker for clock"));
                }
            }
        }
        self.timelines
            .insert(name.to_owned(), Timeline { clock, period });
        Ok(())
    }

    fn timeline_entry(&self, id: &str) -> io::Result<&Timeline> {
        if named(DAY, id) {
            self.timelines.get(DAY)
        } else {
            self.timelines
                .iter()
                .find_map(|(key, item)| named(key, id).then_some(item))
        }
        .ok_or_else(|| invalid(format!("unknown timeline {id}")))
    }

    pub fn timeline(&self, id: &str) -> io::Result<TimelineTime> {
        let timeline = self.timeline_entry(id)?;
        Ok(timeline.time(self.clocks[timeline.clock].state.total_ticks))
    }

    pub(crate) fn clock_timeline(&self, clock: &str, id: &str) -> io::Result<TimelineTime> {
        let timeline = self.timeline_entry(id)?;
        let index = self.index(clock)?;
        if index != timeline.clock {
            return Err(invalid(format!(
                "Timeline {id} is not valid for clock {clock}"
            )));
        }
        Ok(timeline.time(self.clocks[index].state.total_ticks))
    }

    pub fn marker(&self, clock: &str, id: &str) -> io::Result<TimeMarker> {
        self.clocks[self.index(clock)?]
            .markers
            .iter()
            .find_map(|(key, v)| named(key, id).then_some(*v))
            .ok_or_else(|| invalid(format!("unknown marker {id} for clock {clock}")))
    }

    pub fn command_markers(&self, clock: &str) -> io::Result<impl Iterator<Item = &str>> {
        Ok(self.clocks[self.index(clock)?]
            .markers
            .iter()
            .filter_map(|(name, marker)| marker.show_in_commands.then_some(name.as_str())))
    }

    pub fn resolve_timer_move(&self, clock: &str, id: &str) -> io::Result<TimerMove> {
        let current_time = self.state(clock)?.total_ticks;
        let target_time = self.marker(clock, id)?.next_time(current_time);
        Ok(TimerMove {
            current_time,
            target_time,
        })
    }

    /// ServerClockManager.moveToTimeMarker stops at an existing occurrence.
    /// See set_time_marker for the Paper command's different behavior.
    pub fn move_to_marker(&mut self, clock: &str, id: &str) -> io::Result<bool> {
        let marker = self.marker(clock, id)?;
        let current = self.state(clock)?.total_ticks;
        if marker.occurs_at(current) {
            return Ok(false);
        }
        self.set_total_ticks(clock, marker.next_time(current))?;
        Ok(true)
    }
}
