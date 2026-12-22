use super::{
    CommandError, RegistrySnapshot, UNKNOWN, fill::BlockPosition, locate::BIOME, stopwatch_id,
};

#[derive(Clone, Debug, PartialEq)]
pub struct FillBiome<P = [i32; 3]> {
    pub from: P,
    pub to: P,
    pub biome: String,
    pub(crate) filter: Option<Vec<u32>>,
}

impl FillBiome<BlockPosition> {
    pub(crate) fn resolve(
        self,
        origin: impl Into<crate::command_args::coordinates::CoordinateSource> + Copy,
    ) -> Result<FillBiome, CommandError> {
        Ok(FillBiome {
            from: self.from.resolve(origin)?,
            to: self.to.resolve(origin)?,
            biome: self.biome,
            filter: self.filter,
        })
    }
}

impl FillBiome {
    /// FillBiomeCommand quantizes both endpoints before it checks volume.
    pub(crate) fn bounds(&self) -> ([i32; 3], [i32; 3]) {
        let min = std::array::from_fn(|i| self.from[i].min(self.to[i]) & !3);
        let max = std::array::from_fn(|i| self.from[i].max(self.to[i]) & !3);
        (min, max)
    }
}

pub(super) fn parse(
    input: &str,
    registry: &RegistrySnapshot,
) -> Result<FillBiome<BlockPosition>, CommandError> {
    let (from, rest) = BlockPosition::parse(input)?;
    let (to, rest) = BlockPosition::parse(rest)?;
    let (name, tail) = rest.split_once(' ').unwrap_or((rest, ""));
    let biome = stopwatch_id(name).ok_or(UNKNOWN)?;
    registry
        .id(BIOME, &biome)
        .ok_or(CommandError("Unknown biome"))?;
    let filter = if tail.is_empty() {
        None
    } else {
        let filter = tail.strip_prefix("replace ").ok_or(UNKNOWN)?;
        let mut ids = if let Some(tag) = filter.strip_prefix('#') {
            let tag = stopwatch_id(tag).ok_or(UNKNOWN)?;
            registry
                .tag_ids(BIOME, &tag)
                .ok()
                .flatten()
                .ok_or(CommandError("Unknown biome tag"))?
        } else {
            let key = stopwatch_id(filter).ok_or(UNKNOWN)?;
            vec![
                registry
                    .id(BIOME, &key)
                    .ok_or(CommandError("Unknown biome"))?,
            ]
        };
        ids.sort_unstable();
        Some(ids)
    };
    Ok(FillBiome {
        from,
        to,
        biome,
        filter,
    })
}
