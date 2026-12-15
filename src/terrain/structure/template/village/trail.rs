//! TrailRuinsStructurePools archaeology. CappedProcessor finalizes the
//! entire post-rule template before StructureTemplate applies the chunk clip.
use super::super::read::{compound, field, int, list};
use super::jigsaw::{array, text};
use super::*;
use crate::random::{PositionalRandomFactory, position_seed};

const GRAVEL: &str = "minecraft:suspicious_gravel";
const COMMON: &str = "minecraft:archaeology/trail_ruins_common";
const RARE: &str = "minecraft:archaeology/trail_ruins_rare";
const REPLACEABLE: &str = "minecraft:trail_ruins_replaceable";

struct Cap {
    limit: usize,
    loot: &'static str,
}

pub(super) struct Archaeology {
    lists: HashMap<String, Vec<Cap>>,
    replaceable: Vec<bool>,
    gravel: u32,
}

impl Archaeology {
    pub(super) fn read(registry: &RegistrySnapshot, processors: &Compound) -> io::Result<Self> {
        let members = registry
            .tag_ids("minecraft:block", REPLACEABLE)?
            .ok_or_else(|| invalid("missing replaceable trail ruin blocks"))?;
        let replaceable = registry
            .block_states()
            .iter()
            .map(|s| {
                registry
                    .id("minecraft:block", &s.name)
                    .is_some_and(|id| members.contains(&id))
            })
            .collect();
        let gravel = registry
            .default_block_state(GRAVEL)
            .ok_or_else(|| invalid("missing suspicious gravel"))?;
        let mut lists = HashMap::new();
        for (name, value) in processors.iter() {
            let mut caps = Vec::new();
            for raw in list(field(compound(value)?, "processors")?)? {
                let cap = compound(raw)?;
                if text(cap, "processor_type")? != "minecraft:capped" {
                    continue;
                }
                let delegate = compound(field(cap, "delegate")?)?;
                let [rule] = list(field(delegate, "rules")?)? else {
                    return Err(invalid("invalid trail ruin cap delegate"));
                };
                let rule = compound(rule)?;
                let input = compound(field(rule, "input_predicate")?)?;
                let location = compound(field(rule, "location_predicate")?)?;
                let modifier = compound(field(rule, "block_entity_modifier")?)?;
                let limit = int(field(cap, "limit")?)?;
                if text(delegate, "processor_type")? != "minecraft:rule"
                    || text(input, "predicate_type")? != "minecraft:tag_match"
                    || text(input, "tag")? != REPLACEABLE
                    || text(location, "predicate_type")? != "minecraft:always_true"
                    || rule.get("position_predicate").is_some()
                    || array::<4>(rule, "output_ids")? != [gravel as i32; 4]
                    || text(modifier, "type")? != "minecraft:append_loot"
                    || !(1..=6).contains(&limit)
                {
                    return Err(invalid("unsupported trail ruin loot rule"));
                }
                let loot = match text(modifier, "loot_table")?.as_str() {
                    COMMON => COMMON,
                    RARE => RARE,
                    _ => return Err(invalid("unknown trail ruin archaeology table")),
                };
                caps.push(Cap {
                    limit: limit as usize,
                    loot,
                });
            }
            lists.insert(name.to_string_lossy(), caps);
        }
        Ok(Self {
            lists,
            replaceable,
            gravel,
        })
    }

    pub(super) fn finalize(
        &self,
        seed: i64,
        origin: Pos,
        processor: &str,
        states: &mut [u32],
    ) -> HashMap<usize, &'static str> {
        let mut loot = HashMap::new();
        let caps = &self.lists[processor];
        if caps.is_empty() || states.is_empty() {
            return loot;
        }
        // Each cap restarts the same positional stream. Constant limits
        // consume no draws, so both passes visit indices in the same order.
        let [x, y, z] = origin;
        let mut rng = LegacyRandomSource::new(seed).fork_positional().at(x, y, z);
        let mut order: Vec<usize> = (0..states.len()).collect();
        for n in (2..=order.len()).rev() {
            order.swap(n - 1, rng.next_bounded(n as i32) as usize);
        }
        for cap in caps {
            let mut left = cap.limit;
            for &index in &order {
                if self.replaceable[states[index] as usize] && states[index] != self.gravel {
                    states[index] = self.gravel;
                    loot.insert(index, cap.loot);
                    left -= 1;
                    if left == 0 {
                        break;
                    }
                }
            }
        }
        loot
    }
}

pub(super) fn brushable(pos: Pos, loot: &'static str) -> TemplateBlockEntity {
    let [x, y, z] = pos;
    // The delegate is a separate RuleProcessor seeded at the transformed
    // block. Its TagMatchTest and AlwaysTrue predicates consume no draws.
    let mut random = LegacyRandomSource::new(position_seed(x, y, z));
    let data = crate::terrain::structure::TempleContainer {
        pos,
        id: "minecraft:brushable_block",
        loot_table: loot,
        loot_seed: random.next_long(),
    }
    .to_nbt();
    TemplateBlockEntity {
        pos,
        block: GRAVEL.to_owned(),
        data,
    }
}
