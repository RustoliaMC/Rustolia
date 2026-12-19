// SPDX-License-Identifier: GPL-3.0-only
use crate::{HostBridge, Result, Uuid, pdc::NamespacedKey, region::WorldRegionizer};
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Location {
    pub world: Uuid,
    pub x: f64,
    pub y: f64,
    pub z: f64,
    pub yaw: f32,
    pub pitch: f32,
}
impl Location {
    pub fn chunk(self) -> (i32, i32) {
        (
            (self.x.floor() as i32).div_euclid(16),
            (self.z.floor() as i32).div_euclid(16),
        )
    }
}
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Vector3 {
    pub x: f64,
    pub y: f64,
    pub z: f64,
}
impl Vector3 {
    pub const fn new(x: f64, y: f64, z: f64) -> Self {
        Self { x, y, z }
    }
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct BlockPos {
    pub x: i32,
    pub y: i32,
    pub z: i32,
}
#[derive(Clone, Debug)]
pub struct BlockState {
    pub pos: BlockPos,
    pub material: NamespacedKey,
    pub properties: Vec<(String, String)>,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Difficulty {
    Peaceful,
    Easy,
    Normal,
    Hard,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Weather {
    Clear,
    Rain,
    Thunder,
}
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Border {
    pub x: f64,
    pub z: f64,
    pub diameter: f64,
}
#[derive(Clone, Debug)]
pub struct WorldInfo {
    pub name: String,
    pub id: Uuid,
    pub dimension: NamespacedKey,
    pub seed: i64,
    pub time: u64,
    pub climate: Weather,
    pub boundary: Border,
    pub rules: Vec<(String, String)>,
    pub level: Difficulty,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct ParticleOptions {
    pub offset: Vector3,
    pub speed: f32,
    pub color: Option<u32>,
    pub scale: Option<f32>,
    pub block: Option<NamespacedKey>,
    pub item: Option<NamespacedKey>,
}

/// A world ID does not grant ownership. Query blocks from the region scheduler.
pub struct World<'a> {
    pub id: Uuid,
    host: &'a dyn crate::HostBridge,
}

impl crate::PluginContext {
    pub fn world(&self, id: Uuid) -> World<'_> {
        World {
            id,
            host: self.0.as_ref(),
        }
    }
}

impl World<'_> {
    pub fn regionizer(&self) -> WorldRegionizer<'_> {
        WorldRegionizer {
            host: self.host,
            world: self.id,
        }
    }

    pub fn chunk(&self, x: i32, z: i32) -> Chunk<'_> {
        Chunk {
            world: self.id,
            x,
            z,
            host: self.host,
        }
    }

    pub fn block(&self, pos: BlockPos) -> Block<'_> {
        Block {
            world: self.id,
            pos,
            host: self.host,
        }
    }

    pub fn is_chunk_loaded(&self, cx: i32, cz: i32) -> Result<bool> {
        self.host.is_chunk_loaded(self.id, cx, cz)
    }

    pub fn is_chunk_generated(&self, cx: i32, cz: i32) -> Result<bool> {
        self.host.is_chunk_generated(self.id, cx, cz)
    }

    pub fn is_slime_chunk(&self, cx: i32, cz: i32) -> Result<bool> {
        Ok(is_slime_chunk(self.info()?.seed, cx, cz))
    }

    pub fn chunk_count(&self) -> Result<usize> {
        self.host.chunk_count(self.id)
    }

    pub fn entity_count(&self) -> Result<usize> {
        self.host.entity_count(self.id)
    }

    /// Request a world save through the host.
    pub fn save(&self) -> Result {
        self.host.save_world(self.id)
    }

    pub fn info(&self) -> crate::Result<WorldInfo> {
        self.host.world_info(self.id)
    }

    pub fn get_block(&self, pos: BlockPos) -> crate::Result<BlockState> {
        self.host.get_block(self.id, pos)
    }

    /// Change a resident block from its owning region.
    pub fn set_block(&self, state: BlockState, physics: bool) -> crate::Result {
        self.host.set_block(self.id, state, physics)
    }

    /// Returns the number of blocks changed.
    pub fn set_blocks(&self, states: &[BlockState], physics: bool) -> crate::Result<u32> {
        self.host.set_blocks(self.id, states, physics)
    }

    pub fn highest_block_y(&self, x: i32, z: i32) -> crate::Result<i32> {
        self.host.get_highest_block_y(self.id, x, z)
    }

    pub fn spawn_entity(&self, pos: Vector3, kind: &NamespacedKey) -> crate::Result<Uuid> {
        self.host.spawn_entity(self.id, pos, kind)
    }

    pub fn drop_item(
        &self,
        pos: Vector3,
        stack: &crate::inventory::ItemStack,
    ) -> crate::Result<Uuid> {
        self.host.drop_item(self.id, pos, stack)
    }

    pub fn play_sound(
        &self,
        pos: Vector3,
        sound: &NamespacedKey,
        volume: f32,
        pitch: f32,
    ) -> crate::Result {
        self.host
            .play_world_sound(self.id, pos, sound, volume, pitch)
    }

    pub fn spawn_particle_styled(
        &self,
        pos: Vector3,
        kind: &NamespacedKey,
        count: u32,
        options: &ParticleOptions,
    ) -> crate::Result {
        self.host
            .spawn_particle_styled(self.id, pos, kind, count, options)
    }

    pub fn spawn_particle(&self, pos: Vector3, kind: &NamespacedKey, count: u32) -> crate::Result {
        self.host.spawn_particle(self.id, pos, kind, count)
    }
}

/// Test a chunk with vanilla's Java integer promotion and legacy RNG.
pub fn is_slime_chunk(seed: i64, cx: i32, cz: i32) -> bool {
    let seed = seed
        .wrapping_add(i64::from(cx.wrapping_mul(cx).wrapping_mul(4_987_142)))
        .wrapping_add(i64::from(cx.wrapping_mul(5_947_611)))
        .wrapping_add(i64::from(cz.wrapping_mul(cz)) * 4_392_871)
        .wrapping_add(i64::from(cz.wrapping_mul(389_711)))
        ^ 987_234_911;
    const MULTIPLIER: u64 = 0x5deece66d;
    const MASK: u64 = (1 << 48) - 1;
    let mut rng = (seed as u64 ^ MULTIPLIER) & MASK;
    loop {
        rng = rng.wrapping_mul(MULTIPLIER).wrapping_add(11) & MASK;
        let bits = (rng >> 17) as i32;
        let value = bits % 10;
        if bits.wrapping_sub(value).wrapping_add(9) >= 0 {
            return value == 0;
        }
    }
}

pub struct Chunk<'a> {
    pub world: Uuid,
    pub x: i32,
    pub z: i32,
    host: &'a dyn HostBridge,
}

impl Chunk<'_> {
    pub fn is_loaded(&self) -> Result<bool> {
        self.host.is_chunk_loaded(self.world, self.x, self.z)
    }

    pub fn is_generated(&self) -> Result<bool> {
        self.host.is_chunk_generated(self.world, self.x, self.z)
    }

    pub fn is_slime_chunk(&self) -> Result<bool> {
        Ok(is_slime_chunk(
            self.host.world_info(self.world)?.seed,
            self.x,
            self.z,
        ))
    }

    pub fn region(&self) -> Result<Option<crate::region::RegionTickSnapshot>> {
        self.host.region_at(self.world, self.x, self.z)
    }

    pub fn block(&self, x: u8, y: i32, z: u8) -> Result<Block<'_>> {
        fn coordinate(chunk: i32, local: u8) -> Result<i32> {
            if local >= 16 {
                return Err("chunk-local coordinates must be below 16".into());
            }
            chunk
                .checked_mul(16)
                .and_then(|base| base.checked_add(i32::from(local)))
                .ok_or_else(|| "block coordinate overflow".into())
        }
        Ok(Block {
            world: self.world,
            pos: BlockPos {
                x: coordinate(self.x, x)?,
                y,
                z: coordinate(self.z, z)?,
            },
            host: self.host,
        })
    }
}

pub struct Block<'a> {
    pub world: Uuid,
    pub pos: BlockPos,
    host: &'a dyn HostBridge,
}

impl Block<'_> {
    pub fn state(&self) -> Result<BlockState> {
        self.host.get_block(self.world, self.pos)
    }

    pub fn set_state(&self, mut state: BlockState, physics: bool) -> Result {
        state.pos = self.pos;
        self.host.set_block(self.world, state, physics)
    }
}

#[cfg(test)]
mod tests {
    use super::is_slime_chunk;

    #[test]
    fn slime_chunks_match_java_integer_arithmetic() {
        assert!(is_slime_chunk(42, 12, 12));
        for (seed, x, z) in [
            (0, 0, 0),
            (0, 1, 0),
            (0, -1, 0),
            (42, 123, -487),
            (123_456_789, -1024, 2048),
            (i64::MAX, i32::MAX, i32::MIN),
            (i64::MIN, i32::MIN, i32::MAX),
        ] {
            assert!(!is_slime_chunk(seed, x, z), "{seed} ({x}, {z})");
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SpawnCategory {
    Monster,
    Animal,
    WaterAnimal,
    WaterAmbient,
    WaterUndergroundCreature,
    Ambient,
    Axolotl,
}
macro_rules! spawn_categories {
    ($($kind:ident: $name:literal, $get:ident, $set:ident, $ticks:ident, $set_ticks:ident;)*)=>{
        impl SpawnCategory {
            pub fn name(self)->&'static str {match self {$(Self::$kind=>$name,)*}}
        }
        impl World<'_> {
            $(pub fn $get(&self)->Result<i32>{self.spawn_limit(SpawnCategory::$kind)}
            pub fn $set(&self,value:i32)->Result{self.set_spawn_limit(SpawnCategory::$kind,value)}
            pub fn $ticks(&self)->Result<i32>{self.ticks_per_spawn(SpawnCategory::$kind)}
            pub fn $set_ticks(&self,value:i32)->Result{self.set_ticks_per_spawn(SpawnCategory::$kind,value)})*
        }
    }
}
spawn_categories! {
    Monster: "monster", monster_spawn_limit,set_monster_spawn_limit,ticks_per_monster_spawns,set_ticks_per_monster_spawns;
    Animal: "animal", animal_spawn_limit,set_animal_spawn_limit,ticks_per_animal_spawns,set_ticks_per_animal_spawns;
    WaterAnimal: "water_animal", water_animal_spawn_limit,set_water_animal_spawn_limit,ticks_per_water_animal_spawns,set_ticks_per_water_animal_spawns;
    WaterAmbient: "water_ambient", water_ambient_spawn_limit,set_water_ambient_spawn_limit,ticks_per_water_ambient_spawns,set_ticks_per_water_ambient_spawns;
    WaterUndergroundCreature: "water_underground_creature", water_underground_creature_spawn_limit,set_water_underground_creature_spawn_limit,ticks_per_water_underground_creature_spawns,set_ticks_per_water_underground_creature_spawns;
    Ambient: "ambient", ambient_spawn_limit,set_ambient_spawn_limit,ticks_per_ambient_spawns,set_ticks_per_ambient_spawns;
    Axolotl: "axolotl", axolotl_spawn_limit,set_axolotl_spawn_limit,ticks_per_axolotl_spawns,set_ticks_per_axolotl_spawns;
}

macro_rules! world_methods {
    ($($name:ident($($arg:ident: $ty:ty),*) -> $ret:ty;)*)=>{
        impl World<'_> {
            $(pub fn $name(&self  $(, $arg:$ty)*)->Result<$ret>{
                self.host.$name(self.id $(, $arg)*)
            })*
        }
    }
}
world_methods! {
    spawn_limit(category:SpawnCategory) -> i32;
    set_spawn_limit(category:SpawnCategory,value:i32) -> ();
    ticks_per_spawn(category:SpawnCategory) -> i32;
    set_ticks_per_spawn(category:SpawnCategory,value:i32) -> ();
    set_spawn_flags(monsters:bool,animals:bool) -> ();
    set_allow_monster_spawning(allow:bool) -> ();
    set_hardcore(hardcore:bool) -> ();
    set_keep_spawn_in_memory(keep:bool) -> ();
    is_chunk_in_use(cx:i32,cz:i32) -> bool;
    refresh_chunk(cx:i32,cz:i32) -> bool;
    unload_chunk_request(cx:i32,cz:i32) -> bool;
    locate_nearest_structure(origin:BlockPos,kind:&NamespacedKey,radius:u32,unexplored:bool) -> Option<BlockPos>;
    locate_nearest_biome(origin:BlockPos,kind:&NamespacedKey,radius:u32) -> Option<BlockPos>;
    locate_nearest_poi(origin:BlockPos,kind:&NamespacedKey,radius:u32) -> Option<BlockPos>;
    locate_nearest_raid(origin:BlockPos,radius:u32) -> Option<BlockPos>;
    find_lightning_rod(origin:BlockPos) -> Option<BlockPos>;
    find_lightning_target(origin:BlockPos) -> Option<BlockPos>;
    spawn_arrow(pos:Vector3,direction:Vector3,speed:f32,spread:f32) -> Uuid;
    spawn_falling_block(pos:Vector3,block:&BlockState) -> Uuid;
    generate_tree(pos:BlockPos,kind:&NamespacedKey) -> bool;
    world_border_set_warning_time(seconds:i32) -> ();
}
