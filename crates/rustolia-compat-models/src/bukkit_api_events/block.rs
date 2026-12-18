//! Bukkit block event payloads.

use super::{
    Block, BlockData, BlockFace, BlockState, Cancellable, Component, EntitySnapshot, EquipmentSlot,
    Event, EventKind, EventPayload, Handle, ItemStack, PayloadError, SignSide,
};

java_enum!(PrimeCause {
    Fire => "FIRE",
    Redstone => "REDSTONE",
    Player => "PLAYER",
    Explosion => "EXPLOSION",
    Projectile => "PROJECTILE",
    BlockBreak => "BLOCK_BREAK",
    Dispenser => "DISPENSER",
});

java_enum!(IgniteCause {
    Lava => "LAVA",
    FlintAndSteel => "FLINT_AND_STEEL",
    Spread => "SPREAD",
    Lightning => "LIGHTNING",
    Fireball => "FIREBALL",
    EnderCrystal => "ENDER_CRYSTAL",
    Explosion => "EXPLOSION",
    Arrow => "ARROW",
});

java_enum!(Action {
    LeftClickBlock => "LEFT_CLICK_BLOCK",
    RightClickBlock => "RIGHT_CLICK_BLOCK",
    LeftClickAir => "LEFT_CLICK_AIR",
    RightClickAir => "RIGHT_CLICK_AIR",
    Physical => "PHYSICAL",
});

event!(BellResonateEvent: BlockEvent, async = base, cancel = none, {
    resonated_entities: Vec<Handle>,
});
impl BellResonateEvent {
    pub fn new(bell: Block, resonated_entities: Vec<Handle>) -> Self {
        Self {
            base: BlockEvent::new(bell),
            resonated_entities,
        }
    }
    pub fn resonated_entities(&self) -> &[Handle] {
        &self.resonated_entities
    }
    pub fn resonated_entities_mut(&mut self) -> &mut Vec<Handle> {
        &mut self.resonated_entities
    }
}

event!(BellRingEvent: BlockEvent, async = base, cancel = yes(flag), {
    direction: BlockFace,
    entity: Option<Handle>,
    cancelled: bool,
});
impl BellRingEvent {
    pub fn new(block: Block, direction: BlockFace, entity: Option<Handle>) -> Self {
        Self {
            base: BlockEvent::new(block),
            direction,
            entity,
            cancelled: false,
        }
    }
    pub fn direction(&self) -> BlockFace {
        self.direction
    }
    pub fn entity(&self) -> Option<Handle> {
        self.entity
    }
}

event!(BlockBreakEvent: BlockExpEvent, async = base, cancel = yes(flag), {
    player: Handle,
    drop_items: bool,
    cancelled: bool,
});
impl BlockBreakEvent {
    pub fn new(block: Block, player: Handle) -> Self {
        Self {
            base: BlockExpEvent::new(block, 0),
            player,
            drop_items: true,
            cancelled: false,
        }
    }
    pub fn player(&self) -> Handle {
        self.player
    }
    pub fn set_drop_items(&mut self, value: bool) {
        self.drop_items = value;
    }
    pub fn is_drop_items(&self) -> bool {
        self.drop_items
    }
}

event!(BlockCookEvent: BlockEvent, async = base, cancel = yes(flag), {
    source: ItemStack,
    result: ItemStack,
    recipe: Option<Handle>,
    cancelled: bool,
});
impl BlockCookEvent {
    pub fn with_recipe(
        block: Block,
        source: ItemStack,
        result: ItemStack,
        recipe: Option<Handle>,
    ) -> Self {
        Self {
            base: BlockEvent::new(block),
            source,
            result,
            recipe,
            cancelled: false,
        }
    }
    pub fn source(&self) -> &ItemStack {
        &self.source
    }
    pub fn result(&self) -> &ItemStack {
        &self.result
    }
    pub fn set_result(&mut self, value: ItemStack) {
        self.result = value;
    }
    pub fn recipe(&self) -> Option<Handle> {
        self.recipe
    }
    pub fn new(block: Block, source: ItemStack, result: ItemStack) -> Self {
        Self::with_recipe(block, source, result, None)
    }
}

event!(BlockDamageAbortEvent: BlockEvent, async = base, cancel = none, {
    player: Handle,
    itemstack: ItemStack,
});
impl BlockDamageAbortEvent {
    pub fn new(player: Handle, block: Block, item_in_hand: ItemStack) -> Self {
        Self {
            base: BlockEvent::new(block),
            player,
            itemstack: item_in_hand,
        }
    }
    pub fn player(&self) -> Handle {
        self.player
    }
    pub fn item_in_hand(&self) -> &ItemStack {
        &self.itemstack
    }
}

event!(BlockDamageEvent: BlockEvent, async = base, cancel = yes(flag), {
    block_face: Option<BlockFace>,
    item_in_hand: ItemStack,
    player: Handle,
    insta_break: bool,
    cancelled: bool,
});
impl BlockDamageEvent {
    pub fn with_face(
        player: Handle,
        block: Block,
        block_face: Option<BlockFace>,
        item_in_hand: ItemStack,
        insta_break: bool,
    ) -> Self {
        Self {
            base: BlockEvent::new(block),
            block_face,
            item_in_hand,
            player,
            insta_break,
            cancelled: false,
        }
    }
    pub fn player(&self) -> Handle {
        self.player
    }
    pub fn insta_break(&self) -> bool {
        self.insta_break
    }
    pub fn set_insta_break(&mut self, value: bool) {
        self.insta_break = value;
    }
    pub fn item_in_hand(&self) -> &ItemStack {
        &self.item_in_hand
    }
    pub fn new(player: Handle, block: Block, item_in_hand: ItemStack, insta_break: bool) -> Self {
        Self::with_face(player, block, None, item_in_hand, insta_break)
    }
    pub fn block_face(&self) -> Option<BlockFace> {
        self.block_face
    }
}

event!(BlockEvent, async = sync, cancel = none, {
    block: Block,
});
impl BlockEvent {
    pub(crate) fn new(block: Block) -> Self {
        Self { block }
    }
    pub fn block(&self) -> Block {
        self.block
    }
}

event!(BlockExpEvent: BlockEvent, async = base, cancel = none, {
    exp: i32,
});
impl BlockExpEvent {
    pub fn new(block: Block, exp: i32) -> Self {
        Self {
            base: BlockEvent::new(block),
            exp,
        }
    }
    pub fn exp_to_drop(&self) -> i32 {
        self.exp
    }
    pub fn set_exp_to_drop(&mut self, value: i32) {
        self.exp = value;
    }
}

event!(BlockFormEvent: BlockGrowEvent, async = base, cancel = yes(base), {
});
impl BlockFormEvent {
    pub fn new(block: Block, new_state: BlockState) -> Self {
        Self {
            base: BlockGrowEvent::new(block, new_state),
        }
    }
}

event!(BlockFromToEvent: BlockEvent, async = base, cancel = yes(flag), {
    to: Option<Block>,
    face: BlockFace,
    cancelled: bool,
});
impl BlockFromToEvent {
    pub fn face(&self) -> BlockFace {
        self.face
    }
    pub fn new(block: Block, face: BlockFace) -> Self {
        Self {
            base: BlockEvent::new(block),
            to: None,
            face,
            cancelled: false,
        }
    }

    pub fn to_block_explicit(block: Block, to: Block) -> Self {
        Self {
            to: Some(to),
            ..Self::new(block, BlockFace::Same)
        }
    }

    pub fn to_block(&self) -> Block {
        self.to.unwrap_or_else(|| self.block().relative(self.face))
    }
}

event!(BlockGrowEvent: BlockEvent, async = base, cancel = yes(flag), {
    new_state: BlockState,
    cancelled: bool,
});
impl BlockGrowEvent {
    pub fn new(block: Block, new_state: BlockState) -> Self {
        Self {
            base: BlockEvent::new(block),
            new_state,
            cancelled: false,
        }
    }
    pub fn new_state(&self) -> &BlockState {
        &self.new_state
    }
    pub fn new_state_mut(&mut self) -> &mut BlockState {
        &mut self.new_state
    }
}

event!(BlockIgniteEvent: BlockEvent, async = base, cancel = yes(flag), {
    cause: IgniteCause,
    igniting_entity: Option<EntitySnapshot>,
    igniting_block: Option<Block>,
    cancelled: bool,
});
impl BlockIgniteEvent {
    pub fn new(
        block: Block,
        cause: IgniteCause,
        igniting_entity: Option<EntitySnapshot>,
        igniting_block: Option<Block>,
    ) -> Self {
        Self {
            base: BlockEvent::new(block),
            cause,
            igniting_entity,
            igniting_block,
            cancelled: false,
        }
    }
    pub fn cause(&self) -> IgniteCause {
        self.cause
    }
    pub fn igniting_entity(&self) -> Option<&EntitySnapshot> {
        self.igniting_entity.as_ref()
    }
    pub fn igniting_block(&self) -> Option<Block> {
        self.igniting_block
    }
    pub fn player(&self) -> Option<Handle> {
        self.igniting_entity
            .as_ref()
            .filter(|entity| entity.entity_type == "minecraft:player")
            .map(|entity| entity.handle)
    }
}

event!(BlockPhysicsEvent: BlockEvent, async = base, cancel = yes(flag), {
    changed: BlockData,
    source_block: Block,
    cancelled: bool,
});
impl BlockPhysicsEvent {
    pub fn source_block(&self) -> Block {
        self.source_block
    }
    pub fn changed_block_data(&self) -> &BlockData {
        &self.changed
    }
    pub fn new(block: Block, changed: BlockData) -> Self {
        Self::with_source(block, changed, block)
    }
    pub fn with_source(block: Block, changed: BlockData, source_block: Block) -> Self {
        Self {
            base: BlockEvent::new(block),
            changed,
            source_block,
            cancelled: false,
        }
    }
    pub fn changed_type(&self) -> &str {
        &self.changed.material
    }
    pub fn with_source_position(block: Block, changed: BlockData, position: [i32; 3]) -> Self {
        Self::with_source(
            block,
            changed,
            Block {
                world: block.world,
                position,
            },
        )
    }
}

event!(BlockPlaceEvent: BlockEvent, async = base, cancel = yes(flag), {
    placed_against: Block,
    item_in_hand: ItemStack,
    player: Handle,
    replaced_state: BlockState,
    can_build: bool,
    hand: EquipmentSlot,
    cancelled: bool,
});
impl BlockPlaceEvent {
    pub fn with_hand(
        placed_block: Block,
        replaced_state: BlockState,
        placed_against: Block,
        item_in_hand: ItemStack,
        the_player: Handle,
        can_build: bool,
        hand: EquipmentSlot,
    ) -> Self {
        Self {
            base: BlockEvent::new(placed_block),
            placed_against,
            item_in_hand,
            player: the_player,
            replaced_state,
            can_build,
            hand,
            cancelled: false,
        }
    }
    pub fn block_against(&self) -> Block {
        self.placed_against
    }
    pub fn item_in_hand(&self) -> &ItemStack {
        &self.item_in_hand
    }
    pub fn player(&self) -> Handle {
        self.player
    }
    pub fn block_replaced_state(&self) -> &BlockState {
        &self.replaced_state
    }
    pub fn can_build(&self) -> bool {
        self.can_build
    }
    pub fn set_build(&mut self, value: bool) {
        self.can_build = value;
    }
    pub fn hand(&self) -> EquipmentSlot {
        self.hand
    }
    pub fn new(
        block: Block,
        replaced: BlockState,
        against: Block,
        item: ItemStack,
        player: Handle,
        can_build: bool,
    ) -> Self {
        Self::with_hand(
            block,
            replaced,
            against,
            item,
            player,
            can_build,
            EquipmentSlot::Hand,
        )
    }
    pub fn block_placed(&self) -> Block {
        self.block()
    }
}

event!(BlockRedstoneEvent: BlockEvent, async = base, cancel = none, {
    old_current: i32,
    new_current: i32,
});
impl BlockRedstoneEvent {
    pub fn new(block: Block, old_current: i32, new_current: i32) -> Self {
        Self {
            base: BlockEvent::new(block),
            old_current,
            new_current,
        }
    }
    pub fn old_current(&self) -> i32 {
        self.old_current
    }
    pub fn new_current(&self) -> i32 {
        self.new_current
    }
    pub fn set_new_current(&mut self, value: i32) -> Result<(), PayloadError> {
        if !(0..=15).contains(&value) {
            return Err(PayloadError::InvalidRedstoneCurrent);
        }
        self.new_current = value;
        Ok(())
    }
}

event!(BlockShearEntityEvent: BlockEvent, async = base, cancel = yes(flag), {
    sheared: Handle,
    tool: ItemStack,
    drops: Vec<ItemStack>,
    cancelled: bool,
});
impl BlockShearEntityEvent {
    pub fn new(dispenser: Block, sheared: Handle, tool: ItemStack, drops: Vec<ItemStack>) -> Self {
        Self {
            base: BlockEvent::new(dispenser),
            sheared,
            tool,
            drops,
            cancelled: false,
        }
    }
    pub fn entity(&self) -> Handle {
        self.sheared
    }
    pub fn tool(&self) -> &ItemStack {
        &self.tool
    }
    pub fn set_drops(&mut self, value: Vec<ItemStack>) {
        self.drops = value;
    }
    pub fn drops(&self) -> &[ItemStack] {
        &self.drops
    }
}

event!(BrewingStartEvent: InventoryBlockStartEvent, async = base, cancel = none, {
    brewing_time: i32,
    recipe_brew_time: i32,
});
impl BrewingStartEvent {
    pub fn new(brewing_stand: Block, source: ItemStack, brewing_time: i32) -> Self {
        Self {
            base: InventoryBlockStartEvent::new(brewing_stand, source),
            brewing_time,
            recipe_brew_time: brewing_time,
        }
    }
    pub fn total_brew_time(&self) -> i32 {
        self.brewing_time
    }
    pub fn recipe_brew_time(&self) -> i32 {
        self.recipe_brew_time
    }
    pub fn brewing_time(&self) -> i32 {
        self.brewing_time
    }
    pub fn set_total_brew_time(&mut self, brew_time: i32) -> Result<(), PayloadError> {
        self.set_brewing_time(brew_time)
    }

    pub fn set_recipe_brew_time(&mut self, brew_time: i32) -> Result<(), PayloadError> {
        if brew_time <= 0 {
            return Err(PayloadError::InvalidBrewTime);
        }
        self.recipe_brew_time = brew_time;
        Ok(())
    }

    pub fn set_brewing_time(&mut self, brew_time: i32) -> Result<(), PayloadError> {
        if brew_time < 0 {
            return Err(PayloadError::InvalidBrewTime);
        }
        self.brewing_time = brew_time;
        Ok(())
    }
}

event!(FluidLevelChangeEvent: BlockEvent, async = base, cancel = yes(flag), {
    new_data: BlockData,
    cancelled: bool,
});
impl FluidLevelChangeEvent {
    pub fn new(fluid: Block, new_data: BlockData) -> Self {
        Self {
            base: BlockEvent::new(fluid),
            new_data,
            cancelled: false,
        }
    }
    pub fn new_data(&self) -> &BlockData {
        &self.new_data
    }
    pub fn set_new_data(&mut self, data: BlockData) -> Result<(), PayloadError> {
        if self.new_data.material != data.material {
            return Err(PayloadError::FluidMaterialChanged);
        }
        self.new_data = data;
        Ok(())
    }
}

event!(InventoryBlockStartEvent: BlockEvent, async = base, cancel = none, {
    source: ItemStack,
});
impl InventoryBlockStartEvent {
    pub fn new(block: Block, source: ItemStack) -> Self {
        Self {
            base: BlockEvent::new(block),
            source,
        }
    }
    pub fn source(&self) -> &ItemStack {
        &self.source
    }
}

event!(MoistureChangeEvent: BlockEvent, async = base, cancel = yes(flag), {
    new_state: BlockState,
    cancelled: bool,
});
impl MoistureChangeEvent {
    pub fn new(block: Block, new_state: BlockState) -> Self {
        Self {
            base: BlockEvent::new(block),
            new_state,
            cancelled: false,
        }
    }
    pub fn new_state(&self) -> &BlockState {
        &self.new_state
    }
    pub fn new_state_mut(&mut self) -> &mut BlockState {
        &mut self.new_state
    }
}

event!(SignChangeEvent: BlockEvent, async = base, cancel = yes(flag), {
    player: Handle,
    lines: Vec<Option<Component>>,
    side: SignSide,
    cancelled: bool,
});
impl SignChangeEvent {
    pub fn new(sign: Block, player: Handle, lines: Vec<Option<Component>>, side: SignSide) -> Self {
        Self {
            base: BlockEvent::new(sign),
            player,
            lines,
            side,
            cancelled: false,
        }
    }
    pub fn player(&self) -> Handle {
        self.player
    }
    pub fn lines(&self) -> &[Option<Component>] {
        &self.lines
    }
    pub fn side(&self) -> SignSide {
        self.side
    }
    pub fn line(&self, index: usize) -> Option<&Component> {
        self.lines.get(index).and_then(Option::as_ref)
    }
    pub fn set_line(&mut self, index: usize, line: Option<Component>) -> Result<(), PayloadError> {
        let slot = self.lines.get_mut(index).ok_or(PayloadError::InvalidSlot)?;
        *slot = line;
        Ok(())
    }
    pub fn front(sign: Block, player: Handle, lines: Vec<Option<Component>>) -> Self {
        Self::new(sign, player, lines, SignSide::Front)
    }
}

event!(SpongeAbsorbEvent: BlockEvent, async = base, cancel = yes(flag), {
    blocks: Vec<BlockState>,
    cancelled: bool,
});
impl SpongeAbsorbEvent {
    pub fn new(block: Block, waterblocks: Vec<BlockState>) -> Self {
        Self {
            base: BlockEvent::new(block),
            blocks: waterblocks,
            cancelled: false,
        }
    }
    pub fn blocks(&self) -> &[BlockState] {
        &self.blocks
    }
    pub fn blocks_mut(&mut self) -> &mut Vec<BlockState> {
        &mut self.blocks
    }
}

event!(TNTPrimeEvent: BlockEvent, async = base, cancel = yes(flag), {
    ignite_cause: PrimeCause,
    priming_entity: Option<Handle>,
    priming_block: Option<Block>,
    cancelled: bool,
});
impl TNTPrimeEvent {
    pub fn new(
        block: Block,
        ignite_cause: PrimeCause,
        priming_entity: Option<Handle>,
        priming_block: Option<Block>,
    ) -> Self {
        Self {
            base: BlockEvent::new(block),
            ignite_cause,
            priming_entity,
            priming_block,
            cancelled: false,
        }
    }
    pub fn cause(&self) -> PrimeCause {
        self.ignite_cause
    }
    pub fn priming_entity(&self) -> Option<Handle> {
        self.priming_entity
    }
    pub fn priming_block(&self) -> Option<Block> {
        self.priming_block
    }
}

impl Action {
    pub fn is_left_click(self) -> bool {
        matches!(self, Self::LeftClickAir | Self::LeftClickBlock)
    }
    pub fn is_right_click(self) -> bool {
        matches!(self, Self::RightClickAir | Self::RightClickBlock)
    }
}
