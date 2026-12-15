//! Block events from both Java namespaces.
use super::*;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PrimeReason {
    Explosion,
    Fire,
    Item,
    Projectile,
    Redstone,
}

payload! { TNTPrimeEvent {
    block: BlockSnapshot, reason: PrimeReason, primer_entity: Option<Handle>,
} }
payload! { BellRevealRaiderEvent { block: BlockSnapshot, raider: Handle } }
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct BlockBreakProgress(f32);

impl BlockBreakProgress {
    pub fn get(self) -> f32 {
        self.0
    }
}

impl TryFrom<f32> for BlockBreakProgress {
    type Error = InvalidField;

    fn try_from(progress: f32) -> Result<Self, Self::Error> {
        if !(0.0..=1.0).contains(&progress) {
            return Err(InvalidField {
                field: "block break progress",
                requirement: "in 0.0..=1.0",
            });
        }
        Ok(Self(progress))
    }
}

payload! { BlockBreakProgressUpdateEvent { block: BlockSnapshot, progress: BlockBreakProgress, entity: Handle } }

#[derive(Clone, Debug, PartialEq)]
pub struct Sound {
    pub key: Key,
    pub source: Key,
    pub volume: f32,
    pub pitch: f32,
    pub seed: Option<i64>,
}

payload! { BlockLockCheckEvent {
    block: BlockSnapshot, block_state: Handle, player: Handle, held_item: ItemStack,
    locked_message: Option<Component> => set_locked_message,
    locked_sound: Option<Sound> => set_locked_sound,
} defaults {
    custom_key_item: Option<ItemStack> => set_custom_key_item = None,
    result: EventResult => set_result = EventResult::Default,
} }

impl BlockLockCheckEvent {
    pub fn key_item(&self) -> ItemStack {
        self.custom_key_item()
            .unwrap_or_else(|| self.held_item.clone())
    }

    pub fn set_key_item(&self, item: ItemStack) {
        self.set_custom_key_item(Some(item));
    }

    pub fn reset_key_item(&self) {
        self.set_custom_key_item(None);
    }

    pub fn is_using_custom_key_item(&self) -> bool {
        self.custom_key_item.borrow().is_some()
    }

    pub fn deny(&self, message: Option<Component>, sound: Option<Sound>) {
        self.set_result(EventResult::Deny);
        self.set_locked_message(message);
        self.set_locked_sound(sound);
    }
}

payload! { BeaconActivatedEvent { block: BlockSnapshot, beacon: Handle } }
payload! { BlockPreDispenseEvent { block: BlockSnapshot, item_stack: ItemStack, slot: i32 } }
