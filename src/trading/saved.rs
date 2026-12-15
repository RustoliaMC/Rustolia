//! AbstractVillager saves Offers. Villager saves the game clock of the last
//! restock and today's count. Customer leases and the last day checked are
//! transient. Refuse unsupported price predicates instead of losing them.
use super::*;

fn int(fields: &Compound, key: &str, default: i32) -> io::Result<i32> {
    match fields.get(key) {
        None => Ok(default),
        Some(&Tag::Int(n)) => Ok(n),
        _ => Err(invalid("invalid trade integer")),
    }
}

impl Offer {
    fn write(&self) -> Tag {
        let mut fields = Compound::new();
        fields.insert("buy", self.buy.compound(None));
        if let Some(item) = &self.buy_b {
            fields.insert("buyB", item.compound(None));
        }
        fields.insert("sell", self.sell.compound(None));
        for (name, value, default) in [
            ("uses", self.uses, 0),
            ("maxUses", self.max_uses, 4),
            ("xp", self.xp, 1),
            ("specialPrice", self.special, 0),
            ("demand", self.demand, 0),
        ] {
            if value != default {
                fields.insert(name, Tag::Int(value));
            }
        }
        if self.multiplier != 0. {
            fields.insert("priceMultiplier", Tag::Float(self.multiplier.to_bits()));
        }
        if !self.reward_exp {
            fields.insert("rewardExp", Tag::Byte(0));
        }
        if self.ignore_discounts {
            fields.insert("Paper.IgnoreDiscounts", Tag::Byte(1));
        }
        Tag::Compound(fields)
    }

    fn read(tag: &Tag) -> io::Result<Self> {
        let Tag::Compound(fields) = tag else {
            return Err(invalid("invalid merchant offer"));
        };
        let item = |key: &str| match fields.get(key) {
            Some(Tag::Compound(stack)) => Item::parse(stack),
            _ => Err(invalid("invalid trade item")),
        };
        let offer = Self {
            buy: item("buy")?,
            buy_b: fields.get("buyB").map(|_| item("buyB")).transpose()?,
            sell: item("sell")?,
            uses: int(fields, "uses", 0)?,
            max_uses: int(fields, "maxUses", 4)?,
            xp: int(fields, "xp", 1)?,
            special: int(fields, "specialPrice", 0)?,
            demand: int(fields, "demand", 0)?,
            multiplier: match fields.get("priceMultiplier") {
                Some(&Tag::Float(value)) => f32::from_bits(value),
                None => 0.,
                _ => return Err(invalid("invalid villager price multiplier")),
            },
            reward_exp: fields.get("rewardExp") != Some(&Tag::Byte(0)),
            ignore_discounts: fields.get("Paper.IgnoreDiscounts") == Some(&Tag::Byte(1)),
        };
        if &offer.write() != tag {
            return Err(invalid("unsupported merchant offer data"));
        }
        Ok(offer)
    }
}

impl Trades {
    pub(crate) fn load(fields: &Compound) -> io::Result<Self> {
        let offers: Option<Arc<[Offer]>> = match fields.get("Offers") {
            None => None,
            Some(Tag::Compound(offers)) if offers.is_empty() => Some(Arc::from([])),
            Some(Tag::Compound(offers)) if offers.len() == 1 => {
                let Some(Tag::List(rows)) = offers.get("Recipes") else {
                    return Err(invalid("invalid villager offer list"));
                };
                if rows.len() > 256 {
                    return Err(invalid("too many villager offers"));
                }
                Some(
                    rows.iter()
                        .map(Offer::read)
                        .collect::<io::Result<Vec<_>>>()?
                        .into(),
                )
            }
            _ => return Err(invalid("invalid villager offers")),
        };
        let last_restock = match fields.get("LastRestock") {
            None => 0,
            Some(&Tag::Long(time)) => time,
            _ => return Err(invalid("invalid villager restock time")),
        };
        let restocks = int(fields, "RestocksToday", 0)?;
        if !(0..=2).contains(&restocks) {
            return Err(invalid("invalid villager restock count"));
        }
        Ok(Self {
            offers,
            last_restock,
            restocks,
            ..Default::default()
        })
    }

    pub(crate) fn save(&self, fields: &mut Compound) {
        fields.insert("LastRestock", Tag::Long(self.last_restock));
        fields.insert("RestocksToday", Tag::Int(self.restocks));
        if let Some(offers) = &self.offers {
            let mut list = Compound::new();
            if !offers.is_empty() {
                list.insert(
                    "Recipes",
                    Tag::List(offers.iter().map(Offer::write).collect()),
                );
            }
            fields.insert("Offers", Tag::Compound(list));
        }
    }
}
