use super::*;

#[derive(Debug, Clone, Copy)]
pub(super) enum Reduction {
    Default,
    Outpost,
    Treasure,
    Mineshaft,
}

#[derive(Debug)]
pub(super) struct Spread {
    pub spacing: i32,
    pub separation: i32,
    pub triangular: bool,
    pub salt: i32,
    pub original_salt: i32,
    pub frequency: f32,
    pub reducer: Reduction,
    pub exclusion: Option<(String, i32)>,
}

impl Spread {
    pub fn position(&self, seed: i64, source: ChunkPos, salt: Option<i32>) -> ChunkPos {
        let x = source.x.div_euclid(self.spacing);
        let z = source.z.div_euclid(self.spacing);
        let mut rng = WorldgenRandom::new(LegacyRandomSource::new(0));
        rng.set_large_feature_with_salt(seed, x, z, salt.unwrap_or(self.salt));
        let bound = self.spacing - self.separation;
        let mut offset = || {
            let first = rng.next_bounded(bound);
            if self.triangular {
                (first + rng.next_bounded(bound)) / 2
            } else {
                first
            }
        };
        ChunkPos::new(
            x.wrapping_mul(self.spacing).wrapping_add(offset()),
            z.wrapping_mul(self.spacing).wrapping_add(offset()),
        )
    }

    fn passes(
        &self,
        seed: i64,
        ChunkPos { x, z }: ChunkPos,
        salt: i32,
        override_salt: Option<i32>,
    ) -> bool {
        if self.frequency >= 1. {
            return true;
        }
        let mut rng = WorldgenRandom::new(LegacyRandomSource::new(0));
        match self.reducer {
            Reduction::Default => {
                // The default reducer deliberately permutes the arguments.
                rng.set_large_feature_with_salt(seed, salt, x, z);
                rng.next_float() < self.frequency
            }
            Reduction::Outpost => {
                rng.set_seed(i64::from((x >> 4) ^ ((z >> 4) << 4)) ^ seed);
                rng.next_int();
                rng.next_bounded((1.0 / self.frequency) as i32) == 0
            }
            Reduction::Treasure => {
                rng.set_large_feature_with_salt(seed, x, z, override_salt.unwrap_or(10387320));
                rng.next_float() < self.frequency
            }
            Reduction::Mineshaft => {
                if let Some(salt) = override_salt {
                    rng.set_large_feature_with_salt(seed, x, z, salt);
                } else {
                    rng.set_large_feature_seed(seed, x, z);
                }
                rng.next_double() < f64::from(self.frequency)
            }
        }
    }

    pub fn matches(&self, plan: &StructurePlan<'_>, name: &str, source: ChunkPos) -> bool {
        let salt = plan.config.salts.get(name).copied().unwrap_or(self.salt);
        let special = match name {
            "minecraft:mineshafts" => plan.config.mineshaft,
            "minecraft:buried_treasures" => plan.config.buried_treasure,
            _ => None,
        };
        if self.position(plan.seed, source, Some(salt)) != source
            || !self.passes(plan.seed, source, salt, special)
        {
            return false;
        }
        let Some((other, radius)) = &self.exclusion else {
            return true;
        };
        // Java's exclusion holder references the original registry set,
        // independent of Spigot's replacement salt in possibleStructureSets.
        let set = plan
            .set(other)
            .or_else(|| plan.preset.excluded.iter().find(|set| set.name == *other));
        let Some(Placement::Spread(raw)) = set.map(|set| &set.placement) else {
            unreachable!("validated exclusion target")
        };
        for dx in -*radius..=*radius {
            for dz in -*radius..=*radius {
                let test = ChunkPos::new(source.x.wrapping_add(dx), source.z.wrapping_add(dz));
                if raw.position(plan.seed, test, Some(raw.original_salt)) == test
                    && raw.passes(plan.seed, test, raw.original_salt, None)
                {
                    return false;
                }
            }
        }
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn negative_coordinates_share_the_floor_cell() {
        let grid = Spread {
            spacing: 32,
            separation: 8,
            triangular: false,
            salt: 123,
            original_salt: 123,
            frequency: 1.,
            reducer: Reduction::Default,
            exclusion: None,
        };
        let chunk = grid.position(i64::MIN, ChunkPos::new(-1, 31), None);
        assert_eq!(chunk, grid.position(i64::MIN, ChunkPos::new(-32, 0), None));
        assert!((-32..-8).contains(&chunk.x) && (0..24).contains(&chunk.z));
        assert_ne!(chunk, grid.position(i64::MIN, ChunkPos::new(0, 0), None));
    }
}
