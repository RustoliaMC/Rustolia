//! Compiled vanilla Tool rules. Speed and drop eligibility use independent
//! first-match decisions, so an earlier denial can coexist with a later speed.
use super::read::Reader;
use super::{RegistrySnapshot, invalid};
use std::io;

#[derive(Clone, Debug)]
pub struct MiningTool {
    pub default_speed: f32,
    pub damage_per_block: u32,
    pub can_destroy_in_creative: bool,
    rules: Vec<Rule>,
}

#[derive(Clone, Debug)]
struct Rule {
    speed: Option<f32>,
    correct: Option<bool>,
    blocks: Vec<u32>,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct MiningResult {
    pub speed: f32,
    pub correct_for_drops: bool,
}

impl Default for MiningResult {
    fn default() -> Self {
        Self {
            speed: 1.,
            correct_for_drops: false,
        }
    }
}

impl MiningTool {
    /// Accepts a block registry ID, independent of its state properties.
    pub fn evaluate(&self, block: u32) -> MiningResult {
        let mut speed = None;
        let mut correct = None;
        for rule in &self.rules {
            if rule.blocks.binary_search(&block).is_ok() {
                speed = speed.or(rule.speed);
                correct = correct.or(rule.correct);
                if speed.is_some() && correct.is_some() {
                    break;
                }
            }
        }
        MiningResult {
            speed: speed.unwrap_or(self.default_speed),
            correct_for_drops: correct.unwrap_or(false),
        }
    }
}

impl RegistrySnapshot {
    pub fn mining_tool(&self, item: u32) -> Option<&MiningTool> {
        self.tools.get(item as usize)?.as_ref()
    }
}

impl Reader<'_> {
    fn mining_flag(&mut self) -> io::Result<bool> {
        match self.byte()? {
            0 => Ok(false),
            1 => Ok(true),
            _ => Err(invalid("invalid tool flag")),
        }
    }

    fn mining_speed(&mut self, optional: bool) -> io::Result<Option<f32>> {
        let value = f32::from_bits(self.number()?);
        if optional && value == -1.0 {
            return Ok(None);
        }
        if !value.is_finite() || value < 0.0 {
            return Err(invalid("invalid mining speed"));
        }
        Ok(Some(value))
    }

    pub(super) fn mining_tools(
        &mut self,
        items: usize,
        blocks: usize,
    ) -> io::Result<Vec<Option<MiningTool>>> {
        let mut remaining = 1_000_000;
        let mut tools = Vec::with_capacity(items);
        for _ in 0..items {
            if !self.mining_flag()? {
                tools.push(None);
                continue;
            }
            let default_speed = self.mining_speed(false)?.unwrap();
            let damage_per_block = self.length(i32::MAX as usize)? as u32;
            let can_destroy_in_creative = self.mining_flag()?;
            let mut rules = Vec::new();
            for _ in 0..self.length(256)? {
                let speed = self.mining_speed(true)?;
                let correct = match self.byte()? {
                    0 => Some(false),
                    1 => Some(true),
                    2 => None,
                    _ => return Err(invalid("invalid tool drop flag")),
                };
                let size = self.length(blocks.min(remaining))?;
                remaining -= size;
                let mut ids = Vec::with_capacity(size);
                for _ in 0..size {
                    let id = self.number()?;
                    if id as usize >= blocks {
                        return Err(invalid("unknown tool rule block"));
                    }
                    ids.push(id);
                }
                ids.sort_unstable();
                rules.push(Rule {
                    speed,
                    correct,
                    blocks: ids,
                });
            }
            tools.push(Some(MiningTool {
                default_speed,
                damage_per_block,
                can_destroy_in_creative,
                rules,
            }));
        }
        Ok(tools)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn speed_and_harvest_filter_independently() {
        let mut bytes = vec![1];
        bytes.extend(1f32.to_be_bytes());
        bytes.extend(1u32.to_be_bytes());
        bytes.push(0);
        bytes.extend(3u32.to_be_bytes());
        for (speed, flag) in [(-1f32, 0), (4., 1), (7., 2)] {
            bytes.extend(speed.to_be_bytes());
            bytes.push(flag);
            bytes.extend(1u32.to_be_bytes());
            bytes.extend(2u32.to_be_bytes());
        }
        let parse = |bytes: &[u8]| Reader(bytes).mining_tools(1, 3);
        let tool = parse(&bytes).unwrap().pop().unwrap().unwrap();
        assert_eq!(tool.evaluate(1), MiningResult::default());
        assert_eq!(
            tool.evaluate(2),
            MiningResult {
                speed: 4.,
                correct_for_drops: false
            }
        );
        for len in 0..bytes.len() {
            assert!(parse(&bytes[..len]).is_err());
        }
        *bytes.last_mut().unwrap() = 3;
        assert!(parse(&bytes).is_err());
    }
}
