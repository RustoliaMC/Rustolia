use super::*;

pub(super) enum Rule {
    Sequence(Vec<Rule>),
    When(Condition, Box<Rule>),
    Block(u32),
    Bands,
    Ore {
        functions: [usize; 3],
        ore: u32,
        raw: u32,
        filler: u32,
        chance: f32,
    },
}

pub(super) enum Anchor {
    Water(i32),
    Height(i32),
}

pub(super) enum Condition {
    Preliminary,
    Hole,
    Steep,
    Not(Box<Condition>),
    Biome(Vec<u32>),
    Gradient {
        random: Family,
        low: i32,
        high: i32,
        bedrock_roof: Option<bool>,
    },
    Noise {
        noise: usize,
        min: f64,
        max: f64,
        three: bool,
    },
    Above {
        anchor: Anchor,
        add: bool,
        multiplier: i32,
    },
    Stone {
        ceiling: bool,
        add: bool,
        offset: i32,
        secondary: i32,
    },
}

pub(super) struct Context<'a> {
    pub pos: [i32; 3],
    pub surface: i32,
    pub min_surface: i32,
    pub steep: bool,
    pub flat: &'a [f64],
    pub depth_above: i32,
    pub depth_below: i32,
    pub water: Option<i32>,
}

impl Condition {
    fn test(
        &self,
        c: &Context<'_>,
        owner: &SurfaceSampler,
        biome: &mut impl FnMut() -> u32,
    ) -> bool {
        let [x, y, z] = c.pos;
        match self {
            Condition::Preliminary => y >= c.min_surface,
            Condition::Hole => c.surface <= 0,
            Condition::Steep => c.steep,
            Condition::Not(condition) => !condition.test(c, owner, biome),
            Condition::Biome(biomes) => biomes.contains(&biome()),
            Condition::Gradient {
                random,
                low,
                high,
                bedrock_roof,
            } => {
                if let Some(roof) = bedrock_roof
                    && owner
                        .flat_bedrock
                        .load(std::sync::atomic::Ordering::Relaxed)
                {
                    return if *roof {
                        y < *low.max(high)
                    } else {
                        y <= *low.min(high)
                    };
                }
                if y <= *low {
                    return true;
                }
                if y >= *high {
                    return false;
                }
                let probability = 1. - f64::from(y - low) / f64::from(high - low);
                f64::from(random.draw(c.pos)) < probability
            }
            Condition::Noise {
                noise,
                min,
                max,
                three,
            } => {
                let v = if *three {
                    f64::from(owner.noises[*noise].get(f64::from(x), f64::from(y), f64::from(z)))
                } else {
                    c.flat[*noise]
                };
                *min <= v && v <= *max
            }
            Condition::Above {
                anchor,
                add,
                multiplier,
            } => {
                let base = match anchor {
                    Anchor::Water(offset) => match c.water {
                        Some(y) => y + offset,
                        None => return true,
                    },
                    Anchor::Height(y) => *y,
                };
                y + if *add { c.depth_above } else { 0 } >= base + c.surface * multiplier
            }
            Condition::Stone {
                ceiling,
                add,
                offset,
                secondary,
            } => {
                let depth = if *ceiling {
                    c.depth_below
                } else {
                    c.depth_above
                };
                let extra = ((c.flat[owner.secondary] + 1.) * 0.5 * f64::from(*secondary)) as i32;
                let surface = if *add { c.surface } else { 0 };
                depth <= 1 + offset + surface + extra
            }
        }
    }
}

impl Rule {
    pub fn apply(
        &self,
        c: &Context<'_>,
        owner: &SurfaceSampler,
        eval: &mut Evaluator<'_>,
        biome: &mut impl FnMut() -> u32,
    ) -> Option<u32> {
        match self {
            Rule::Sequence(sequence) => sequence
                .iter()
                .find_map(|rule| rule.apply(c, owner, eval, biome)),
            Rule::When(condition, rule) => {
                if condition.test(c, owner, biome) {
                    rule.apply(c, owner, eval, biome)
                } else {
                    None
                }
            }
            Rule::Block(block) => Some(*block),
            Rule::Bands => {
                let offset = (c.flat[owner.clay_offset] * 4. + 0.5).floor() as i32;
                Some(owner.bands[(c.pos[1] + offset).rem_euclid(192) as usize])
            }
            Rule::Ore {
                functions: [density, richness, gap],
                ore,
                raw,
                filler,
                chance,
            } => {
                let density = eval.sample(*density, c.pos);
                if density <= 0. {
                    return None;
                }
                let [x, y, z] = c.pos;
                let mut random = owner.ore_random.at(x, y, z);
                if random.next_float() > density {
                    return None;
                }
                if random.next_float() < eval.sample(*richness, c.pos)
                    && eval.sample(*gap, c.pos) < 0.
                {
                    Some(if random.next_float() < *chance {
                        *raw
                    } else {
                        *ore
                    })
                } else {
                    Some(*filler)
                }
            }
        }
    }
}
