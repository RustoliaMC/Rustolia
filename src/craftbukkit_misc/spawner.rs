use super::{
    ItemStack,
    persistence::{Compound, Tag},
};

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct SpawnData {
    pub entity: Compound,
    pub custom_spawn_rules: Option<Compound>,
    pub equipment: Option<Compound>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct CannotSpawnAir;

pub trait PaperSharedSpawnerLogic {
    fn position(&self) -> [i32; 3];
    fn near_player(&self, position: [i32; 3]) -> bool;
    fn delay(&mut self, position: [i32; 3]);
    fn next_spawn_data(&self) -> Option<&SpawnData>;
    fn set_next_spawn_data(&mut self, data: SpawnData);

    fn activated(&self) -> bool {
        self.near_player(self.position())
    }
    fn reset_timer(&mut self) {
        self.delay(self.position());
    }
    fn set_spawned_item(
        &mut self,
        item: &ItemStack,
        encode: impl FnOnce(&ItemStack) -> Compound,
    ) -> Result<(), CannotSpawnAir> {
        if matches!(
            item.item.as_str(),
            "minecraft:air" | "minecraft:cave_air" | "minecraft:void_air"
        ) {
            return Err(CannotSpawnAir);
        }
        let equipment = self
            .next_spawn_data()
            .and_then(|data| data.equipment.clone());
        self.set_next_spawn_data(SpawnData {
            entity: Compound::from([
                ("id".into(), Tag::String("minecraft:item".into())),
                ("Item".into(), Tag::Compound(encode(item))),
            ]),
            custom_spawn_rules: None,
            equipment,
        });
        Ok(())
    }
}
