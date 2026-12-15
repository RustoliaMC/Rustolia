//! Explicit host access for Paper's internal service bridge.

use super::{
    Key,
    entity::poi::Occupancy,
    persistence::{PersistentDataKey, PersistentDataType},
    text::{Component, ComponentContext},
    world::damagesource::{CombatEntry, FallLocationType},
};
use std::io;

pub struct RestrictedPredicate<F> {
    pub predicate: F,
    pub restricted: bool,
}
impl<F> RestrictedPredicate<F> {
    pub fn test<S>(&self, source: &S) -> bool
    where
        F: Fn(&S) -> bool,
    {
        (self.predicate)(source)
    }
}

pub trait VersionFetcher {
    fn cache_time_millis(&self) -> i64;
    fn version_message(&self, server_version: &str) -> Component;
}

#[derive(Debug, Clone, Copy, Default)]
pub struct DummyVersionFetcher;
impl VersionFetcher for DummyVersionFetcher {
    fn cache_time_millis(&self) -> i64 {
        -1
    }
    fn version_message(&self, _server_version: &str) -> Component {
        let mut message = Component::text("Unable to check for updates. No version provider set.");
        message.style.color = Some(super::text::TextColor::Red);
        message
    }
}

pub trait InternalApiBridge: ComponentContext {
    type Biome;
    type Profile;
    type SkinParts;
    type Pose;
    type DamageSource;
    type DamageSourceBuilder;
    type DamageEffect;
    type SpawnCategory;
    type Item;
    type AttributeDefaults;
    type Plugin;
    type PluginLifecycle;
    type Statistic;
    type EnchantmentOffer;
    type GameRule<T>;

    fn construct_legacy_custom_biome(&self) -> Self::Biome;
    fn create_entity_combat_entry(
        &self,
        entity: &Self::Entity,
        source: Self::DamageSource,
        damage: f32,
    ) -> CombatEntry<Self::DamageSource>;
    fn create_combat_entry(
        &self,
        source: Self::DamageSource,
        damage: f32,
        location: Option<FallLocationType>,
        distance: f32,
    ) -> CombatEntry<Self::DamageSource> {
        CombatEntry::new(source, damage, location, distance)
    }
    fn restricted<F>(&self, predicate: F, restricted: bool) -> RestrictedPredicate<F> {
        RestrictedPredicate {
            predicate,
            restricted,
        }
    }
    fn default_mannequin_profile(&self) -> Self::Profile;
    fn all_skin_parts(&self) -> Self::SkinParts;
    fn default_mannequin_description(&self) -> Component;
    fn legacy_game_rule_bridge<M, L>(
        &self,
        rule: Self::GameRule<M>,
        from_legacy: impl Fn(L) -> M + 'static,
        to_legacy: impl Fn(M) -> L + 'static,
    ) -> Self::GameRule<L>;
    fn valid_mannequin_poses(&self) -> &[Self::Pose];
    fn create_occupancy(&self, name: &str) -> Option<Occupancy> {
        match name {
            "HAS_SPACE" => Some(Occupancy::HasSpace),
            "IS_OCCUPIED" => Some(Occupancy::IsOccupied),
            "ANY" => Some(Occupancy::Any),
            _ => None,
        }
    }
    fn create_damage_source_builder(&self, damage_type: &Key) -> Self::DamageSourceBuilder;
    fn damage_effect(&self, key: &str) -> Option<Self::DamageEffect>;
    fn translation_key(&self, entity_type: &Key) -> Option<String>;
    fn spawn_category(&self, entity_type: &Key) -> Option<Self::SpawnCategory>;
    fn version_fetcher(&self) -> &dyn VersionFetcher {
        &DummyVersionFetcher
    }
    fn deserialize_item(&self, data: &[u8]) -> io::Result<Self::Item>;
    fn has_default_entity_attributes(&self, entity_type: &Key) -> bool {
        self.default_entity_attributes(entity_type).is_some()
    }
    fn default_entity_attributes(&self, entity_type: &Key) -> Option<Self::AttributeDefaults>;
    fn statistic_criteria_key(&self, statistic: &Self::Statistic) -> String;
    fn create_plugin_lifecycle_event_manager(
        &self,
        plugin: &Self::Plugin,
        registration_check: impl Fn() -> bool + Send + Sync + 'static,
    ) -> Self::PluginLifecycle;
    fn create_empty_stack(&self) -> Self::Item;
    fn create_persistent_data_key<T: PersistentDataType>(
        &self,
        key: Key,
        data_type: T,
    ) -> PersistentDataKey<T> {
        PersistentDataKey::of(key, data_type)
    }
    fn roll_enchantment_offers(
        &self,
        target: &Self::Item,
        seed: i32,
        bookshelf_count: i32,
        offer_amount: i32,
    ) -> Option<Vec<Option<Self::EnchantmentOffer>>>;
}
