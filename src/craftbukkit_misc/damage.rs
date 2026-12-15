use super::{Holder, Key, Location, Uuid, persistence::Tag};
use std::collections::BTreeMap;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CraftDamageEffect {
    Hurt,
    Thorns,
    Drowning,
    Burning,
    Poking,
    Freezing,
}

impl CraftDamageEffect {
    pub fn by_id(id: &str) -> Option<Self> {
        Some(match id.to_ascii_lowercase().as_str() {
            "hurt" => Self::Hurt,
            "thorns" => Self::Thorns,
            "drowning" => Self::Drowning,
            "burning" => Self::Burning,
            "poking" => Self::Poking,
            "freezing" => Self::Freezing,
            _ => return None,
        })
    }
    pub fn sound(self) -> &'static str {
        match self {
            Self::Hurt | Self::Thorns => "entity.player.hurt",
            Self::Drowning => "entity.player.hurt_drown",
            Self::Burning => "entity.player.hurt_on_fire",
            Self::Poking => "entity.player.hurt_sweet_berry_bush",
            Self::Freezing => "entity.player.hurt_freeze",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DamageScaling {
    Never,
    WhenCausedByLivingNonPlayer,
    Always,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DeathMessageType {
    Default,
    FallVariants,
    IntentionalGameDesign,
}

#[derive(Clone, Debug)]
pub struct DamageType {
    pub message_id: String,
    pub scaling: DamageScaling,
    pub effect: CraftDamageEffect,
    pub death_message: DeathMessageType,
    pub exhaustion: f32,
}

pub type CraftDamageType = Holder<DamageType>;

#[derive(Clone, Copy, Debug)]
pub struct DamageEntity {
    pub id: Uuid,
    pub world: Uuid,
    pub position: [f64; 3],
    pub living: bool,
    pub player: bool,
}

#[derive(Clone, Debug)]
pub struct CraftDamageSource {
    pub kind: CraftDamageType,
    pub causing: Option<DamageEntity>,
    pub direct: Option<DamageEntity>,
    position: Option<[f64; 3]>,
    pub context: BTreeMap<Key, Tag>,
}

impl CraftDamageSource {
    pub fn is_indirect(&self) -> bool {
        self.causing.map(|e| e.id) != self.direct.map(|e| e.id)
    }
    pub fn exhaustion(&self) -> f32 {
        self.kind.value.exhaustion
    }
    pub fn scales_with_difficulty(&self) -> bool {
        match self.kind.value.scaling {
            DamageScaling::Never => false,
            DamageScaling::Always => true,
            DamageScaling::WhenCausedByLivingNonPlayer => {
                self.causing.is_some_and(|e| e.living && !e.player)
            }
        }
    }
    fn location_at(&self, position: [f64; 3]) -> Location {
        Location {
            world: self.causing.map(|e| e.world),
            position,
        }
    }
    pub fn damage_location(&self) -> Option<Location> {
        self.position.map(|p| self.location_at(p))
    }
    pub fn source_location(&self) -> Option<Location> {
        self.position
            .or_else(|| self.direct.map(|e| e.position))
            .map(|p| self.location_at(p))
    }
}

impl PartialEq for CraftDamageSource {
    fn eq(&self, other: &Self) -> bool {
        self.kind.key == other.kind.key
            && self.causing.map(|e| e.id) == other.causing.map(|e| e.id)
            && self.direct.map(|e| e.id) == other.direct.map(|e| e.id)
            && self.damage_location() == other.damage_location()
    }
}

pub struct CraftDamageSourceBuilder(CraftDamageSource);
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct MissingDirectEntity;

impl CraftDamageSourceBuilder {
    pub fn new(kind: CraftDamageType) -> Self {
        Self(CraftDamageSource {
            kind,
            causing: None,
            direct: None,
            position: None,
            context: BTreeMap::new(),
        })
    }
    pub fn with_causing_entity(mut self, entity: DamageEntity) -> Self {
        self.0.causing = Some(entity);
        self
    }
    pub fn with_direct_entity(mut self, entity: DamageEntity) -> Self {
        self.0.direct = Some(entity);
        self
    }
    pub fn with_damage_location(mut self, location: &Location) -> Self {
        self.0.position = Some(location.position);
        self
    }
    pub fn with_damage_context(mut self, update: impl FnOnce(&mut BTreeMap<Key, Tag>)) -> Self {
        update(&mut self.0.context);
        self
    }
    pub fn build(self) -> Result<CraftDamageSource, MissingDirectEntity> {
        if self.0.causing.is_some() && self.0.direct.is_none() {
            return Err(MissingDirectEntity);
        }
        Ok(self.0)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn projectile_is_direct_entity_and_supplies_fallback_position() {
        let kind = Holder {
            key: "arrow".parse().unwrap(),
            value: DamageType {
                message_id: "arrow".into(),
                scaling: DamageScaling::WhenCausedByLivingNonPlayer,
                effect: CraftDamageEffect::Hurt,
                death_message: DeathMessageType::Default,
                exhaustion: 0.1,
            }
            .into(),
        };
        let shooter = DamageEntity {
            id: 1,
            world: 2,
            position: [0.0; 3],
            living: true,
            player: false,
        };
        let arrow = DamageEntity {
            id: 3,
            world: 4,
            position: [1.0; 3],
            living: false,
            player: false,
        };
        assert!(
            CraftDamageSourceBuilder::new(kind.clone())
                .with_causing_entity(shooter)
                .build()
                .is_err()
        );
        let direct_only = CraftDamageSourceBuilder::new(kind.clone())
            .with_direct_entity(arrow)
            .build()
            .unwrap();
        assert!(direct_only.is_indirect());
        assert_eq!(direct_only.source_location().unwrap().world, None);
        let source = CraftDamageSourceBuilder::new(kind)
            .with_causing_entity(shooter)
            .with_direct_entity(arrow)
            .build()
            .unwrap();
        assert!(source.is_indirect());
        assert!(source.scales_with_difficulty());
        assert_eq!(source.damage_location(), None);
        assert_eq!(
            source.source_location(),
            Some(Location {
                world: Some(2),
                position: [1.0; 3]
            })
        );
    }
}
