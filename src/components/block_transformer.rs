//! Ordered block transforms. The interaction context provides region-owned
//! world, item, plugin, and registry operations.
use super::{identifier, invalid};
use serde::{Deserialize, Deserializer, de::Error as _};
use serde_json::Value;
use std::io;

pub type BlockPosition = [i32; 3];

#[derive(Clone, Copy, Debug, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum Direction {
    Down,
    Up,
    North,
    South,
    West,
    East,
}

#[derive(Clone, Copy, Debug, Default, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum DropStrategy {
    ClickedFace,
    #[default]
    FromMiddle,
}

#[derive(Clone, Copy, Debug, Default, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum TransformParticle {
    #[default]
    None,
    Scrape,
    WaxOn,
    WaxOff,
}

impl TransformParticle {
    pub fn level_event(self) -> Option<u32> {
        match self {
            Self::None => None,
            Self::WaxOn => Some(3003),
            Self::WaxOff => Some(3004),
            Self::Scrape => Some(3005),
        }
    }
}

#[derive(Clone, Copy, Debug, Default, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum TransformType {
    #[default]
    SingleBlock,
    CopperChest,
}

#[derive(Clone, Debug, Deserialize)]
pub struct BlockTransformData<P = Value, S = Value> {
    pub block_state_provider: P,
    #[serde(default)]
    pub sound: Option<S>,
    #[serde(default)]
    pub particle: TransformParticle,
    #[serde(default)]
    pub disallowed_faces: Vec<Direction>,
    #[serde(default, deserialize_with = "loot_key")]
    pub loot: Option<String>,
    #[serde(default)]
    pub drop_strategy: DropStrategy,
    #[serde(default = "enabled")]
    pub update_from_neighbors: bool,
    #[serde(default)]
    pub transform_type: TransformType,
    #[serde(default = "enabled")]
    pub consume_on_use: bool,
    #[serde(default, deserialize_with = "item_damage")]
    pub item_damage_per_use: i32,
}

fn enabled() -> bool {
    true
}

fn loot_key<'de, D: Deserializer<'de>>(deserializer: D) -> Result<Option<String>, D::Error> {
    let value = String::deserialize(deserializer)?;
    identifier(&value).map(Some).map_err(D::Error::custom)
}

fn item_damage<'de, D: Deserializer<'de>>(deserializer: D) -> Result<i32, D::Error> {
    let value = i32::deserialize(deserializer)?;
    if value < 0 {
        Err(D::Error::custom("negative damage per use"))
    } else {
        Ok(value)
    }
}

impl<P, S> BlockTransformData<P, S> {
    /// The programmatic Canvas builder defaults to one point of item damage.
    pub fn new(block_state_provider: P) -> Self {
        Self {
            block_state_provider,
            sound: None,
            particle: TransformParticle::None,
            disallowed_faces: Vec::new(),
            loot: None,
            drop_strategy: DropStrategy::FromMiddle,
            update_from_neighbors: true,
            transform_type: TransformType::SingleBlock,
            consume_on_use: true,
            item_damage_per_use: 1,
        }
    }
}

#[derive(Clone, Debug)]
pub struct BlockTransformer<P = Value, S = Value> {
    pub transforms: Vec<BlockTransformData<P, S>>,
}

impl BlockTransformer {
    pub fn from_json(value: &Value) -> io::Result<Self> {
        let transforms = value
            .as_array()
            .ok_or_else(|| invalid("expected a list of block transforms"))?;
        if !(1..=200).contains(&transforms.len()) {
            return Err(invalid("expected 1 to 200 block transforms"));
        }
        let transforms = transforms
            .iter()
            .map(|value| {
                if !value.is_object() {
                    return Err(invalid("expected a block transform object"));
                }
                let transform: BlockTransformData =
                    Deserialize::deserialize(value).map_err(invalid)?;
                if transform.block_state_provider.is_null() {
                    return Err(invalid("missing block state provider"));
                }
                Ok(transform)
            })
            .collect::<io::Result<_>>()?;
        Ok(Self { transforms })
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum InteractionResult {
    Pass,
    Success,
}

pub trait TransformContext<P, S> {
    type State;

    fn clicked_position(&self) -> BlockPosition;
    fn clicked_face(&self) -> Direction;
    fn is_main_hand(&self) -> bool;
    fn offhand_has_blocks_attacks(&self) -> bool;
    fn secondary_use_active(&self) -> bool;
    fn has_player(&self) -> bool;
    fn is_server_player(&self) -> bool;
    fn has_infinite_materials(&self) -> bool;
    fn is_server_level(&self) -> bool;
    fn item_is_stackable(&self) -> bool;
    fn provide_state(&mut self, provider: &P, pos: BlockPosition) -> Option<Self::State>;
    fn update_from_neighbors(&mut self, pos: BlockPosition, state: Self::State) -> Self::State;
    fn allow_block_change(&mut self, pos: BlockPosition, state: &Self::State) -> bool;
    fn force_held_slot(&mut self);
    fn trigger_item_used_on_block(&mut self, pos: BlockPosition);
    fn block_state(&self, pos: BlockPosition) -> Self::State;
    fn drop_interaction_loot(
        &mut self,
        loot: &str,
        pos: BlockPosition,
        old: &Self::State,
        face: Direction,
        strategy: DropStrategy,
    );
    fn consume_item(&mut self, count: u8);
    fn damage_item(&mut self, amount: i32);
    fn set_block_immediate(&mut self, pos: BlockPosition, state: &Self::State);
    /// An absent sound selects the registered empty sound.
    fn play_block_sound(&mut self, pos: BlockPosition, sound: Option<&S>);
    fn send_level_event(&mut self, pos: BlockPosition, event: u32);
    fn block_change_game_event(&mut self, pos: BlockPosition, state: &Self::State);
    /// Returns the connected half for a non-single copper chest.
    fn copper_chest_neighbor(&self, pos: BlockPosition, old: &Self::State)
    -> Option<BlockPosition>;
}

impl<P, S> BlockTransformer<P, S> {
    pub fn transform_block(&self, context: &mut impl TransformContext<P, S>) -> InteractionResult {
        if context.is_main_hand()
            && context.offhand_has_blocks_attacks()
            && !context.secondary_use_active()
        {
            return InteractionResult::Pass;
        }
        let pos = context.clicked_position();
        let face = context.clicked_face();
        for transform in &self.transforms {
            if transform.disallowed_faces.contains(&face) {
                continue;
            }
            let Some(mut state) = context.provide_state(&transform.block_state_provider, pos)
            else {
                continue;
            };
            if transform.update_from_neighbors {
                state = context.update_from_neighbors(pos, state);
            }
            if !context.allow_block_change(pos, &state) {
                if context.item_is_stackable()
                    && !context.has_infinite_materials()
                    && context.is_server_player()
                {
                    context.force_held_slot();
                }
                return InteractionResult::Pass;
            }
            if context.is_server_player() {
                context.trigger_item_used_on_block(pos);
            }
            let old = context.block_state(pos);
            if let Some(loot) = transform
                .loot
                .as_deref()
                .filter(|_| context.is_server_level())
            {
                context.drop_interaction_loot(loot, pos, &old, face, transform.drop_strategy);
            }
            if context.item_is_stackable() {
                context.consume_item(transform.consume_on_use.into());
            } else if context.has_player() {
                context.damage_item(transform.item_damage_per_use);
            }
            context.set_block_immediate(pos, &state);
            context.play_block_sound(pos, transform.sound.as_ref());
            let event = transform.particle.level_event();
            if let Some(event) = event {
                context.send_level_event(pos, event);
            }
            context.block_change_game_event(pos, &state);
            if transform.transform_type == TransformType::CopperChest
                && let Some(neighbor) = context.copper_chest_neighbor(pos, &old)
            {
                let state = context.block_state(neighbor);
                context.block_change_game_event(neighbor, &state);
                if let Some(event) = event {
                    context.send_level_event(neighbor, event);
                }
            }
            return InteractionResult::Success;
        }
        InteractionResult::Pass
    }
}
