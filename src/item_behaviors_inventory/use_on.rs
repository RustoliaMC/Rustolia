use std::collections::BTreeMap;

use super::{BlockPos, Direction, DyeColor, ItemId, ItemInstance, ItemStack, Vec3};

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum InteractionResult {
    Pass,
    Fail,
    Success,
    SuccessServer,
    Consume,
}

fn relative(pos: BlockPos, direction: Direction) -> Option<BlockPos> {
    let [x, y, z] = pos;
    let [dx, dy, dz] = direction.step();
    Some([x.checked_add(dx)?, y.checked_add(dy)?, z.checked_add(dz)?])
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct DebugProperty {
    pub name: String,
    pub values: Vec<String>,
    pub value: String,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub enum DebugStickOutcome {
    Denied,
    MissingState,
    NoProperties,
    Selected { property: String, value: String },
    Updated { property: String, value: String },
}

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct DebugStickPermissions {
    pub game_master: bool,
    pub instant_build: bool,
    pub debug_stick: bool,
    pub always: bool,
}

#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct DebugStickItem {
    selected: BTreeMap<String, String>,
}

fn cycle_index(len: usize, current: Option<usize>, backward: bool) -> usize {
    match (current, backward) {
        (Some(index), false) if index + 1 < len => index + 1,
        (Some(index), true) if index > 0 => index - 1,
        (_, true) => len.saturating_sub(1),
        (_, false) => 0,
    }
}

impl DebugStickItem {
    pub(crate) fn remember(&mut self, block: &str, property: &str) {
        self.selected.insert(block.to_owned(), property.to_owned());
    }

    pub fn selected_property(&self, block: &str) -> Option<&str> {
        self.selected.get(block).map(String::as_str)
    }

    pub fn interact(
        &mut self,
        block: &str,
        properties: &mut [DebugProperty],
        cycle: bool,
        backwards: bool,
        permissions: DebugStickPermissions,
    ) -> DebugStickOutcome {
        if !(permissions.game_master
            || permissions.always
            || permissions.instant_build && permissions.debug_stick)
        {
            return DebugStickOutcome::Denied;
        }
        if properties.is_empty() {
            return DebugStickOutcome::NoProperties;
        }
        let selected = self
            .selected_property(block)
            .and_then(|name| properties.iter().position(|property| property.name == name));
        if cycle {
            let property = &mut properties[selected.unwrap_or(0)];
            let current = property
                .values
                .iter()
                .position(|value| value == &property.value);
            let Some(next) =
                property
                    .values
                    .get(cycle_index(property.values.len(), current, backwards))
            else {
                return DebugStickOutcome::MissingState;
            };
            property.value.clone_from(next);
            DebugStickOutcome::Updated {
                property: property.name.clone(),
                value: next.clone(),
            }
        } else {
            let property = &properties[cycle_index(properties.len(), selected, backwards)];
            self.remember(block, &property.name);
            DebugStickOutcome::Selected {
                property: property.name.clone(),
                value: property.value.clone(),
            }
        }
    }
}

pub struct BannerItem;

impl BannerItem {
    pub fn color(item: ItemId) -> Option<DyeColor> {
        let item = item.item();
        (item.behavior == "BannerItem").then_some(())?;
        DyeColor::by_name(item.name.strip_suffix("_banner")?)
    }

    pub const PLACEMENT: StandingAndWallBlockItem = StandingAndWallBlockItem {
        attachment: Direction::Down,
    };
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct BoatPlacement {
    pub hit: Option<Vec3>,
    pub eye_blocked: bool,
    pub cancelled_interaction: bool,
    pub yaw: f32,
}

pub struct BoatItem;

impl BoatItem {
    pub fn place(
        stack: &mut ItemStack,
        context: BoatPlacement,
        server: bool,
        infinite_materials: bool,
        can_create: impl FnOnce(&str, Vec3, f32) -> bool,
        place: impl FnOnce(&str, Vec3, f32) -> EntityPlacement,
    ) -> InteractionResult {
        let Some(hit) = context
            .hit
            .filter(|_| !context.eye_blocked && !context.cancelled_interaction)
        else {
            return InteractionResult::Pass;
        };
        let kind = stack.item().name;
        if !can_create(kind, hit, context.yaw) {
            return InteractionResult::Fail;
        }
        if server {
            match place(kind, hit, context.yaw) {
                EntityPlacement::Cancelled => return InteractionResult::Fail,
                EntityPlacement::Rejected => return InteractionResult::Pass,
                EntityPlacement::Placed => {}
            }
            if !infinite_materials {
                stack.split(1);
            }
        }
        InteractionResult::Success
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum EntityPlacement {
    Placed,
    Cancelled,
    Rejected,
}

pub struct BottleItem;

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum BottleFill {
    DragonBreath { new_radius: f32 },
    Water,
}

impl BottleItem {
    pub fn source(
        dragon_cloud_radius: Option<f32>,
        may_interact: bool,
        source_water: bool,
    ) -> Option<BottleFill> {
        if let Some(radius) = dragon_cloud_radius.filter(|radius| radius.is_finite()) {
            Some(BottleFill::DragonBreath {
                new_radius: radius - 0.5,
            })
        } else {
            (may_interact && source_water).then_some(BottleFill::Water)
        }
    }

    pub fn fill(
        hand: &mut ItemStack,
        source: BottleFill,
        infinite_materials: bool,
        already_has_result: bool,
        mut store_or_drop: impl FnMut(ItemStack),
    ) -> InteractionResult {
        let filled = match source {
            BottleFill::DragonBreath { .. } => ItemId::DRAGON_BREATH.item().default_instance(),
            BottleFill::Water => PotionItem::default_instance(ItemId::POTION),
        };
        if !infinite_materials {
            hand.split(1);
            if hand.is_empty() {
                *hand = filled;
                return InteractionResult::Success;
            }
        }
        if !infinite_materials || !already_has_result {
            store_or_drop(filled);
        }
        InteractionResult::Success
    }
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct LodestoneTracker {
    pub target: Option<(String, BlockPos)>,
    pub tracked: bool,
}

impl LodestoneTracker {
    pub fn tick(&mut self, dimension: &str, is_lodestone: impl FnOnce(BlockPos) -> bool) {
        if self.tracked
            && self
                .target
                .as_ref()
                .is_some_and(|(world, pos)| world == dimension && !is_lodestone(*pos))
        {
            self.target = None;
        }
    }
}

pub struct CompassItem;

impl CompassItem {
    pub const LODESTONE_NAME: &str = "item.minecraft.lodestone_compass";

    pub fn is_foil(stack: &ItemStack) -> bool {
        stack.component("lodestone_tracker").is_some()
            || stack
                .component("enchantments")
                .is_some_and(|value| value != "{}")
    }

    pub fn bind(
        hand: &mut ItemStack,
        target: (String, BlockPos),
        infinite_materials: bool,
        mut store_or_drop: impl FnMut(ItemStack),
        encode: impl FnOnce(&LodestoneTracker) -> String,
    ) {
        let target = encode(&LodestoneTracker {
            target: Some(target),
            tracked: true,
        });
        if !infinite_materials && hand.count() == 1 {
            hand.patch_mut().set("lodestone_tracker", target);
        } else {
            let mut compass = hand.copy_with_count(1);
            compass.patch_mut().set("lodestone_tracker", target);
            if !infinite_materials {
                hand.split(1);
            }
            store_or_drop(compass);
        }
    }
}

pub struct DiscFragmentItem;

impl DiscFragmentItem {
    pub fn description(item: ItemId) -> String {
        format!("{}.desc", item.item().description_id)
    }
}

pub trait DispensibleContainerItem {
    fn empty_contents(&mut self, at: BlockPos) -> bool;

    fn check_extra_content(&mut self, _at: BlockPos, _stack: &ItemStack) {}
}

pub struct DoubleHighBlockItem;

impl DoubleHighBlockItem {
    pub fn clear_upper(pos: BlockPos, water_above: bool) -> Option<(BlockPos, &'static str)> {
        Some((
            relative(pos, Direction::Up)?,
            if water_above {
                "minecraft:water"
            } else {
                "minecraft:air"
            },
        ))
    }
}

pub struct DyeItem;

impl DyeItem {
    pub fn color(stack: &ItemStack) -> Option<DyeColor> {
        DyeColor::by_name(stack.component("dye")?.trim_matches('"'))
    }

    pub fn dye_sheep(
        stack: &mut ItemStack,
        color: &mut DyeColor,
        alive: bool,
        sheared: bool,
        server: bool,
        event: impl FnOnce(DyeColor) -> Option<DyeColor>,
    ) -> InteractionResult {
        let Some(dye) = Self::color(stack).filter(|dye| alive && !sheared && dye != color) else {
            return InteractionResult::Pass;
        };
        if server {
            let Some(dye) = event(dye) else {
                return InteractionResult::Pass;
            };
            *color = dye;
            stack.split(1);
        }
        InteractionResult::Success
    }
}

pub struct EmptyMapItem;

impl EmptyMapItem {
    pub fn create(
        hand: &mut ItemStack,
        center: [i32; 2],
        infinite_materials: bool,
        allocate_id: impl FnOnce([i32; 2], u8, bool, bool) -> i32,
        modify_map: impl FnOnce(ItemStack) -> ItemStack,
        mut store_or_drop: impl FnMut(ItemStack),
    ) -> InteractionResult {
        if !infinite_materials {
            hand.split(1);
        }
        let mut map = ItemId::FILLED_MAP.item().default_instance();
        map.patch_mut()
            .set("map_id", allocate_id(center, 0, true, false).to_string());
        let map = modify_map(map);
        if hand.is_empty() {
            *hand = map;
        } else {
            store_or_drop(map);
        }
        InteractionResult::Success
    }
}

pub struct EndCrystalItem;

impl EndCrystalItem {
    pub fn placement(
        base: &str,
        pos: BlockPos,
        empty_above: bool,
        entities_above: bool,
    ) -> Option<Vec3> {
        if !matches!(base, "minecraft:obsidian" | "minecraft:bedrock")
            || !empty_above
            || entities_above
        {
            return None;
        }
        let [x, y, z] = relative(pos, Direction::Up)?.map(f64::from);
        Some([x + 0.5, y, z + 0.5])
    }

    pub fn place(
        stack: &mut ItemStack,
        position: Option<Vec3>,
        server: bool,
        spawn: impl FnOnce(Vec3, bool) -> EntityPlacement,
    ) -> InteractionResult {
        let Some(position) = position else {
            return InteractionResult::Fail;
        };
        if server && spawn(position, false) == EntityPlacement::Cancelled {
            return InteractionResult::Fail;
        }
        stack.split(1);
        InteractionResult::Success
    }
}

pub struct EnderEyeItem;

impl EnderEyeItem {
    pub const SEARCH_RADIUS_CHUNKS: u8 = 100;

    pub fn insert_into_frame(
        stack: &mut ItemStack,
        is_frame: bool,
        has_eye: bool,
        server: bool,
        update_frame: impl FnOnce() -> bool,
    ) -> InteractionResult {
        if !is_frame || has_eye {
            return InteractionResult::Pass;
        }
        if server {
            if !update_frame() {
                return InteractionResult::Pass;
            }
            stack.split(1);
        }
        InteractionResult::Success
    }

    pub fn portal_blocks(origin: BlockPos) -> impl Iterator<Item = BlockPos> {
        (0..3).flat_map(move |dx| {
            (0..3).filter_map(move |dz| {
                Some([
                    origin[0].checked_add(dx)?,
                    origin[1],
                    origin[2].checked_add(dz)?,
                ])
            })
        })
    }

    pub fn launch(
        stack: &mut ItemStack,
        aimed_at_frame: bool,
        server: bool,
        infinite_materials: bool,
        locate: impl FnOnce(u8) -> Option<BlockPos>,
        spawn: impl FnOnce(BlockPos, &ItemStack) -> bool,
    ) -> InteractionResult {
        if aimed_at_frame {
            return InteractionResult::Pass;
        }
        if server {
            let Some(target) = locate(Self::SEARCH_RADIUS_CHUNKS) else {
                return InteractionResult::Consume;
            };
            if !spawn(target, stack) {
                return InteractionResult::Fail;
            }
            if !infinite_materials {
                stack.split(1);
            }
        }
        InteractionResult::SuccessServer
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Ignition {
    LightExisting(BlockPos),
    PlaceFire(BlockPos),
}

impl Ignition {
    pub fn target(
        pos: BlockPos,
        face: Direction,
        can_light_clicked: bool,
        can_place_fire: impl FnOnce(BlockPos) -> bool,
    ) -> Option<Self> {
        if can_light_clicked {
            Some(Self::LightExisting(pos))
        } else {
            let at = relative(pos, face)?;
            can_place_fire(at).then_some(Self::PlaceFire(at))
        }
    }
}

pub struct FireChargeItem;

impl FireChargeItem {
    pub fn ignite(
        stack: &mut ItemStack,
        target: Option<Ignition>,
        infinite_materials: bool,
        set_fire: impl FnOnce(Ignition) -> bool,
    ) -> InteractionResult {
        let Some(target) = target else {
            return InteractionResult::Fail;
        };
        let permitted = set_fire(target);
        if permitted || !infinite_materials {
            stack.split(1);
        }
        if permitted {
            InteractionResult::Success
        } else {
            InteractionResult::Pass
        }
    }
}

pub struct FlintAndSteelItem;

impl FlintAndSteelItem {
    pub fn ignite(
        target: Option<Ignition>,
        has_player: bool,
        server_player: bool,
        set_fire: impl FnOnce(Ignition) -> bool,
        hurt: impl FnOnce(u32),
    ) -> InteractionResult {
        let Some(target) = target else {
            return InteractionResult::Fail;
        };
        if !set_fire(target) {
            hurt(1);
            return InteractionResult::Pass;
        }
        if (matches!(target, Ignition::LightExisting(_)) && has_player) || server_player {
            hurt(1);
        }
        InteractionResult::Success
    }
}

pub struct FireworkRocketItem;

impl FireworkRocketItem {
    pub const CRAFTABLE_DURATIONS: [u8; 3] = [1, 2, 3];
    pub const ROCKET_PLACEMENT_OFFSET: f64 = 0.15;

    pub fn placement_pos(click: Vec3, face: Direction) -> Vec3 {
        let step = face.step();
        std::array::from_fn(|axis| {
            click[axis] + f64::from(step[axis]) * Self::ROCKET_PLACEMENT_OFFSET
        })
    }

    pub fn use_on(
        stack: &mut ItemStack,
        click: Vec3,
        face: Direction,
        fall_flying: bool,
        server: bool,
        infinite_materials: bool,
        launch: impl FnOnce(Vec3, &ItemStack) -> Option<bool>,
    ) -> InteractionResult {
        if fall_flying {
            return InteractionResult::Pass;
        }
        if server {
            let Some(consume) = launch(Self::placement_pos(click, face), stack) else {
                return InteractionResult::Pass;
            };
            if consume && !infinite_materials {
                stack.split(1);
            }
        }
        InteractionResult::Success
    }

    pub fn boost(
        stack: &mut ItemStack,
        fall_flying: bool,
        server: bool,
        infinite_materials: bool,
        launch: impl FnOnce(&ItemStack) -> Option<bool>,
        drop_leashes: impl FnOnce(),
    ) -> InteractionResult {
        if !fall_flying {
            return InteractionResult::Pass;
        }
        if server && let Some(consume) = launch(stack) {
            drop_leashes();
            if consume && !infinite_materials {
                stack.split(1);
            }
        }
        InteractionResult::Success
    }
}

pub struct FishingRodItem;

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum FishingAction {
    Retrieve,
    Cast { luck: i32, lure_ticks: i32 },
}

impl FishingRodItem {
    pub fn action(has_hook: bool, luck: i32, lure_seconds: f32) -> FishingAction {
        if has_hook {
            FishingAction::Retrieve
        } else {
            FishingAction::Cast {
                luck,
                lure_ticks: (lure_seconds * 20.0) as i32,
            }
        }
    }

    pub fn use_rod(
        action: FishingAction,
        server: bool,
        cast: impl FnOnce(i32, i32) -> bool,
        retrieve: impl FnOnce() -> u32,
        apply_damage: impl FnOnce(u32),
    ) -> InteractionResult {
        if server {
            match action {
                FishingAction::Retrieve => apply_damage(retrieve()),
                FishingAction::Cast { luck, lure_ticks } if !cast(luck, lure_ticks) => {
                    return InteractionResult::Pass;
                }
                FishingAction::Cast { .. } => {}
            }
        }
        InteractionResult::Success
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum FoodOnAStickItem {
    Carrot,
    WarpedFungus,
}

impl FoodOnAStickItem {
    pub fn boost_damage(
        self,
        vehicle: &str,
        server: bool,
        passenger: bool,
        boost: impl FnOnce() -> bool,
    ) -> Option<u32> {
        let (entity, damage) = match self {
            Self::Carrot => ("minecraft:pig", 7),
            Self::WarpedFungus => ("minecraft:strider", 1),
        };
        (server && passenger && vehicle == entity && boost()).then_some(damage)
    }

    pub fn apply_damage(stack: &mut ItemStack, damage: u32) {
        let next = stack.damage().saturating_add(damage);
        if next >= stack.max_damage() {
            *stack = ItemStack::with_patch(ItemId::FISHING_ROD, 1, stack.patch().clone());
            stack.patch_mut().remove("damage");
        } else {
            stack.patch_mut().set("damage", next.to_string());
        }
    }
}

pub struct GameMasterBlockItem;

impl GameMasterBlockItem {
    pub fn placement_state<T>(
        player: Option<bool>,
        state: impl FnOnce() -> Option<T>,
    ) -> Option<T> {
        player.unwrap_or(true).then(state).flatten()
    }
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct SignText {
    pub messages: [String; 4],
    pub filtered_messages: [String; 4],
    pub color: DyeColor,
    pub glowing: bool,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Sign {
    pub front: SignText,
    pub back: SignText,
    pub waxed: bool,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum SignSide {
    Front,
    Back,
}

pub trait SignApplicator {
    fn can_apply(&self, text: &SignText, filtered: bool) -> bool {
        let messages = if filtered {
            &text.filtered_messages
        } else {
            &text.messages
        };
        messages.iter().any(|message| !message.is_empty())
    }

    fn apply(&self, sign: &mut Sign, side: SignSide, stack: &ItemStack) -> Option<&'static str>;

    fn apply_on_interaction(
        &self,
        sign: &mut Sign,
        side: SignSide,
        stack: &mut ItemStack,
        filtered: bool,
        infinite_materials: bool,
    ) -> Option<&'static str> {
        if sign.waxed || !self.can_apply(sign.text(side), filtered) {
            return None;
        }
        let sound = self.apply(sign, side, stack)?;
        if !infinite_materials {
            stack.split(1);
        }
        Some(sound)
    }
}

impl Sign {
    pub fn text(&self, side: SignSide) -> &SignText {
        match side {
            SignSide::Front => &self.front,
            SignSide::Back => &self.back,
        }
    }

    fn text_mut(&mut self, side: SignSide) -> &mut SignText {
        match side {
            SignSide::Front => &mut self.front,
            SignSide::Back => &mut self.back,
        }
    }
}

impl SignApplicator for DyeItem {
    fn apply(&self, sign: &mut Sign, side: SignSide, stack: &ItemStack) -> Option<&'static str> {
        let color = Self::color(stack)?;
        let text = sign.text_mut(side);
        (std::mem::replace(&mut text.color, color) != color).then_some("minecraft:item.dye.use")
    }
}

pub struct GlowInkSacItem;
pub struct InkSacItem;

impl SignApplicator for GlowInkSacItem {
    fn apply(&self, sign: &mut Sign, side: SignSide, _stack: &ItemStack) -> Option<&'static str> {
        (!std::mem::replace(&mut sign.text_mut(side).glowing, true))
            .then_some("minecraft:item.glow_ink_sac.use")
    }
}

impl SignApplicator for InkSacItem {
    fn apply(&self, sign: &mut Sign, side: SignSide, _stack: &ItemStack) -> Option<&'static str> {
        std::mem::replace(&mut sign.text_mut(side).glowing, false)
            .then_some("minecraft:item.ink_sac.use")
    }
}

pub struct HoneycombItem;

impl HoneycombItem {
    pub fn waxed_block(block: &str) -> Option<String> {
        let path = block.strip_prefix("minecraft:")?;
        let bare = ["exposed_", "weathered_", "oxidized_"]
            .iter()
            .find_map(|prefix| path.strip_prefix(prefix))
            .unwrap_or(path);
        if !matches!(
            bare,
            "copper"
                | "copper_block"
                | "cut_copper"
                | "cut_copper_slab"
                | "cut_copper_stairs"
                | "chiseled_copper"
                | "copper_door"
                | "copper_trapdoor"
                | "copper_bars"
                | "copper_grate"
                | "copper_bulb"
                | "copper_chest"
                | "copper_golem_statue"
                | "lightning_rod"
                | "copper_lantern"
                | "copper_chain"
        ) {
            return None;
        }
        let waxed = format!("waxed_{path}");
        ItemId::by_name(&waxed).map(|item| item.item().canonical_name())
    }

    pub fn wax_block(
        stack: &mut ItemStack,
        block: &str,
        set_waxed_preserving_properties: impl FnOnce(&str) -> bool,
    ) -> InteractionResult {
        let Some(waxed) = Self::waxed_block(block) else {
            return InteractionResult::Pass;
        };
        if !set_waxed_preserving_properties(&waxed) {
            return InteractionResult::Pass;
        }
        stack.split(1);
        InteractionResult::Success
    }
}

impl SignApplicator for HoneycombItem {
    fn can_apply(&self, _text: &SignText, _filtered: bool) -> bool {
        true
    }

    fn apply(&self, sign: &mut Sign, _side: SignSide, _stack: &ItemStack) -> Option<&'static str> {
        (!std::mem::replace(&mut sign.waxed, true)).then_some("minecraft:item.honeycomb.wax_on")
    }
}

pub struct ItemFrameItem;

impl ItemFrameItem {
    pub fn may_place(in_build_height: bool, player_may_use: bool) -> bool {
        in_build_height && player_may_use
    }
}

pub struct LeadItem;

impl LeadItem {
    pub fn bind_player_mobs<I>(
        mobs: impl IntoIterator<Item = I>,
        fence: bool,
        server: bool,
        existing_knot: bool,
        create_knot: impl FnOnce() -> bool,
        attach: impl FnMut(I) -> bool,
        discard_knot: impl FnOnce(),
    ) -> InteractionResult {
        let mut mobs = mobs.into_iter().peekable();
        if !fence || !server || mobs.peek().is_none() {
            return InteractionResult::Pass;
        }
        if !existing_knot && !create_knot() {
            discard_knot();
            return InteractionResult::Pass;
        }
        let any_attached = mobs
            .map(attach)
            .fold(false, |attached, changed| attached | changed);
        if any_attached {
            InteractionResult::SuccessServer
        } else {
            if !existing_knot {
                discard_knot();
            }
            InteractionResult::Pass
        }
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct MinecartPlacement {
    pub pos: BlockPos,
    pub rail: bool,
    pub slope: bool,
    pub can_create: bool,
    pub collides_with_minecart: bool,
    pub server: bool,
}

pub struct MinecartItem;

impl MinecartItem {
    pub fn spawn_position(pos: BlockPos, slope: bool) -> Vec3 {
        let [x, y, z] = pos.map(f64::from);
        [x + 0.5, y + 0.0625 + if slope { 0.5 } else { 0.0 }, z + 0.5]
    }

    pub fn place(
        stack: &mut ItemStack,
        placement: MinecartPlacement,
        spawn: impl FnOnce(&str, Vec3) -> EntityPlacement,
    ) -> InteractionResult {
        if !placement.rail || !placement.can_create || placement.collides_with_minecart {
            return InteractionResult::Fail;
        }
        if placement.server {
            match spawn(
                stack.item().name,
                Self::spawn_position(placement.pos, placement.slope),
            ) {
                EntityPlacement::Cancelled => return InteractionResult::Fail,
                EntityPlacement::Rejected => return InteractionResult::Pass,
                EntityPlacement::Placed => {}
            }
        }
        stack.split(1);
        InteractionResult::Success
    }
}

pub struct PlayerHeadItem;

impl PlayerHeadItem {
    pub const PLACEMENT: StandingAndWallBlockItem = StandingAndWallBlockItem {
        attachment: Direction::Down,
    };

    pub fn display_name(profile_name: Option<&str>) -> (&'static str, Option<&str>) {
        if let Some(name) = profile_name {
            ("block.minecraft.player_head.named", Some(name))
        } else {
            ("block.minecraft.player_head", None)
        }
    }
}

pub struct PotionItem;

impl PotionItem {
    pub fn default_instance(item: ItemId) -> ItemStack {
        item.item().default_instance()
    }

    pub fn effect_name(item: ItemId, potion: Option<&str>) -> String {
        let base = item.item().description_id;
        match potion {
            Some(potion) => format!(
                "{base}.effect.{}",
                potion.split_once(':').map_or(potion, |(_, path)| path)
            ),
            None => base.to_owned(),
        }
    }

    pub fn make_mud(
        stack: &mut ItemStack,
        face: Direction,
        convertible: bool,
        water_potion: bool,
        infinite_materials: bool,
        set_mud: impl FnOnce() -> bool,
    ) -> InteractionResult {
        if face == Direction::Down || !convertible || !water_potion || !set_mud() {
            return InteractionResult::Pass;
        }
        if !infinite_materials {
            stack.split(1);
        }
        InteractionResult::Success
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ScaffoldingCell {
    Scaffolding,
    Replaceable,
    Blocked,
}

pub struct ScaffoldingBlockItem;

impl ScaffoldingBlockItem {
    pub fn extension_direction(
        clicked: Direction,
        horizontal: Direction,
        secondary_use: bool,
        inside: bool,
    ) -> Direction {
        if secondary_use {
            if inside { clicked.opposite() } else { clicked }
        } else if clicked == Direction::Up {
            horizontal
        } else {
            Direction::Up
        }
    }

    pub fn placement(
        pos: BlockPos,
        existing_scaffolding: bool,
        support_distance: u8,
        direction: Direction,
        mut cell: impl FnMut(BlockPos) -> Option<ScaffoldingCell>,
    ) -> Option<BlockPos> {
        if !existing_scaffolding {
            return (support_distance < 7).then_some(pos);
        }
        let mut candidate = pos;
        let mut distance = 0;
        while distance < 7 {
            candidate = relative(candidate, direction)?;
            match cell(candidate)? {
                ScaffoldingCell::Replaceable => return Some(candidate),
                ScaffoldingCell::Blocked => return None,
                ScaffoldingCell::Scaffolding if !direction.vertical() => distance += 1,
                ScaffoldingCell::Scaffolding => {}
            }
        }
        None
    }
}

pub struct HangingSignItem;

impl HangingSignItem {
    pub const PLACEMENT: StandingAndWallBlockItem = StandingAndWallBlockItem {
        attachment: Direction::Up,
    };

    pub fn can_place(wall_sign: bool, wall_can_place: bool, can_survive: bool) -> bool {
        (!wall_sign || wall_can_place) && can_survive
    }
}

pub struct StandingAndWallBlockItem {
    pub attachment: Direction,
}

impl StandingAndWallBlockItem {
    pub fn placement<T: Clone>(
        &self,
        nearest_directions: impl IntoIterator<Item = Direction>,
        standing: impl Fn() -> Option<T>,
        wall: Option<T>,
        mut can_survive: impl FnMut(&T) -> bool,
        can_build: impl FnOnce(&T) -> bool,
    ) -> Option<T> {
        let selected = nearest_directions
            .into_iter()
            .filter(|dir| *dir != self.attachment.opposite())
            .filter_map(|dir| {
                if dir == self.attachment {
                    standing()
                } else {
                    wall.clone()
                }
            })
            .find(|state| can_survive(state))?;
        can_build(&selected).then_some(selected)
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum SmithingTemplateItem {
    ArmorTrim,
    NetheriteUpgrade,
}

impl SmithingTemplateItem {
    pub fn description(self, suffix: &str) -> String {
        let kind = match self {
            Self::ArmorTrim => "armor_trim",
            Self::NetheriteUpgrade => "netherite_upgrade",
        };
        format!("item.minecraft.smithing_template.{kind}.{suffix}")
    }

    pub fn base_icons(self) -> impl Iterator<Item = String> {
        let icons: &[&str] = match self {
            Self::ArmorTrim => &["helmet", "chestplate", "leggings", "boots"],
            Self::NetheriteUpgrade => &[
                "helmet",
                "sword",
                "chestplate",
                "pickaxe",
                "leggings",
                "axe",
                "boots",
                "hoe",
                "shovel",
                "nautilus_armor",
                "spear",
            ],
        };
        icons
            .iter()
            .map(|icon| format!("minecraft:container/slot/{icon}"))
    }

    pub fn addition_icons(self) -> impl Iterator<Item = String> {
        let icons: &[&str] = match self {
            Self::ArmorTrim => &[
                "ingot",
                "redstone_dust",
                "lapis_lazuli",
                "quartz",
                "diamond",
                "emerald",
                "amethyst_shard",
            ],
            Self::NetheriteUpgrade => &["ingot"],
        };
        icons
            .iter()
            .map(|icon| format!("minecraft:container/slot/{icon}"))
    }
}
