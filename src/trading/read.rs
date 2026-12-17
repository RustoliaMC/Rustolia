use super::*;
use serde::Deserialize;
use serde_json::Value;
use std::collections::HashSet;
use std::io::Read;
use std::path::Path;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Stack {
    id: String,
    count: Option<u8>,
    components: Option<Value>,
}

impl Stack {
    // TradeCost.toItemCost clamps inputs to the item's default stack cap.
    // The level-four librarian requests two non-stackable writable books.
    // Keep the raw count separately until additional price modifiers run.
    fn payment(self, registry: &RegistrySnapshot) -> io::Result<Item> {
        let mut item = Item::new(&self.id, 1)?;
        if let Some(predicate) = self.components {
            if self.id != "minecraft:potion"
                || predicate
                    != serde_json::json!({
                        "minecraft:potion_contents": {"potion":"minecraft:water"}
                    })
            {
                return Err(invalid("unsupported trade component predicate"));
            }
            item.set_potion("minecraft:water", registry)?;
        }
        item.count = self
            .count
            .unwrap_or(1)
            .min(menu::metadata(registry, &item)?.max_stack_size);
        Ok(item)
    }

    fn stack(self, registry: &RegistrySnapshot) -> io::Result<Item> {
        let item = Item::new(&self.id, self.count.unwrap_or(1))?;
        let Some(components) = self.components else {
            return Ok(item);
        };
        let patch = crate::components::DataComponentPatch::from_json(&components, registry)?;
        let Tag::Compound(mut fields) = item.compound(None) else {
            unreachable!()
        };
        fields.insert("components", Tag::Compound(patch.to_nbt(registry)?));
        Item::parse(&fields)
    }
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Row {
    wants: Stack,
    additional_wants: Option<Stack>,
    gives: Stack,
    max_uses: Option<i32>,
    xp: Option<i32>,
    reputation_discount: Option<f32>,
    merchant_predicate: Option<Value>,
    given_item_modifier: Option<Value>,
    double_trade_price_enchantments: Option<String>,
}

fn variant(value: &Value) -> io::Result<String> {
    value
        .as_str()
        .filter(|v| v.starts_with("minecraft:"))
        .map(String::from)
        .ok_or_else(|| invalid("unsupported villager variant"))
}

impl Definition {
    fn parse(raw: &str, registry: &RegistrySnapshot) -> io::Result<Self> {
        let row: Row = serde_json::from_str(raw)?;
        let variants = match row.merchant_predicate {
            None => Vec::new(),
            Some(ref condition)
                if condition["type"] == "minecraft:entity_properties"
                    && condition["entity"] == "this" =>
            {
                let kind =
                    &condition["predicate"]["minecraft:predicates"]["minecraft:villager/variant"];
                if let Some(ids) = kind.as_array() {
                    if ids.is_empty() {
                        return Err(invalid("empty villager variant list"));
                    }
                    ids.iter().map(variant).collect::<io::Result<Vec<_>>>()?
                } else {
                    vec![variant(kind)?]
                }
            }
            Some(_) => return Err(invalid("unsupported merchant predicate")),
        };
        let base_count = row.wants.count.unwrap_or(1);
        // Librarians price enchanted books from zero plus a modifier.
        let modifier = if row.given_item_modifier.is_some() {
            Some(serde_json::from_str(raw)?)
        } else {
            if base_count == 0 || row.double_trade_price_enchantments.is_some() {
                return Err(invalid("villager trade missing price modifier"));
            }
            None
        };
        let offer = Offer {
            buy: Stack {
                count: Some(base_count.max(1)),
                ..row.wants
            }
            .payment(registry)?,
            buy_b: row
                .additional_wants
                .map(|cost| cost.payment(registry))
                .transpose()?,
            sell: row.gives.stack(registry)?,
            uses: 0,
            max_uses: row.max_uses.unwrap_or(4),
            xp: row.xp.unwrap_or(1),
            multiplier: row.reputation_discount.unwrap_or_default(),
            demand: 0,
            special: 0,
            reward_exp: true,
            ignore_discounts: false,
        };
        offer.validate(registry)?;
        Ok(Self {
            offer,
            variants,
            modifier,
            base_count,
        })
    }
}

impl Trading {
    /// Read the pinned TradeSet holder order and VillagerTrade.CODEC data.
    pub fn read(path: &Path, registry: &RegistrySnapshot) -> io::Result<Self> {
        const LIMIT: u64 = 2 * 1024 * 1024;
        let mut input = String::new();
        std::fs::File::open(path)?
            .take(LIMIT + 1)
            .read_to_string(&mut input)?;
        let mut lines = input.lines();
        if input.len() as u64 > LIMIT || lines.next() != Some("RustoliaVillagerTrades\t1") {
            return Err(invalid("invalid villager trade snapshot"));
        }
        let mut professions = HashMap::<String, [Vec<Definition>; 5]>::new();
        let mut seen = HashSet::new();
        for line in lines {
            let mut fields = line.splitn(4, '\t');
            let (Some(job), Some(level), Some(key), Some(raw)) =
                (fields.next(), fields.next(), fields.next(), fields.next())
            else {
                return Err(invalid("incomplete villager trade"));
            };
            let level = level
                .parse::<usize>()
                .ok()
                .filter(|level| (1..=5).contains(level))
                .ok_or_else(|| invalid("invalid villager level"))?;
            if !job.starts_with("minecraft:")
                || (job == WANDERER && level > 3)
                || !key.starts_with("minecraft:")
                || !seen.insert((job, level, key))
                || seen.len() > 8192
            {
                return Err(invalid("invalid villager trade identifier"));
            }
            professions.entry(job.to_owned()).or_default()[level - 1]
                .push(Definition::parse(raw, registry)?);
        }
        if professions.is_empty()
            || professions.iter().any(|(job, sets)| {
                let groups = if job == WANDERER { 3 } else { 5 };
                sets[..groups].iter().any(Vec::is_empty)
            })
        {
            return Err(invalid("incomplete villager trade sets"));
        }
        Ok(Self {
            professions,
            modifiers: modifier::Modifiers::load(registry)?,
        })
    }
}
