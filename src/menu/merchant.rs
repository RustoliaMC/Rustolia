//! MerchantMenu has two transient payment slots and a derived result.
//! The entity owner holds the source stock. The menu may only stage changes
//! against that snapshot. The visible copy includes per-customer prices.
use super::*;
use crate::nbt::{Compound, Tag};
use crate::protocol::put_varint;
use crate::trading::{Customer, Offer};
use std::sync::Arc;

pub(crate) const SELECT_TRADE: u32 = 52;
pub(crate) const MERCHANT_OFFERS: u32 = 53;

#[derive(Debug, Clone)]
pub(crate) struct Merchant {
    pub entity: i32,
    pub uuid: [u8; 16],
    pub customer: Arc<Customer>,
    pub wandering: bool,
    pub reputation: i32,
    pub profession: &'static str,
    pub level: i32,
    pub xp: i32,
    pub stock: Arc<[Offer]>,
    pub offers: Arc<[Offer]>,
}

#[derive(Debug, Clone)]
pub(super) struct Screen {
    merchant: Merchant,
    hint: i32,
    limit: usize,
}

struct Payment {
    index: usize,
    counts: [u8; 2],
}

impl Merchant {
    pub(crate) fn prices(stock: &Arc<[Offer]>, reputation: i32, hero: i32) -> Arc<[Offer]> {
        let mut offers = stock.clone();
        if reputation == 0 && hero == 0 {
            return offers;
        }
        for offer in Arc::make_mut(&mut offers) {
            if offer.ignore_discounts {
                continue;
            }
            let savings = (reputation as f32 * offer.multiplier).floor() as i32;
            offer.special = offer.special.wrapping_sub(savings);
            if hero > 0 {
                let modifier = f64::from(0.3f32 + 0.0625f32 * (hero - 1) as f32);
                let discount = (modifier * f64::from(offer.buy.count)).floor() as i32;
                offer.special = offer.special.wrapping_sub(discount.max(1));
            }
        }
        offers
    }
}

impl Menu {
    pub(crate) fn merchant(id: u8, merchant: Merchant) -> io::Result<Self> {
        if id == 0 || (merchant.entity != 0 && merchant.offers.is_empty()) || merchant.stock.len() != merchant.offers.len() {
            return Err(invalid("invalid merchant menu"));
        }
        Ok(Self {
            id,
            top: vec![None; 3],
            merchant: Some(Box::new(Screen {
                merchant,
                hint: 0,
                limit: usize::MAX,
            })),
            ..Self::inventory()
        })
    }

    pub(crate) fn trader(&self) -> Option<&Merchant> {
        self.merchant.as_ref().map(|s| &s.merchant)
    }

    pub(crate) fn trade_hint(&self) -> i32 {
        self.merchant.as_ref().map_or(0, |screen| screen.hint)
    }

    /// Replay only the approved prefix when a plugin cancels one of the
    /// repeated purchases in a shift click.
    pub(crate) fn limit_trades(&mut self, limit: usize) {
        if let Some(screen) = self.merchant.as_mut() {
            screen.limit = limit;
        }
    }

    pub(crate) fn update_merchant(
        &mut self,
        merchant: Merchant,
        registry: &RegistrySnapshot,
    ) -> io::Result<()> {
        let screen = self
            .merchant
            .as_mut()
            .ok_or_else(|| invalid("missing villager lease"))?;
        screen.merchant = merchant;
        screen.limit = usize::MAX;
        self.refresh_trade(registry)
    }

    pub(crate) fn open_merchant_packet(&self, registry: &RegistrySnapshot) -> io::Result<Vec<u8>> {
        let merchant = self
            .trader()
            .ok_or_else(|| invalid("missing villager lease"))?;
        let key = if merchant.wandering {
            "entity.minecraft.wandering_trader".to_owned()
        } else {
            let job = merchant
                .profession
                .strip_prefix("minecraft:")
                .ok_or_else(|| invalid("unknown villager profession"))?;
            format!("entity.minecraft.villager.{job}")
        };
        let mut title = Compound::new();
        title.insert("translate", Tag::String(key.into()));
        self.open_with_title(Tag::Compound(title), registry)
    }

    pub(crate) fn trade_packet(&self, registry: &RegistrySnapshot) -> io::Result<Vec<u8>> {
        let trader = self
            .trader()
            .ok_or_else(|| invalid("missing villager lease"))?;
        let mut packet = self.close_packet();
        put_varint(&mut packet, trader.offers.len());
        for offer in trader.offers.iter() {
            cost_bytes(&mut packet, registry, &offer.buy)?;
            write_stack(&mut packet, registry, Some(&offer.sell))?;
            packet.push(offer.buy_b.is_some() as u8);
            if let Some(cost) = &offer.buy_b {
                cost_bytes(&mut packet, registry, cost)?;
            }
            packet.push(offer.exhausted() as u8);
            for n in [offer.uses, offer.max_uses, offer.xp, offer.special] {
                packet.extend(n.to_be_bytes());
            }
            packet.extend(offer.multiplier.to_be_bytes());
            packet.extend(offer.demand.to_be_bytes());
        }
        put_varint(&mut packet, trader.level as usize);
        put_varint(&mut packet, trader.xp as u32 as usize);
        packet.extend([u8::from(!trader.wandering); 2]); // show progress, can restock
        Ok(packet)
    }

    /// MerchantOffers.getRecipeFor treats hint zero as an unrestricted
    /// search. It returns the first matching price even when out of stock.
    fn payment(&self, registry: &RegistrySnapshot) -> io::Result<Option<Payment>> {
        let Some(screen) = &self.merchant else {
            return Ok(None);
        };
        let offers = &screen.merchant.offers;
        let hint = screen.hint as usize;
        let first = usize::from(self.top[0].is_none());
        for a in [first, 1 - first] {
            let Some(input) = &self.top[a] else { continue };
            for (index, offer) in offers.iter().enumerate() {
                if hint > 0 && hint < offers.len() && hint != index {
                    continue;
                }
                let Some(counts) = payment_counts(offer, input, self.top[1 - a].as_ref(), a, registry)? else {
                    continue;
                };
                if offer.exhausted() {
                    break;
                }
                return Ok(Some(Payment { index, counts }));
            }
        }
        Ok(None)
    }

    pub(crate) fn active_trade(&self, registry: &RegistrySnapshot) -> io::Result<Option<usize>> {
        Ok(self.payment(registry)?.map(|payment| payment.index))
    }

    pub(super) fn refresh_trade(&mut self, registry: &RegistrySnapshot) -> io::Result<()> {
        self.top[2] = self
            .payment(registry)?
            .map(|p| self.trader().unwrap().offers[p.index].sell.clone());
        Ok(())
    }

    pub(super) fn take_trade(
        &mut self,
        inventory: &mut Inventory,
        click: &Click,
        registry: &RegistrySnapshot,
        changes: &mut Changes,
    ) -> io::Result<()> {
        if self.drag.take().is_some() {
            return Ok(());
        }
        let repeat = click.input == ContainerInput::QuickMove
            || click.input == ContainerInput::Throw && click.button == 1;
        let limit = self.merchant.as_ref().unwrap().limit;
        while changes.traded.len() < limit {
            let Some(payment) = self.payment(registry)? else {
                break;
            };
            let offer = &self.trader().unwrap().offers[payment.index];
            if self.top[2].as_ref() != Some(&offer.sell) {
                break;
            }
            let output = offer.sell.clone();
            if !self.move_combined_output(output.clone(), inventory, click, registry, changes)? {
                break;
            }
            debit(&mut self.top[..2], payment.counts);
            let shown = &mut self.merchant.as_mut().unwrap().merchant.offers;
            Arc::make_mut(shown)[payment.index].uses += 1;
            changes.traded.push(payment.index);
            self.refresh_trade(registry)?;
            if !repeat || self.top[2].as_ref().is_none_or(|item| item.id != output.id) {
                break;
            }
        }
        Ok(())
    }

    /// MerchantMenu.tryMoveItems returns previous inputs in reverse order,
    /// then fills each requested cost from main storage before the hotbar.
    pub(crate) fn select_trade(
        &mut self,
        inventory: &mut Inventory,
        index: i32,
        registry: &RegistrySnapshot,
    ) -> io::Result<Vec<usize>> {
        self.validate(inventory, registry)?;
        let Some(offer) = self
            .trader()
            .and_then(|m| m.offers.get(index as usize))
            .cloned()
        else {
            return Ok(Vec::new());
        };
        let old = self.clone();
        let previous = inventory.clone();
        self.merchant.as_mut().unwrap().hint = index;
        for slot in 0..2 {
            let Some(stack) = &self.top[slot] else {
                continue;
            };
            let max = metadata(registry, stack)?.max_stack_size;
            let initial = stack.count;
            for empty in [false, true] {
                for raw in (3..39).rev() {
                    let dest = &mut inventory[self.player_index(raw).unwrap()];
                    if dest.is_none() == empty {
                        action::insert(&mut self.top[slot], dest, max, max);
                        if self.top[slot].is_none() {
                            break;
                        }
                    }
                }
                if self.top[slot].is_none() {
                    break;
                }
            }
            if self.top[slot]
                .as_ref()
                .is_some_and(|stack| stack.count == initial)
            {
                break;
            }
        }
        if self.top[..2].iter().all(Option::is_none) {
            for (slot, cost) in std::iter::once(&offer.buy).chain(&offer.buy_b).enumerate() {
                for raw in 3..39 {
                    let src = &mut inventory[self.player_index(raw).unwrap()];
                    let Some(stack) = src.as_ref().filter(|item| matches_cost(cost, item)) else {
                        continue;
                    };
                    let max = metadata(registry, stack)?.max_stack_size;
                    action::insert(src, &mut self.top[slot], max, max);
                    if self.top[slot]
                        .as_ref()
                        .is_some_and(|item| item.count >= max)
                    {
                        break;
                    }
                }
            }
        }
        self.refresh_trade(registry)?;
        Ok((0..39)
            .filter(|&i| self.slot(i, inventory) != old.slot(i, &previous))
            .collect())
    }
}

impl Offer {
    pub(crate) fn take_payment(&self, inputs: &mut [Option<Item>; 2], registry: &RegistrySnapshot) -> io::Result<bool> {
        for a in 0..2 {
            if let Some(first) = &inputs[a]
                && let Some(counts) = payment_counts(self, first, inputs[1 - a].as_ref(), a, registry)?
            {
                debit(inputs, counts);
                return Ok(true);
            }
        }
        Ok(false)
    }
}

fn debit(inputs: &mut [Option<Item>], counts: [u8; 2]) {
    for (slot, cost) in inputs.iter_mut().zip(counts) {
        if cost != 0 {
            let input = slot.as_mut().expect("checked payment");
            input.count -= cost;
            if input.count == 0 {
                *slot = None;
            }
        }
    }
}

fn payment_counts(
    offer: &Offer,
    first: &Item,
    second: Option<&Item>,
    first_slot: usize,
    registry: &RegistrySnapshot,
) -> io::Result<Option<[u8; 2]>> {
    if !matches_cost(&offer.buy, first) {
        return Ok(None);
    }
    let price = offer.cost(registry)?.count;
    if first.count < price {
        return Ok(None);
    }
    let extra = match (&offer.buy_b, second) {
        (None, None) => 0,
        (Some(cost), Some(held)) if matches_cost(cost, held) && held.count >= cost.count => cost.count,
        _ => return Ok(None),
    };
    let mut counts = [price, extra];
    counts.rotate_left(first_slot);
    Ok(Some(counts))
}

// ItemCost.test only checks the listed components. A renamed water bottle
// still satisfies the trader, a different potion in the same item does not.
fn matches_cost(cost: &Item, item: &Item) -> bool {
    cost.id == item.id
        && cost
            .components()
            .iter()
            .all(|(key, value)| item.components().get(&key.to_string_lossy()) == Some(value))
}

// ItemCost.STREAM_CODEC uses a registry holder and an exact predicate.
fn cost_bytes(bytes: &mut Vec<u8>, registry: &RegistrySnapshot, cost: &Item) -> io::Result<()> {
    metadata(registry, cost)?;
    let id = registry
        .id("minecraft:item", &cost.id)
        .ok_or_else(|| invalid("missing trade item"))?;
    put_varint(bytes, id as usize);
    put_varint(bytes, cost.count as usize);
    wire::write_predicate(bytes, registry, cost)
}
