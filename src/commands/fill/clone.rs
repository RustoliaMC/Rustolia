//! CloneCommands allows "strict" before the mask, and permits overlap
//! only when "force" or "move" follows an explicit mask.
use super::*;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CloneMode {
    Normal,
    Force,
    Move,
}

#[derive(Clone, Debug, PartialEq)]
pub struct CloneBlocks<P = [i32; 3]> {
    pub source: Option<String>,
    pub begin: P,
    pub end: P,
    pub target: Option<String>,
    pub destination: P,
    pub strict: bool,
    pub masked: bool,
    pub mode: CloneMode,
    filter: Option<Predicate>,
}

impl CloneBlocks {
    pub(crate) fn matches(&self, registry: &RegistrySnapshot, id: u32) -> bool {
        !(self.masked && registry.block_metadata(id).is_some_and(|m| m.is_air))
            && self.filter.as_ref().is_none_or(|p| p.matches(registry, id))
    }
}

impl CloneBlocks<BlockPosition> {
    pub(crate) fn resolve(
        self,
        origin: impl Into<crate::command_args::coordinates::CoordinateSource> + Copy,
    ) -> Result<CloneBlocks, CommandError> {
        Ok(CloneBlocks {
            source: self.source,
            begin: self.begin.resolve(origin)?,
            end: self.end.resolve(origin)?,
            target: self.target,
            destination: self.destination.resolve(origin)?,
            strict: self.strict,
            masked: self.masked,
            mode: self.mode,
            filter: self.filter,
        })
    }

    pub(in crate::commands) fn parse(
        input: &str,
        registry: &RegistrySnapshot,
    ) -> Result<Self, CommandError> {
        let (source, rest) = dimension(input, "from ")?;
        let (begin, rest) = BlockPosition::parse(rest)?;
        let (end, rest) = BlockPosition::parse(rest)?;
        let (target, rest) = dimension(rest, "to ")?;
        let (destination, rest) = BlockPosition::parse(rest)?;
        let (strict, rest) = if rest == "strict" {
            (true, "")
        } else if let Some(rest) = rest.strip_prefix("strict ") {
            (true, rest)
        } else {
            (false, rest)
        };
        let (mask, rest) = rest.split_once(' ').unwrap_or((rest, ""));
        let (filter, rest) = match mask {
            "" if rest.is_empty() => (None, ""),
            "masked" | "replace" => (None, rest),
            "filtered" => {
                let (raw, mode) = split_state(rest).unwrap_or((rest, ""));
                (Some(predicate(raw, registry)?), mode)
            }
            _ => return Err(UNKNOWN),
        };
        let mode = match rest {
            "" | "normal" => CloneMode::Normal,
            "force" => CloneMode::Force,
            "move" => CloneMode::Move,
            _ => return Err(UNKNOWN),
        };
        Ok(Self {
            source,
            begin,
            end,
            target,
            destination,
            strict,
            masked: mask == "masked",
            mode,
            filter,
        })
    }
}

fn dimension<'a>(input: &'a str, keyword: &str) -> Result<(Option<String>, &'a str), CommandError> {
    let Some(rest) = input.strip_prefix(keyword) else {
        return Ok((None, input));
    };
    let (id, rest) = rest.split_once(' ').ok_or(UNKNOWN)?;
    Ok((
        Some(crate::commands::stopwatch_id(id).ok_or(UNKNOWN)?),
        rest,
    ))
}
