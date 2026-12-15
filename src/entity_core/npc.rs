//! NPC merchant, inventory pickup, and villager-data interfaces.

use super::BlockPos;

pub trait Npc {}

pub mod wanderingtrader {
    //! Wandering trader entity package.
}

pub mod villager {
    //! Villager entity package.

    use super::BlockPos;

    pub trait VillagerDataHolder {
        type Data;
        type VillagerType;

        fn villager_data(&self) -> &Self::Data;
        fn set_villager_data(&mut self, data: Self::Data);
        fn villager_data_finalized(&self) -> bool;
        fn set_villager_data_finalized(&mut self, finalized: bool);

        fn finalize_villager_type(
            &mut self,
            position: BlockPos,
            type_for_biome: impl FnOnce(BlockPos) -> Self::VillagerType,
            with_type: impl FnOnce(&Self::Data, Self::VillagerType) -> Self::Data,
        ) {
            if !self.villager_data_finalized() {
                self.set_villager_data(with_type(self.villager_data(), type_for_biome(position)));
                self.set_villager_data_finalized(true);
            }
        }
    }
}

pub use villager::VillagerDataHolder;

pub trait MerchantOffer {
    fn increase_uses(&mut self);
}

#[derive(Debug, Clone)]
pub struct ClientSideMerchant<P, O> {
    source: P,
    offers: Vec<O>,
    xp: i32,
}

impl<P, O> ClientSideMerchant<P, O> {
    pub fn new(source: P) -> Self {
        Self {
            source,
            offers: Vec::new(),
            xp: 0,
        }
    }
    pub fn trading_player(&self) -> &P {
        &self.source
    }
    pub fn set_trading_player(&mut self, _player: Option<P>) {}
    pub fn offers(&self) -> &[O] {
        &self.offers
    }
    pub fn offers_mut(&mut self) -> &mut [O] {
        &mut self.offers
    }
    pub fn override_offers(&mut self, offers: Vec<O>) {
        self.offers = offers;
    }
    pub fn is_client_side(&self, player_level_is_client_side: impl FnOnce(&P) -> bool) -> bool {
        player_level_is_client_side(&self.source)
    }
    pub fn still_valid(&self, player: &P, same_player: impl FnOnce(&P, &P) -> bool) -> bool {
        same_player(&self.source, player)
    }
    pub fn villager_xp(&self) -> i32 {
        self.xp
    }
    pub fn override_xp(&mut self, xp: i32) {
        self.xp = xp;
    }
    pub fn show_progress_bar(&self) -> bool {
        true
    }
    pub fn notify_trade_sound(&self) -> &'static str {
        "minecraft:entity.villager.yes"
    }
    pub fn notify_trade_updated<I>(&self, _item: &I) {}
}

impl<P, O: MerchantOffer> ClientSideMerchant<P, O> {
    pub fn notify_trade(&self, offer: &mut O) {
        offer.increase_uses();
    }

    pub fn notify_trade_at(&mut self, offer_index: usize) -> bool {
        let Some(offer) = self.offers.get_mut(offer_index) else {
            return false;
        };
        offer.increase_uses();
        true
    }
}

pub trait CarrierStack: Clone {
    fn count(&self) -> i32;
    fn set_count(&mut self, count: i32);
    fn is_empty(&self) -> bool {
        self.count() <= 0
    }
}

pub trait CarrierInventory<S>: Clone {
    fn can_add_item(&self, item: &S) -> bool;
    fn add_item(&mut self, item: &S) -> S;
    #[expect(
        clippy::wrong_self_convention,
        reason = "Mirrors the container method that replaces the receiver inventory"
    )]
    fn from_item_list(&mut self, items: Vec<S>);
    fn store_as_item_list(&self) -> Vec<S>;
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CarriedItemEntity<S> {
    pub stack: S,
    pub discarded: bool,
}

pub trait InventoryPickupEvents<S> {
    fn wants_to_pick_up(&mut self, stack: &S) -> bool;
    fn pickup_cancelled(&mut self, item: &CarriedItemEntity<S>, remaining: i32) -> bool;
    fn on_item_pickup(&mut self, item: &CarriedItemEntity<S>);
    fn take(&mut self, item: &CarriedItemEntity<S>, count: i32);
}

pub trait InventoryCarrier {
    type Stack: CarrierStack;
    type Inventory: CarrierInventory<Self::Stack>;
    const TAG_INVENTORY: &'static str = "Inventory";

    fn inventory(&self) -> &Self::Inventory;
    fn inventory_mut(&mut self) -> &mut Self::Inventory;

    fn pick_up_item(
        &mut self,
        item: &mut CarriedItemEntity<Self::Stack>,
        events: &mut impl InventoryPickupEvents<Self::Stack>,
    ) {
        if !events.wants_to_pick_up(&item.stack) || !self.inventory().can_add_item(&item.stack) {
            return;
        }
        let predicted = self.inventory().clone().add_item(&item.stack);
        if events.pickup_cancelled(item, predicted.count()) {
            return;
        }
        events.on_item_pickup(item);
        let remainder = self.inventory_mut().add_item(&item.stack);
        events.take(item, item.stack.count().wrapping_sub(remainder.count()));
        if remainder.is_empty() {
            item.discarded = true;
        } else {
            item.stack.set_count(remainder.count());
        }
    }

    fn read_inventory_from_tag(&mut self, items: Option<Vec<Self::Stack>>) {
        if let Some(items) = items {
            self.inventory_mut().from_item_list(items);
        }
    }

    fn write_inventory_to_tag(&self) -> Vec<Self::Stack> {
        self.inventory().store_as_item_list()
    }
}
