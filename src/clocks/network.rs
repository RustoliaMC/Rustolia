use super::{ClockState, WorldClocks};
use crate::protocol::put_varint;
use std::io;

/// Minecraft VarLong writes two's-complement bits without zigzag encoding.
fn varlong(bytes: &mut Vec<u8>, ticks: i64) {
    let mut value = ticks as u64;
    while value >= 128 {
        bytes.push(value as u8 | 0x80);
        value >>= 7;
    }
    bytes.push(value as u8);
}

fn entry(out: &mut Vec<u8>, id: usize, state: ClockState, advance_time: bool) {
    put_varint(out, id);
    varlong(out, state.total_ticks);
    out.extend(state.partial_tick.to_be_bytes());
    out.extend(state.network_rate(advance_time).to_be_bytes());
}

impl WorldClocks {
    fn header(&self, count: usize) -> Vec<u8> {
        let mut bytes = self.game_time.to_be_bytes().to_vec();
        put_varint(&mut bytes, count);
        bytes
    }

    /// ClientboundSetTimePacket body with an empty updates map.
    pub fn game_time_sync(&self) -> Vec<u8> {
        self.header(0)
    }

    /// Full sync in runtime registry ID order. No packet ID or framing.
    pub fn full_sync(&self) -> Vec<u8> {
        self.sync(None)
    }

    pub fn clock_sync(&self, clock: &str) -> io::Result<Vec<u8>> {
        let index = self.index(clock)?;
        let mut bytes = self.header(1);
        entry(
            &mut bytes,
            index,
            self.clocks[index].state,
            self.advance_time,
        );
        Ok(bytes)
    }

    /// Paper's per-player override only modifies the dimension's default
    /// clock. Fixed time is relative to the start of the current day.
    pub fn full_sync_for(
        &self,
        default_clock: &str,
        offset: i64,
        relative: bool,
    ) -> io::Result<Vec<u8>> {
        Ok(self.sync(Some((self.index(default_clock)?, offset, relative))))
    }

    fn sync(&self, player: Option<(usize, i64, bool)>) -> Vec<u8> {
        let mut bytes = self.header(self.clocks.len());
        for (index, clock) in self.clocks.iter().enumerate() {
            let mut state = clock.state;
            if let Some((id, offset, relative)) = player
                && id == index
            {
                if !relative {
                    state.total_ticks -= state.total_ticks % 24_000;
                    state.paused = true;
                }
                state.total_ticks = state.total_ticks.wrapping_add(offset);
            }
            entry(&mut bytes, index, state, self.advance_time);
        }
        bytes
    }
}
