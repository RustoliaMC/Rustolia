use super::{EntityContext, EntityPredicate, EntityView};
use crate::components::ComponentValueCodec;
use crate::predicates::{
    FoodPredicate, GameTypePredicate, InputPredicate, Ints, MapEntries, array, bounds::bound,
    decode, identifier, identifiers, invalid, object, optional, required, string,
    values::ClientInput, world::WorldView,
};
use crate::properties::GameMode;
use crate::registry::statistic_target;
use serde_json::Value;
use std::io;

pub trait PlayerView {
    fn level(&self) -> i32;
    fn food(&self) -> (i32, f32);
    fn game_mode(&self) -> GameMode;
    fn abilities_flying(&self) -> bool;
    fn statistic(&self, kind: &str, value: &str) -> i32;
    fn knows_recipe(&self, id: &str) -> bool;
    fn advancement(&self, id: &str) -> Option<&dyn AdvancementProgressView>;
    fn input(&self) -> ClientInput;
    fn world(&self) -> &dyn WorldView;

    /// Find the entity hit from the player's eye position along the view ray.
    /// Use the segment bounds inflated by 1, zero hit margin, and skip spectators.
    fn look_target(&self, range: f64) -> Option<&dyn EntityView>;
    fn has_line_of_sight(&self, target: &dyn EntityView) -> bool;
}

pub trait AdvancementProgressView {
    fn is_done(&self) -> bool;
    fn criterion_done(&self, name: &str) -> Option<bool>;
}

#[derive(Clone, Debug)]
pub enum AdvancementPredicate {
    Done(bool),
    Criteria(MapEntries<bool>),
}

impl AdvancementPredicate {
    pub fn from_json(value: &Value) -> io::Result<Self> {
        if let Some(done) = value.as_bool() {
            return Ok(Self::Done(done));
        }
        object(value)?
            .iter()
            .map(|(id, value)| Ok((id.clone(), decode(value)?)))
            .collect::<io::Result<_>>()
            .map(Self::Criteria)
    }

    pub fn matches(&self, progress: &dyn AdvancementProgressView) -> bool {
        match self {
            Self::Done(expected) => progress.is_done() == *expected,
            Self::Criteria(criteria) => criteria
                .iter()
                .all(|(name, &expected)| progress.criterion_done(name) == Some(expected)),
        }
    }
}

#[derive(Clone, Debug)]
pub struct StatMatcher {
    pub kind: String,
    pub stat: String,
    pub value: Ints,
}

impl StatMatcher {
    pub fn from_json(value: &Value, codecs: &impl ComponentValueCodec) -> io::Result<Self> {
        let fields = object(value)?;
        let kind = identifier(string(required(fields, "type")?)?)?;
        let stat = identifier(string(required(fields, "stat")?)?)?;
        let registry =
            statistic_target(&kind).ok_or_else(|| invalid(format!("unknown stat type {kind}")))?;
        codecs.validate_holder("minecraft:stat_type", &kind, false)?;
        codecs.validate_holder(registry, &stat, false)?;
        Ok(Self {
            kind,
            stat,
            value: bound(fields, "value")?,
        })
    }

    pub fn matches(&self, player: &dyn PlayerView) -> bool {
        self.value.matches(player.statistic(&self.kind, &self.stat))
    }
}

#[derive(Clone, Debug, Default)]
pub struct PlayerPredicate {
    pub level: Ints,
    pub food: FoodPredicate,
    pub gamemode: GameTypePredicate,
    pub stats: Vec<StatMatcher>,
    pub recipes: MapEntries<bool>,
    pub advancements: MapEntries<AdvancementPredicate>,
    pub looking_at: Option<EntityPredicate>,
    pub input: Option<InputPredicate>,
}

impl PlayerPredicate {
    pub const LOOKING_AT_RANGE: f64 = 100.0;

    pub fn from_json(value: &Value, codecs: &impl ComponentValueCodec) -> io::Result<Self> {
        let fields = object(value)?;
        Ok(Self {
            level: bound(fields, "level")?,
            food: optional(fields, "food", FoodPredicate::from_json)?.unwrap_or_default(),
            gamemode: optional(fields, "gamemode", GameTypePredicate::from_json)?
                .unwrap_or_default(),
            stats: optional(fields, "stats", |value| {
                array(value)?
                    .iter()
                    .map(|value| StatMatcher::from_json(value, codecs))
                    .collect::<io::Result<_>>()
            })?
            .unwrap_or_default(),
            recipes: optional(fields, "recipes", |value| {
                identifiers(value, |_, value| decode(value))
            })?
            .unwrap_or_default(),
            advancements: optional(fields, "advancements", |value| {
                identifiers(value, |_, value| AdvancementPredicate::from_json(value))
            })?
            .unwrap_or_default(),
            looking_at: optional(fields, "looking_at", |value| {
                EntityPredicate::from_json(value, codecs)
            })?,
            input: optional(fields, "input", InputPredicate::from_json)?,
        })
    }

    pub fn matches(&self, entity: &dyn EntityView, context: &EntityContext<'_>) -> bool {
        let Some(player) = entity.player() else {
            return false;
        };
        if !self.level.matches(player.level()) {
            return false;
        }
        let (food, saturation) = player.food();
        self.food.matches(food, saturation)
            && self.gamemode.matches(player.game_mode())
            && self.stats.iter().all(|stat| stat.matches(player))
            && self
                .recipes
                .iter()
                .all(|(recipe, &expected)| player.knows_recipe(recipe) == expected)
            && self.advancements.iter().all(|(id, predicate)| {
                player
                    .advancement(id)
                    .is_some_and(|progress| predicate.matches(progress))
            })
            && self.looking_at.as_ref().is_none_or(|predicate| {
                player
                    .look_target(Self::LOOKING_AT_RANGE)
                    .is_some_and(|target| {
                        let context = EntityContext {
                            world: player.world(),
                            origin: Some(entity.position()),
                            components: context.components,
                        };
                        predicate.matches(&context, Some(target))
                            && player.has_line_of_sight(target)
                    })
            })
            && self
                .input
                .is_none_or(|predicate| predicate.matches(player.input()))
    }
}
