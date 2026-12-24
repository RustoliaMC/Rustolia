// SPDX-License-Identifier: GPL-3.0-only
//! Bounded, versioned payloads for the optional component extension. Both
//! endpoints use the API types, so a new event field requires a codec.
use crate::{events::*, inventory::ItemStack, pdc::*, player::Player, text::*, *};
const LIMIT: usize = 1024 * 1024;
pub trait Wire: Sized {
    fn write(&self, out: &mut Vec<u8>);
    fn read(input: &mut &[u8]) -> Option<Self>;
}
pub fn encode(value: &impl Wire) -> Result<Vec<u8>> {
    let mut bytes = vec![1];
    value.write(&mut bytes);
    if bytes.len() > LIMIT {
        return Err("extension payload too large".into());
    }
    Ok(bytes)
}
pub fn decode<T: Wire>(bytes: &[u8]) -> Result<T> {
    let mut input = bytes
        .strip_prefix(&[1])
        .filter(|b| b.len() < LIMIT)
        .ok_or("invalid extension version or size")?;
    T::read(&mut input)
        .filter(|_| input.is_empty())
        .ok_or_else(|| "invalid extension payload".into())
}
macro_rules! number {
    ($($t:ty),*)=>{$(impl Wire for $t{
        fn write(&self,out:&mut Vec<u8>){out.extend(self.to_le_bytes());}
        fn read(input:&mut &[u8])->Option<Self>{Some(Self::from_le_bytes(input.split_off(..size_of::<Self>())?.try_into().ok()?))}
    })*};
}
number!(u8, i8, i16, u32, i32, i64, u64, f32, f64);
impl Wire for usize {
    fn write(&self, out: &mut Vec<u8>) {
        (*self as u64).write(out);
    }
    fn read(input: &mut &[u8]) -> Option<Self> {
        u64::read(input)?.try_into().ok()
    }
}
impl Wire for [f64; 5] {
    fn write(&self, out: &mut Vec<u8>) {
        for value in self {
            value.write(out);
        }
    }
    fn read(input: &mut &[u8]) -> Option<Self> {
        let mut sample = [0.; 5];
        for value in &mut sample {
            *value = f64::read(input)?;
        }
        Some(sample)
    }
}
impl Wire for bool {
    fn write(&self, out: &mut Vec<u8>) {
        out.push(*self as u8);
    }
    fn read(input: &mut &[u8]) -> Option<Self> {
        match u8::read(input)? {
            0 => Some(false),
            1 => Some(true),
            _ => None,
        }
    }
}
impl Wire for String {
    fn write(&self, out: &mut Vec<u8>) {
        (self.len() as u32).write(out);
        out.extend(self.as_bytes());
    }
    fn read(input: &mut &[u8]) -> Option<Self> {
        let n = u32::read(input)? as usize;
        Some(std::str::from_utf8(input.split_off(..n)?).ok()?.to_owned())
    }
}
impl<T: Wire> Wire for Option<T> {
    fn write(&self, out: &mut Vec<u8>) {
        self.is_some().write(out);
        if let Some(v) = self {
            v.write(out);
        }
    }
    fn read(input: &mut &[u8]) -> Option<Self> {
        Some(if bool::read(input)? {
            Some(T::read(input)?)
        } else {
            None
        })
    }
}
impl<T: Wire> Wire for Vec<T> {
    fn write(&self, out: &mut Vec<u8>) {
        (self.len() as u32).write(out);
        for v in self {
            v.write(out);
        }
    }
    fn read(input: &mut &[u8]) -> Option<Self> {
        let n = u32::read(input)? as usize;
        if n > input.len() || n.saturating_mul(size_of::<T>()) > 4 * LIMIT {
            return None;
        }
        let mut out = Vec::new();
        for _ in 0..n {
            out.push(T::read(input)?);
        }
        Some(out)
    }
}
impl<A: Wire, B: Wire> Wire for (A, B) {
    fn write(&self, out: &mut Vec<u8>) {
        self.0.write(out);
        self.1.write(out);
    }
    fn read(input: &mut &[u8]) -> Option<Self> {
        Some((A::read(input)?, B::read(input)?))
    }
}
impl<A: Wire, B: Wire, C: Wire> Wire for (A, B, C) {
    fn write(&self, out: &mut Vec<u8>) {
        self.0.write(out);
        self.1.write(out);
        self.2.write(out);
    }
    fn read(input: &mut &[u8]) -> Option<Self> {
        Some((A::read(input)?, B::read(input)?, C::read(input)?))
    }
}
macro_rules! record {
    ($t:ty,$($field:ident),+ $(,)?)=>{
        impl $crate::wire::Wire for $t {
            fn write(&self,out:&mut Vec<u8>){$($crate::wire::Wire::write(&self.$field,out);)*}
            fn read(input:&mut &[u8])->Option<Self>{Some(Self{$($field:$crate::wire::Wire::read(input)?,)*})}
        }
    };
}
pub(crate) use record;
record!(NamespacedKey, namespace, key);
record!(BlockPos, x, y, z);
record!(BlockState, pos, material, properties);
record!(Location, world, x, y, z, yaw, pitch);
record!(Vector3, x, y, z);
record!(Player, id, name, location);
record!(
    PotionEffect,
    kind,
    duration_ticks,
    amplifier,
    ambient,
    particles,
    icon
);
record!(
    ItemStack,
    material,
    count,
    display_name,
    lore,
    custom_model_data,
    enchantments,
    damage,
    unbreakable,
    dye_color,
    potion_type,
    potion_color,
    potion_effects,
    hide_flags,
    data
);
record!(Span, value, color, style, unset, click, hover);
record!(scoreboard::Score, objective, entry, value);
record!(scoreboard::Objective, name, criteria, title);
record!(scoreboard::Team, name, members);
record!(scoreboard::BoardSnapshot, objectives, teams, scores);
record!(server::Recipe, key, ingredients, result);
record!(server::MapView, id, world);
record!(server::ResourcePack, id, url, hash, required, prompt);
record!(server::SchedulerMetrics, active_tasks, pending_tasks);
record!(
    RegionizerConfig,
    section_shift,
    region_section_merge_radius,
    empty_section_create_radius,
    max_dead_region_percent
);
record!(
    RegionTickSnapshot,
    region_id,
    world,
    center_chunk,
    chunk_count,
    current_tick,
    tps,
    mspt,
    utilization
);
record!(
    ChunkRegion,
    tick_data,
    state,
    owned_chunks,
    dead_section_fraction
);
record!(EntityState, flags, living);
record!(entity::LivingEntityState, health, max_health);
impl Wire for Decorations {
    fn write(&self, out: &mut Vec<u8>) {
        self.bits().write(out)
    }
    fn read(input: &mut &[u8]) -> Option<Self> {
        Some(Self::from_bits_truncate(u8::read(input)?))
    }
}
impl Wire for Component {
    fn write(&self, out: &mut Vec<u8>) {
        self.0.write(out)
    }
    fn read(input: &mut &[u8]) -> Option<Self> {
        Some(Self(Wire::read(input)?))
    }
}
impl Wire for CompoundNbt {
    fn write(&self, out: &mut Vec<u8>) {
        self.0.write(out)
    }
    fn read(input: &mut &[u8]) -> Option<Self> {
        Some(Self(Wire::read(input)?))
    }
}
impl Wire for PersistentDataContainer {
    fn write(&self, out: &mut Vec<u8>) {
        self.clone().into_iter().collect::<Vec<_>>().write(out)
    }
    fn read(input: &mut &[u8]) -> Option<Self> {
        Some(Self::from_entries(Vec::<(NamespacedKey, Value)>::read(
            input,
        )?))
    }
}
macro_rules! variants{
    ($ty:ty,$($tag:literal=>$case:ident $(($($v:ident),+))?),*)=>{
        impl Wire for $ty{
            fn write(&self,out:&mut Vec<u8>){
                match self {$(Self::$case $(($($v),+))? => {out.push($tag);$($($v.write(out);)+)?})*}
            }
            fn read(input:&mut &[u8])->Option<Self>{
                match u8::read(input)?{$($tag=>Some(Self::$case $(( $(variants!(@read input,$v)),+ ))?),)*_=>None}
            }
        }
    };
    (@read $input:ident,$v:ident)=>{Wire::read($input)?};
}
variants!(Content,0=>Plain(s),1=>Translatable(k,args));
variants!(Click,0=>OpenUrl(s),1=>RunCommand(s),2=>SuggestCommand(s),3=>Copy(s));
variants!(Hover,0=>ShowText(s),1=>ShowItem(s),2=>ShowEntity(s));
variants!(Value,0=>Byte(v),1=>Short(v),2=>Int(v),3=>Long(v),4=>Float(v),5=>Double(v),6=>String(v),7=>ByteArray(v),8=>IntArray(v),9=>LongArray(v),10=>CompoundNbt(v));
variants!(TeleportCause,0=>Command,1=>Plugin,2=>EnderPearl,3=>EndGateway,4=>Api(v));
variants!(PortalType,0=>Nether,1=>End,2=>EndGateway);
variants!(GameMode,0=>Survival,1=>Creative,2=>Adventure,3=>Spectator);
variants!(region::ChunkRegionState,0=>Transient,1=>Ready,2=>Ticking,3=>Dead);
variants!(SpawnCategory,0=>Monster,1=>Animal,2=>WaterAnimal,3=>WaterAmbient,4=>WaterUndergroundCreature,5=>Ambient,6=>Axolotl);
variants!(EquipmentSlot,0=>MainHand,1=>OffHand,2=>Boots,3=>Leggings,4=>Chestplate,5=>Helmet);
variants!(EventPriority,0=>Lowest,1=>Low,2=>Normal,3=>High,4=>Highest,5=>Monitor);

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn extension_round_trip_and_malformed_inputs() {
        let mut item = ItemStack::new(NamespacedKey::new("minecraft", "stone").unwrap(), 4);
        item.display_name = Some(Component::text("stone").bold());
        item.data.set(item.material.clone(), -42i64);
        let event = Event::PlayerItemBreak(PlayerItemBreakEvent {
            player: (1, 2),
            slot: 37,
            item,
            cancelled: true,
        });
        let mut bytes = encode(&event).unwrap();
        for n in 0..bytes.len() {
            assert!(decode::<Event>(&bytes[..n]).is_err());
        }
        let Event::PlayerItemBreak(e) = decode::<Event>(&bytes).unwrap() else {
            panic!()
        };
        assert!(e.cancelled);
        assert_eq!(e.item.data.get::<i64>(&e.item.material), Some(&-42));
        assert_eq!(e.item.display_name.unwrap().0[0].style, Decorations::BOLD);
        bytes.push(0);
        assert!(decode::<Event>(&bytes).is_err());
        assert!(decode::<Vec<ItemStack>>(&[1, 255, 255, 255, 255]).is_err());
        assert!(decode::<bool>(&[1, 2]).is_err());
    }
}
record!(
    EntityInteraction,
    player,
    entity,
    entity_kind,
    hand,
    sneaking
);
record!(
    Interaction,
    player,
    world,
    pos,
    action,
    hand,
    face,
    sneaking,
    item
);
record!(
    DamageData,
    entity,
    amount,
    cause,
    attacker,
    projectile,
    projectile_kind,
    is_player
);
record!(
    DeathData,
    entity,
    is_player,
    killer,
    keep_inventory,
    drop_exp,
    message
);
record!(RespawnData, player, destination, is_bed, is_anchor);
record!(
    ProjectileLaunchData,
    projectile,
    kind,
    shooter,
    at,
    velocity
);
record!(
    ProjectileHitData,
    projectile,
    kind,
    shooter,
    at,
    hit_entity,
    hit_block
);
record!(ItemDropData, player, stack);
record!(ItemPickupData, player, item_entity, stack);
record!(SwapHandsData, player, main_hand, off_hand);
record!(ItemHeldData, player, previous_slot, new_slot);
record!(ToggleSneakData, player, sneaking);
record!(FoodLevelData, player, food, saturation);
record!(
    InventoryClickData,
    player,
    inventory,
    slot,
    click,
    shift,
    clicked,
    cursor
);
record!(InventoryViewData, player, inventory, title);
record!(ExplodeData, source, world, at, blocks, yield_);
record!(BlockFromToData, world, from, to, block);
record!(BucketData, player, world, pos, face, bucket);
record!(PistonData, world, pos, direction, blocks);

record!(PlayerProfile, id, name, properties);
record!(DatapackManager, enabled, disabled);
variants!(Workstation, 0 => Workbench, 1 => Anvil, 2 => Enchanting, 3 => Grindstone,
    4 => Loom, 5 => CartographyTable, 6 => SmithingTable, 7 => Stonecutter);

/// Operations outside the original WIT world. Tags are append-only.
#[derive(Clone, Debug)]
pub enum Request {
    SpawnLimit(Uuid, SpawnCategory, Option<i32>),
    SpawnInterval(Uuid, SpawnCategory, Option<i32>),
    BorderWarning(Uuid, i32),
    Swing(Uuid, EquipmentSlot),
    Health(Uuid),
    OpLevel(Uuid, u8),
    Hurt(Uuid, f32),
    Look(Uuid, Vector3),
    Sign(Uuid, BlockPos, bool),
    Arrows(Uuid),
    DeepSleep(Uuid),
    Board(String),
    Objective(String, scoreboard::Objective),
    Team(String, String),
    ClearSlot(String, String),
    ResetScores(String, String),
    Metrics,
    Channel(String, bool, bool),
    Message(Uuid, String, Vec<u8>),
    SpawnMonsters(Uuid, bool),
    SpawnRadius(Option<u32>),
    WinScreen(Uuid),
    Blocking(Uuid),
    Book(Uuid, ItemStack),
    NearestBiome(Uuid, BlockPos, NamespacedKey, u32),
    LightningRod(Uuid, BlockPos),
    LightningTarget(Uuid, BlockPos),
    ChunkInUse(Uuid, i32, i32),
    WorldByName(String),
    SpawnFlags(Uuid, bool, bool),
    Scale(Uuid, Option<f64>),
    Scaled(Uuid, Option<bool>),
    IgnoreSleep(Uuid, Option<bool>),
    Idle(Uuid, bool),
    FlyingDamage(Uuid, Option<bool>),
    SeenWin(Uuid, Option<bool>),
    Starvation(Uuid, Option<i32>),
    DeathLocation(Uuid, Option<Option<Location>>),
    Bed(Uuid),
    SentChunks(Uuid),
    OpenSign(Uuid, BlockPos, bool),
    Poi(Uuid, BlockPos, NamespacedKey, u32),
    Structure(Uuid, BlockPos, NamespacedKey, u32, bool),
    Raid(Uuid, BlockPos, u32),
    Map(i32),
    CreateMap(Uuid),
    SendMap(Uuid, i32),
    DefaultGameMode,
    IdleTimeout,
    Motd(Option<Component>),
    Pack,
    Recipes(Option<NamespacedKey>),
    HasRecipe(NamespacedKey),
    AddRecipe(server::Recipe),
    RemoveRecipe(NamespacedKey),
    ClearRecipes(bool),
    Commands(Uuid),
    KeepSpawn(Uuid, bool),
    Unload(Uuid, i32, i32),
    ChunkGenerated(Uuid, i32, i32),
    OwnsRegion(Uuid, i32, i32, u32),
    OwnsEntity(Uuid),
    OwnsGlobal,
    CurrentTick,
    TickRate(Option<f32>),
    TickFrozen(Option<bool>),
    TickSprint(u32),
    RegionizerConfig(Uuid),
    RegionAt(Uuid, i32, i32),
    AllRegions(Uuid),
    ChunkRegion(Uuid, u64),
    ChunkCount(Uuid),
    EntityCount(Uuid),
    EntityState(Uuid),
    LivingHealth(Uuid, f32),
    ReloadData,
    UpdateResources,
    SavePlayers,
    DatapackManager,
    SetDefaultGameMode(GameMode),
    SetIdleTimeout(u32),
    SpigotConfig,
    PaperConfig,
    BukkitConfig,
    GlobalTps,
    StepTicks(u32),
    OpenMerchant(Uuid, Uuid, bool),
    SetSneaking(Uuid, bool),
    SetSprinting(Uuid, bool),
    ResetCooldown(Uuid),
    ResetFlyingTicks(Uuid),
    SetPlayerProfile(Uuid, PlayerProfile),
    SavePlayer(Uuid),
    AttackCooldown(Uuid),
    CanCriticalAttack(Uuid, Uuid),
    ItemOnCursor(Uuid),
    SetItemOnCursor(Uuid, Option<ItemStack>),
    SetArrowsStuck(Uuid, i32),
    SetHardcore(Uuid, bool),
    RefreshChunk(Uuid, i32, i32),
    SpawnArrow(Uuid, Vector3, Vector3, f32, f32),
    SpawnFallingBlock(Uuid, Vector3, BlockState),
    GenerateTree(Uuid, BlockPos, NamespacedKey),
    PropagateSaveAll(Uuid, i32, i32, bool),
    SaveWorld(Uuid),
    OpenWorkstation(Uuid, Workstation, Option<Location>, bool),
    EnterShutdownRegion(Uuid, i32, i32),
    LeaveShutdownRegion,
    UnloadWorldAsync(Uuid, bool, u64),
}
variants!(Request,0=>SpawnLimit(w,k,v),1=>SpawnInterval(w,k,v),2=>BorderWarning(w,v),
3=>Swing(p,h),4=>Health(p),5=>OpLevel(p,v),6=>Hurt(p,yaw),7=>Look(p,v),8=>Sign(p,pos,f),
9=>Arrows(p),10=>DeepSleep(p),11=>Board(b),12=>Objective(b,o),13=>Team(b,t),14=>ClearSlot(b,s),
15=>ResetScores(b,e),16=>Metrics,17=>Channel(c,i,r),18=>Message(p,c,d),19=>SpawnMonsters(w,v),
20=>SpawnRadius(v),21=>WinScreen(p),22=>Blocking(p),23=>Book(p,item),
24=>NearestBiome(w,pos,kind,r),25=>LightningRod(w,pos),26=>LightningTarget(w,pos),
27=>ChunkInUse(w,x,z),28=>WorldByName(name),29=>SpawnFlags(w,m,a),
30=>Scale(p,v),31=>Scaled(p,v),32=>IgnoreSleep(p,v),33=>Idle(p,v),34=>FlyingDamage(p,v),
35=>SeenWin(p,v),36=>Starvation(p,v),37=>DeathLocation(p,v),38=>Bed(p),39=>SentChunks(p),40=>OpenSign(p,pos,front),41=>Poi(w,origin,key,r),42=>Structure(w,origin,key,r,u),43=>Raid(w,origin,r),
44=>Map(id),45=>CreateMap(w),46=>SendMap(p,id),47=>DefaultGameMode,48=>IdleTimeout,49=>Motd(v),50=>Pack,
51=>Recipes(k),52=>HasRecipe(k),53=>AddRecipe(r),54=>RemoveRecipe(k),55=>ClearRecipes(reset),56=>Commands(p),57=>KeepSpawn(w,keep),58=>Unload(w,x,z),
59=>ChunkGenerated(w,x,z),60=>OwnsRegion(w,x,z,r),61=>OwnsEntity(e),62=>OwnsGlobal,63=>CurrentTick,
64=>TickRate(v),65=>TickFrozen(v),66=>TickSprint(v),67=>RegionizerConfig(w),68=>RegionAt(w,x,z),
69=>AllRegions(w),70=>ChunkRegion(w,r),71=>ChunkCount(w),72=>EntityCount(w),
73=>EntityState(e),74=>LivingHealth(e,h),
    75 => ReloadData,
    76 => UpdateResources,
    77 => SavePlayers,
    78 => DatapackManager,
    79 => SetDefaultGameMode(mode),
    80 => SetIdleTimeout(minutes),
    81 => SpigotConfig,
    82 => PaperConfig,
    83 => BukkitConfig,
    84 => GlobalTps,
    85 => StepTicks(ticks),
    86 => OpenMerchant(player, merchant, force),
    87 => SetSneaking(player, sneaking),
    88 => SetSprinting(player, sprinting),
    89 => ResetCooldown(player),
    90 => ResetFlyingTicks(player),
    91 => SetPlayerProfile(player, profile),
    92 => SavePlayer(player),
    93 => AttackCooldown(player),
    94 => CanCriticalAttack(player, target),
    95 => ItemOnCursor(player),
    96 => SetItemOnCursor(player, stack),
    97 => SetArrowsStuck(player, count),
    98 => SetHardcore(world, hardcore),
    99 => RefreshChunk(world, cx, cz),
    100 => SpawnArrow(world, pos, direction, speed, spread),
    101 => SpawnFallingBlock(world, pos, block),
    102 => GenerateTree(world, pos, kind),
    103 => PropagateSaveAll(world, cx, cz, flush),
    104 => SaveWorld(world),
    105 => OpenWorkstation(player, kind, at, force),
    106 => EnterShutdownRegion(world, cx, cz),
    107 => LeaveShutdownRegion,
    108 => UnloadWorldAsync(world, save, handler));

variants!(region::WorldUnloadResult, 0 => Success, 1 => FailedNotFound,
    2 => FailedHasPlayers, 3 => FailedUnsupported);

#[test]
fn region_request_and_response_keep_signed_coordinates_and_portable_counts() -> Result {
    let request = Request::ChunkRegion((3, 4), 55);
    let bytes = encode(&request)?;
    assert_eq!(&bytes[..2], &[1, 70]);
    assert!(matches!(decode(&bytes)?, Request::ChunkRegion((3, 4), 55)));
    let snapshot = ChunkRegion {
        tick_data: RegionTickSnapshot {
            region_id: 55,
            world: (3, 4),
            center_chunk: (-2, 6),
            chunk_count: 2,
            current_tick: 123,
            tps: [20.; 5],
            mspt: [1., 2., 3., 4., 5.],
            utilization: [0.1; 5],
        },
        state: region::ChunkRegionState::Ticking,
        owned_chunks: vec![(-2, 6), (-1, 6)],
        dead_section_fraction: 0.03,
    };
    assert_eq!(decode::<ChunkRegion>(&encode(&snapshot)?)?, snapshot);
    Ok(())
}
impl Wire for () {
    fn write(&self, _: &mut Vec<u8>) {}
    fn read(_: &mut &[u8]) -> Option<Self> {
        Some(())
    }
}

#[test]
fn all_event_discriminants_and_callbacks_round_trip() {
    // Use empty strings, vectors, options, zero numeric values and the
    // first enum value for a minimal payload of each event shape.
    for &kind in EventKind::ALL {
        let subscription = (kind, (EventPriority::Highest, true));
        let bytes = encode(&subscription).unwrap();
        assert_eq!(
            decode::<(EventKind, (EventPriority, bool))>(&bytes).unwrap(),
            subscription
        );
        let mut fields = Vec::new();
        kind.write(&mut fields);
        fields.resize(4096, 0);
        let mut event = Event::read(&mut fields.as_slice()).unwrap_or_else(|| panic!("{kind:?}"));
        assert_eq!(event.kind(), kind);
        event.set_cancelled(true);
        let encoded = encode(&event).unwrap();
        let out = decode::<Event>(&encoded).unwrap();
        assert_eq!(out.kind(), kind);
        assert!(out.cancelled());
        assert_eq!(encoded, encode(&out).unwrap());
    }
}

#[test]
fn extended_requests_preserve_profiles_locations_and_signed_coordinates() -> Result {
    let profile = PlayerProfile {
        id: (1, 2),
        name: "Alex".into(),
        properties: vec![
            ("textures".into(), "value".into(), Some("signature".into())),
            ("extra".into(), "unsigned".into(), None),
        ],
    };
    let bytes = encode(&Request::SetPlayerProfile((3, 4), profile.clone()))?;
    assert_eq!(&bytes[..2], &[1, 91]);
    let Request::SetPlayerProfile(player, decoded) = decode(&bytes)? else {
        panic!("expected a player profile request");
    };
    assert_eq!(player, (3, 4));
    assert_eq!(decoded.id, profile.id);
    assert_eq!(decoded.name, profile.name);
    assert_eq!(decoded.properties, profile.properties);
    assert!(decode::<Request>(&bytes[..bytes.len() - 1]).is_err());

    let location = Location {
        world: (5, 6),
        x: -12.5,
        y: 71.,
        z: 16.5,
        yaw: -90.,
        pitch: 4.,
    };
    let bytes = encode(&Request::OpenWorkstation(
        (3, 4),
        Workstation::Loom,
        Some(location),
        true,
    ))?;
    assert!(matches!(
        decode(&bytes)?,
        Request::OpenWorkstation((3, 4), Workstation::Loom, Some(at), true) if at == location
    ));
    assert!(matches!(
        decode(&encode(&Request::EnterShutdownRegion((5, 6), -8, 3))?)?,
        Request::EnterShutdownRegion((5, 6), -8, 3)
    ));
    Ok(())
}
