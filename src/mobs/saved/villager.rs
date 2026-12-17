//! VillagerData.CODEC, InventoryCarrier and selected long-lived memories.
//! The mob overlay retains fields outside this codec.
use super::*;
use crate::level::BuiltinDimension;
use crate::mobs::Villager;
use crate::player_data::Item;

pub(super) const KEYS: &[&str] = &[
    "VillagerData",
    "VillagerDataFinalized",
    "Inventory",
    "FoodLevel",
    "Xp",
    "Gossips",
    "LastGossipDecay",
    "Brain",
    "sleeping_pos",
    "Offers",
    "LastRestock",
    "RestocksToday",
];

pub(super) const ZOMBIE_KEYS: &[&str] = &[
    "VillagerData",
    "VillagerDataFinalized",
    "Xp",
    "Offers",
    "Gossips",
    "ConversionTime",
    "ConversionPlayer",
];

// The shared trade codec requires canonical offers. Pass it the fields it
// owns, and keep the original compounds available to the mob overlay.
pub(super) fn load_trades(tag: &Compound) -> io::Result<crate::trading::Trades> {
    const RECIPE_FIELDS: &[&str] = &[
        "buy",
        "buyB",
        "sell",
        "uses",
        "maxUses",
        "xp",
        "specialPrice",
        "demand",
        "priceMultiplier",
        "rewardExp",
        "Paper.IgnoreDiscounts",
    ];
    let mut fields: Compound = ["LastRestock", "RestocksToday"]
        .into_iter()
        .filter_map(|key| Some((key, tag.get(key)?.clone())))
        .collect();
    if let Some(offers) = tag.get("Offers") {
        let offers = object(Some(offers))?;
        let mut managed = Compound::new();
        if let Some(recipes) = offers.get("Recipes") {
            let Tag::List(rows) = recipes else {
                return Err(invalid("invalid villager offer list"));
            };
            if rows.len() > 256 {
                return Err(invalid("too many villager offers"));
            }
            let rows = rows
                .iter()
                .map(|row| {
                    let recipe = object(Some(row))?;
                    let mut managed = Compound::new();
                    for &key in RECIPE_FIELDS {
                        if let Some(value) = recipe.get(key) {
                            let value = match (key, value) {
                                ("buy" | "buyB" | "sell", Tag::Compound(stack)) => Tag::Compound(
                                    ["id", "count", "components"]
                                        .into_iter()
                                        .filter_map(|key| Some((key, stack.get(key)?.clone())))
                                        .collect(),
                                ),
                                _ => value.clone(),
                            };
                            managed.insert(key, value);
                        }
                    }
                    Ok(Tag::Compound(managed))
                })
                .collect::<io::Result<_>>()?;
            managed.insert("Recipes", Tag::List(rows));
        }
        fields.insert("Offers", Tag::Compound(managed));
    }
    crate::trading::Trades::load(&fields)
}

fn object(tag: Option<&Tag>) -> io::Result<&Compound> {
    if let Some(Tag::Compound(fields)) = tag {
        Ok(fields)
    } else {
        Err(invalid("missing villager compound"))
    }
}

fn remembered(value: Tag) -> Tag {
    Tag::Compound([("value", value)].into_iter().collect())
}

pub(super) fn location(value: Option<&Tag>) -> io::Result<Option<[i32; 3]>> {
    match value {
        None => Ok(None),
        Some(Tag::IntArray(coords))
            if coords.len() == 3 && coords.iter().all(|n| n.unsigned_abs() < 30_000_000) =>
        {
            Ok(Some([coords[0], coords[1], coords[2]]))
        }
        _ => Err(invalid("invalid villager block position")),
    }
}

impl Mob {
    pub(super) fn save_villager(&self, tag: &mut Compound) {
        let v = &self.villager;
        tag.insert(
            "VillagerData",
            Tag::Compound(
                [
                    ("type", Tag::String(v.biome.into())),
                    ("profession", Tag::String(v.profession.into())),
                    ("level", Tag::Int(v.level)),
                ]
                .into_iter()
                .collect(),
            ),
        );
        tag.insert("VillagerDataFinalized", Tag::Byte(1));
        tag.insert("Xp", Tag::Int(v.xp));
        if self.kind == Kind::ZombieVillager {
            tag.insert(
                "ConversionTime",
                Tag::Int(self.conversion_time.map_or(-1, i32::from)),
            );
            if let Some(uuid) = v.curer {
                tag.insert("ConversionPlayer", player_tag(uuid));
            }
        } else {
            tag.insert("FoodLevel", Tag::Byte(v.food as i8));
            tag.insert(
                "Inventory",
                Tag::List(
                    v.inventory
                        .iter()
                        .flatten()
                        .map(|i| i.compound(None))
                        .collect(),
                ),
            );
            let mut memories = Compound::new();
            if v.ai.golem_ttl != 0 {
                memories.insert(
                    "minecraft:golem_detected_recently",
                    Tag::Compound(
                        [
                            ("value", Tag::Byte(1)),
                            ("ttl", Tag::Long(i64::from(v.ai.golem_ttl))),
                        ]
                        .into_iter()
                        .collect(),
                    ),
                );
            }
            for (name, pos) in [
                ("minecraft:home", v.home),
                ("minecraft:job_site", v.job),
                ("minecraft:potential_job_site", v.potential_job),
                ("minecraft:meeting_point", v.meeting),
            ] {
                if let Some(pos) = pos {
                    memories.insert(
                        name,
                        remembered(Tag::Compound(
                            [
                                ("dimension", Tag::String(v.dimension.id().into())),
                                ("pos", Tag::IntArray(pos.to_vec())),
                            ]
                            .into_iter()
                            .collect(),
                        )),
                    );
                }
            }
            for (name, tick) in [
                ("minecraft:last_slept", v.last_slept),
                ("minecraft:last_woken", v.last_woken),
                ("minecraft:last_worked_at_poi", v.last_worked),
            ] {
                if let Some(tick) = tick {
                    memories.insert(name, remembered(Tag::Long(tick)));
                }
            }
            tag.insert(
                "Brain",
                Tag::Compound(
                    [("memories", Tag::Compound(memories))]
                        .into_iter()
                        .collect(),
                ),
            );
            if let Some(pos) = v.ai.sleeping {
                tag.insert("sleeping_pos", Tag::IntArray(pos.to_vec()));
            }
            tag.insert("LastGossipDecay", Tag::Long(v.last_decay));
        }
        let mut entries = Vec::new();
        if let Some(scores) = &v.gossip {
            for (&id, values) in scores.iter() {
                for (kind, &value) in Villager::GOSSIP.into_iter().zip(values) {
                    if value != 0 {
                        entries.push(Tag::Compound(
                            [
                                ("Target", player_tag(id)),
                                ("Type", Tag::String(kind.into())),
                                ("Value", Tag::Int(i32::from(value))),
                            ]
                            .into_iter()
                            .collect(),
                        ));
                    }
                }
            }
        }
        tag.insert("Gossips", Tag::List(entries));
        v.trades.save(tag);
        if self.kind == Kind::ZombieVillager {
            tag.remove("LastRestock");
            tag.remove("RestocksToday");
        }
    }

    pub(super) fn load_villager(&mut self, tag: &Compound) -> io::Result<()> {
        let v = &mut self.villager;
        let data = object(tag.get("VillagerData"))?;
        let (Some(Tag::String(name)), Some(Tag::String(job)), Some(&Tag::Int(level @ 1..=5))) =
            (data.get("type"), data.get("profession"), data.get("level"))
        else {
            return Err(invalid("invalid villager type or level"));
        };
        v.biome = Villager::biome(&name.to_string_lossy())
            .ok_or_else(|| invalid("unsupported villager type"))?;
        v.profession = Villager::profession(&job.to_string_lossy())
            .ok_or_else(|| invalid("unsupported villager profession"))?;
        v.level = level;
        let Some(&Tag::Int(xp)) = tag.get("Xp") else {
            return Err(invalid("missing villager XP"));
        };
        v.xp = xp;
        if self.kind == Kind::ZombieVillager {
            self.conversion_time = match tag.get("ConversionTime") {
                Some(Tag::Int(-1)) => None,
                Some(&Tag::Int(n @ 1..=6000)) => Some(n as u16),
                _ => return Err(invalid("invalid zombie villager cure timer")),
            };
            v.curer = match tag.get("ConversionPlayer") {
                Some(Tag::IntArray(id)) if self.conversion_time.is_some() => {
                    Some(player_uuid(id, self.uuid)?)
                }
                None => None,
                _ => return Err(invalid("invalid zombie villager curer")),
            };
        } else {
            let (Some(&Tag::Byte(food)), Some(&Tag::Long(decay))) =
                (tag.get("FoodLevel"), tag.get("LastGossipDecay"))
            else {
                return Err(invalid("invalid villager values"));
            };
            v.food = i32::from(food);
            v.last_decay = decay;
            let Some(Tag::List(stacks)) = tag.get("Inventory") else {
                return Err(invalid("missing villager inventory"));
            };
            if stacks.len() > 8 {
                return Err(invalid("oversized villager inventory"));
            }
            for stack in stacks {
                if !v.restore_item(Item::parse(object(Some(stack))?)?) {
                    return Err(invalid("invalid villager inventory stack"));
                }
            }
            let memory = object(object(tag.get("Brain"))?.get("memories"))?;
            if let Some(entry) = memory.get("minecraft:golem_detected_recently") {
                let saved = object(Some(entry))?;
                let (Some(&Tag::Byte(1)), Some(&Tag::Long(ttl @ 1..=599))) =
                    (saved.get("value"), saved.get("ttl"))
                else {
                    return Err(invalid("invalid villager golem detection memory"));
                };
                v.ai.golem_ttl = ttl as u16;
            }
            for (name, slot) in [
                ("minecraft:home", &mut v.home),
                ("minecraft:job_site", &mut v.job),
                ("minecraft:potential_job_site", &mut v.potential_job),
                ("minecraft:meeting_point", &mut v.meeting),
            ] {
                if let Some(entry) = memory.get(name) {
                    let value = object(object(Some(entry))?.get("value"))?;
                    let Some(Tag::String(dim)) = value.get("dimension") else {
                        return Err(invalid("missing villager POI dimension"));
                    };
                    v.dimension = [
                        BuiltinDimension::Overworld,
                        BuiltinDimension::Nether,
                        BuiltinDimension::End,
                    ]
                    .into_iter()
                    .find(|d| *dim == d.id())
                    .ok_or_else(|| invalid("unknown villager POI dimension"))?;
                    *slot = Some(
                        location(value.get("pos"))?
                            .ok_or_else(|| invalid("missing villager POI position"))?,
                    );
                }
            }
            for (name, slot) in [
                ("minecraft:last_slept", &mut v.last_slept),
                ("minecraft:last_woken", &mut v.last_woken),
                ("minecraft:last_worked_at_poi", &mut v.last_worked),
            ] {
                if let Some(entry) = memory.get(name) {
                    let Some(&Tag::Long(tick)) = object(Some(entry))?.get("value") else {
                        return Err(invalid("invalid villager memory timestamp"));
                    };
                    *slot = Some(tick);
                }
            }
            v.ai.sleeping = location(tag.get("sleeping_pos"))?;
        }
        let Some(Tag::List(gossip)) = tag.get("Gossips") else {
            return Err(invalid("missing villager gossips"));
        };
        let mut rep = std::collections::BTreeMap::new();
        for entry in gossip {
            let values = object(Some(entry))?;
            let (Some(Tag::IntArray(target)), Some(Tag::String(kind)), Some(&Tag::Int(value))) = (
                values.get("Target"),
                values.get("Type"),
                values.get("Value"),
            ) else {
                return Err(invalid("malformed villager gossip"));
            };
            let index = Villager::GOSSIP
                .iter()
                .position(|&id| *kind == id)
                .ok_or_else(|| invalid("invalid gossip type"))?;
            if !(2..=i32::from(Villager::CAPS[index])).contains(&value) {
                return Err(invalid("invalid gossip value"));
            }
            rep.entry(player_uuid(target, self.uuid)?).or_insert([0; 5])[index] = value as u8;
        }
        if !rep.is_empty() {
            v.gossip = Some(std::sync::Arc::new(rep));
        }
        v.trades = load_trades(tag)?;
        let mut canonical = Compound::new();
        self.save_villager(&mut canonical);
        let keys = if self.kind == Kind::ZombieVillager {
            ZOMBIE_KEYS
        } else {
            KEYS
        };
        for &key in keys {
            let valid = match (tag.get(key), canonical.get(key)) {
                (Some(original), Some(saved))
                    if matches!(
                        key,
                        "VillagerData" | "Brain" | "Offers" | "Gossips" | "Inventory"
                    ) =>
                {
                    matches_managed(original, saved)
                }
                (original, saved) => original == saved,
            };
            if !valid {
                return Err(invalid("noncanonical villager snapshot"));
            }
        }
        Ok(())
    }
}
