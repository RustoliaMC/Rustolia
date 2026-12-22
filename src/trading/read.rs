use super::*;
use crate::components::{DataComponentPatch, NbtValues, predicates::HolderSet};
use crate::data_core::Identifier;
use crate::datapack::DataPackOverlay;
use crate::loot_tables::predicates::Condition;
use serde::Deserialize;
use serde_json::Value;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Stack {
    id: String,
    count: Option<Value>,
    components: Option<Value>,
}

impl Stack {
    fn item(self, count: u8, registry: &RegistrySnapshot) -> io::Result<Item> {
        let item = Item::new(&self.id, count)?;
        let Some(components) = self.components else {
            return Ok(item);
        };
        let patch = DataComponentPatch::from_json(&components, registry)?;
        let Tag::Compound(mut fields) = item.compound(None) else {
            unreachable!()
        };
        fields.insert("components", Tag::Compound(patch.to_nbt(registry)?));
        Item::parse(&fields)
    }

    fn payment(mut self, registry: &RegistrySnapshot) -> io::Result<Payment> {
        let count = self.count.take().map_or_else(
            || Ok(IntProvider::constant(1)),
            |value| IntProvider::from_json(&value, &NbtValues),
        )?;
        let limit = menu::metadata(registry, &Item::new(&self.id, 1)?)?.max_stack_size;
        let item = self.item(1, registry)?;
        menu::metadata(registry, &item)?;
        Ok(Payment { item, count, limit })
    }
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Row {
    wants: Stack,
    additional_wants: Option<Stack>,
    gives: Stack,
    max_uses: Option<Value>,
    xp: Option<Value>,
    reputation_discount: Option<Value>,
    merchant_predicate: Option<Value>,
    given_item_modifier: Option<Value>,
    double_trade_price_enchantments: Option<Value>,
}

impl Definition {
    fn parse(raw: &Value, registry: &RegistrySnapshot) -> io::Result<Self> {
        let row: Row = serde_json::from_value(raw.clone())?;
        let int = |value: Option<Value>, default| match value {
            Some(value) => IntProvider::from_json(&value, &NbtValues),
            None => Ok(IntProvider::constant(default)),
        };
        let count = row
            .gives
            .count
            .as_ref()
            .map_or(Some(1), Value::as_u64)
            .and_then(|count| u8::try_from(count).ok())
            .filter(|count| *count > 0)
            .ok_or_else(|| invalid("invalid trade result count"))?;
        let sell = row.gives.item(count, registry)?;
        menu::metadata(registry, &sell)?;
        Ok(Self {
            buy: row.wants.payment(registry)?,
            buy_b: row
                .additional_wants
                .map(|cost| cost.payment(registry))
                .transpose()?,
            sell,
            max_uses: int(row.max_uses, 4)?,
            xp: int(row.xp, 1)?,
            multiplier: row.reputation_discount.map_or_else(
                || Ok(FloatProvider::constant(0.)),
                |value| FloatProvider::from_json(&value, &NbtValues),
            )?,
            predicate: row
                .merchant_predicate
                .map(|value| Condition::from_json(&value, &NbtValues))
                .transpose()?,
            modifier: row
                .given_item_modifier
                .map(|value| LootItemFunction::from_json(&value, &NbtValues))
                .transpose()?,
            double: row
                .double_trade_price_enchantments
                .as_ref()
                .map(HolderSet::from_json)
                .transpose()?,
        })
    }
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Set {
    trades: Value,
    amount: Value,
    #[serde(default)]
    allow_duplicates: bool,
    random_sequence: Option<String>,
}

impl Trading {
    pub(crate) fn with_datapacks(
        overlay: &DataPackOverlay,
        registry: &RegistrySnapshot,
        loot: Arc<crate::loot::LootTables>,
    ) -> io::Result<Self> {
        let definitions = overlay.trade_entries("villager_trade");
        let mut parsed = HashMap::new();
        let mut sets = HashMap::new();
        for (id, raw) in overlay.trade_entries("trade_set") {
            let set: Set = serde_json::from_value(raw.clone())?;
            let holders = if let Some(tag) = set.trades.as_str().and_then(|v| v.strip_prefix('#')) {
                overlay
                    .resolve_tag_with("villager_trade", tag, |id| definitions.contains_key(id))?
                    .unwrap_or_default()
                    .into_iter()
                    .map(|id| Value::String(id.to_string()))
                    .collect()
            } else {
                match set.trades {
                    Value::Array(holders) => holders,
                    holder => vec![holder],
                }
            };
            let trades = holders
                .into_iter()
                .map(|holder| {
                    let Some(key) = holder.as_str() else {
                        return Definition::parse(&holder, registry).map(Arc::new);
                    };
                    let id = Identifier::parse(key)?;
                    match parsed.entry(id) {
                        std::collections::hash_map::Entry::Occupied(entry) => {
                            Ok(Arc::clone(entry.get()))
                        }
                        std::collections::hash_map::Entry::Vacant(entry) => {
                            let raw = definitions.get(entry.key()).ok_or_else(|| {
                                io::Error::new(
                                    io::ErrorKind::InvalidData,
                                    format!("missing villager trade {key}"),
                                )
                            })?;
                            let trade = Arc::new(Definition::parse(raw, registry)?);
                            Ok(Arc::clone(entry.insert(trade)))
                        }
                    }
                })
                .collect::<io::Result<_>>()?;
            sets.insert(
                id.to_string(),
                TradeSet {
                    trades,
                    amount: IntProvider::from_json(&set.amount, &NbtValues)?,
                    allow_duplicates: set.allow_duplicates,
                    sequence: set
                        .random_sequence
                        .map(|key| Identifier::parse(&key).map(|id| id.to_string()))
                        .transpose()?,
                },
            );
        }
        Ok(Self { sets, loot })
    }
}
