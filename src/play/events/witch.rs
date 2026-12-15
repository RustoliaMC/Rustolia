use super::{Arc, ChunkData, HitMob, Item, TickWorld};

pub type WitchEvents = Arc<dyn Fn(WitchEvent) -> Option<Item> + Send + Sync>;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum WitchAction {
    Ready,
    Consume,
    Throw,
}

pub struct WitchEvent {
    pub entity: i32,
    pub mob: HitMob,
    pub action: WitchAction,
    pub target: Option<(i32, Option<HitMob>)>,
    pub potion: Item,
    pub chunk: Arc<ChunkData>,
    pub owner: Arc<TickWorld>,
}
