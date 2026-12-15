//! Decorative blocks, signs, and skulls.

use crate::block_state::{block_set::WoodType, enums::RotationSegment};
use crate::phys::shapes::{Shapes, VoxelShape};

use super::collections::DyeColor;
use super::contracts::{BlockEntityKind, Interaction};
use super::geometry::{
    Connections, CrossCollisionBlock, HorizontalDirectionalBlock, LightGeometry, column, cuboid,
    orient_north,
};
use super::transform::{Mirror, Rotation};
use super::{Axis, BlockPos, Direction, HORIZONTAL, relative};

pub trait BeaconBeamBlock {
    fn color(&self) -> DyeColor;
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct StainedGlassBlock(pub DyeColor);
impl BeaconBeamBlock for StainedGlassBlock {
    fn color(&self) -> DyeColor {
        self.0
    }
}
impl StainedGlassBlock {
    pub const LIGHT: LightGeometry = LightGeometry::Transparent;
}

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct PaneNeighbor {
    pub face_sturdy: bool,
    pub connection_exception: bool,
    pub iron_bars: bool,
    pub wall: bool,
}
impl PaneNeighbor {
    pub const fn attaches(self) -> bool {
        self.face_sturdy && !self.connection_exception || self.iron_bars || self.wall
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct StainedGlassPaneBlock {
    pub color: DyeColor,
    pub connections: Connections,
    pub waterlogged: bool,
}
impl BeaconBeamBlock for StainedGlassPaneBlock {
    fn color(&self) -> DyeColor {
        self.color
    }
}
impl StainedGlassPaneBlock {
    pub fn new(color: DyeColor) -> Self {
        Self {
            color,
            connections: Connections::default(),
            waterlogged: false,
        }
    }

    pub fn placement(
        color: DyeColor,
        pos: BlockPos,
        waterlogged: bool,
        mut at: impl FnMut(BlockPos, Direction) -> PaneNeighbor,
    ) -> Self {
        // IronBarsBlock checks its four support faces in N/S/W/E order.
        let connections = Connections::from_directions(
            [
                Direction::North,
                Direction::South,
                Direction::West,
                Direction::East,
            ]
            .into_iter()
            .filter(|&side| relative(pos, side).is_some_and(|p| at(p, side.opposite()).attaches())),
        );
        Self {
            color,
            connections,
            waterlogged,
        }
    }

    pub fn update_neighbor(self, side: Direction, neighbor: PaneNeighbor) -> Self {
        let connections = Connections::from_directions(HORIZONTAL.into_iter().filter(|&f| {
            if f == side {
                neighbor.attaches()
            } else {
                self.connections.contains(f)
            }
        }));
        Self {
            connections,
            ..self
        }
    }

    pub fn rotate(self, rotation: Rotation) -> Self {
        Self {
            connections: self.connections.rotate(rotation),
            ..self
        }
    }
    pub fn mirror(self, mirror: Mirror) -> Self {
        Self {
            connections: self.connections.mirror(mirror),
            ..self
        }
    }

    pub fn shape(self) -> VoxelShape {
        CrossCollisionBlock {
            post_width: 2.0,
            post_height: 16.0,
            wall_width: 2.0,
            wall_height: 16.0,
            collision_height: 16.0,
        }
        .shape(self.connections, false)
    }

    pub fn visual_shape() -> VoxelShape {
        Shapes::empty()
    }

    pub fn skip_rendering(
        self,
        side: Direction,
        same_block: bool,
        matching_bar_property: bool,
        neighbor: Connections,
        inherited: bool,
    ) -> bool {
        inherited
            || (same_block || matching_bar_property)
                && (side.axis() == Axis::Y
                    || self.connections.contains(side) && neighbor.contains(side.opposite()))
    }
}

pub struct TintedGlassBlock;
impl TintedGlassBlock {
    pub const LIGHT_DAMPENING: u8 = 15;
    pub const PROPAGATES_SKYLIGHT: bool = false;
    pub const LIGHT: LightGeometry = LightGeometry::TintedGlass;
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct WoolCarpetBlock(pub DyeColor);
impl WoolCarpetBlock {
    pub const fn color(self) -> DyeColor {
        self.0
    }
    pub fn shape() -> VoxelShape {
        column(16.0, 16.0, 0.0, 1.0)
    }
    pub fn can_survive(pos: BlockPos, is_empty: impl FnOnce(BlockPos) -> bool) -> bool {
        relative(pos, Direction::Down).is_some_and(|p| !is_empty(p))
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct GlazedTerracottaBlock(pub HorizontalDirectionalBlock);
impl GlazedTerracottaBlock {
    pub const fn placement(player: HorizontalDirectionalBlock) -> Self {
        Self(player.rotate(Rotation::Clockwise180))
    }
    pub const fn rotate(self, rotation: Rotation) -> Self {
        Self(self.0.rotate(rotation))
    }
    pub const fn mirror(self, mirror: Mirror) -> Self {
        Self(self.0.mirror(mirror))
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct AbstractBannerBlock(pub DyeColor);
impl AbstractBannerBlock {
    pub const ENTITY_KIND: BlockEntityKind = BlockEntityKind::Banner;
    pub const POSSIBLE_TO_RESPAWN_IN: bool = true;
    pub const fn color(self) -> DyeColor {
        self.0
    }
    pub fn new_block_entity<E>(
        self,
        pos: BlockPos,
        create: impl FnOnce(BlockPos, DyeColor) -> E,
    ) -> E {
        create(pos, self.0)
    }
    pub fn clone_item<T>(entity_item: Option<T>, fallback: impl FnOnce() -> T) -> T {
        entity_item.unwrap_or_else(fallback)
    }
}

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub enum SignAttachment {
    Wall,
    #[default]
    Ground,
}
impl SignAttachment {
    pub const fn serialized_name(self) -> &'static str {
        match self {
            Self::Wall => "wall",
            Self::Ground => "ground",
        }
    }
}

pub trait PlainSignBlock {
    fn attachment(&self) -> SignAttachment;

    fn attachment_point(sign: Option<&Self>) -> SignAttachment {
        sign.map_or(SignAttachment::Ground, Self::attachment)
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum SignTextSlot {
    Front,
    Back,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum OpenSignCause {
    Unknown,
    Place,
    Plugin,
    Interact,
}

pub trait SignEntity {
    type Player: Eq;

    fn is_waxed(&self) -> bool;
    fn editor(&self) -> Option<&Self::Player>;
    fn slot_facing(&self, player: &Self::Player) -> SignTextSlot;
    fn editable(&self, slot: SignTextSlot, filtered: bool) -> bool;
    fn execute_click_commands(&mut self, player: &Self::Player, slot: SignTextSlot) -> bool;
    fn play_failed_sound(&mut self);
    fn set_editor(&mut self, player: &Self::Player);
    fn show_editor(&mut self, player: &Self::Player, slot: SignTextSlot);
}
pub trait SignApplicator<E: SignEntity> {
    fn can_apply(&self, sign: &E, slot: SignTextSlot, player: &E::Player) -> bool;
    fn try_apply(&mut self, sign: &mut E, slot: SignTextSlot, player: &E::Player) -> bool;
    fn award_used_stat(&mut self, player: &E::Player);
    fn emit_block_change(&mut self, sign: &E, player: &E::Player);
    fn consume(&mut self, player: &E::Player);
}
pub trait SignOpenEvents<E: SignEntity> {
    fn modern(
        &mut self,
        sign: &E,
        player: &E::Player,
        slot: SignTextSlot,
        cause: OpenSignCause,
    ) -> bool;
    /// Returning `None` means the legacy event has no listeners.
    fn legacy(
        &mut self,
        sign: &E,
        player: &E::Player,
        slot: SignTextSlot,
        cause: OpenSignCause,
    ) -> Option<bool>;
}

pub trait SignOrientation<S> {
    fn y_rotation_degrees(&self, state: &S) -> f32;
    fn hitbox_center(&self, _state: &S) -> [f64; 3] {
        SignBlock::SIGN_HITBOX_CENTER
    }
}

pub struct SignBlock {
    pub waterlogged: bool,
    pub wood: WoodType,
}

impl SignBlock {
    pub const ENTITY_KIND: BlockEntityKind = BlockEntityKind::Sign;
    pub const POSSIBLE_TO_RESPAWN_IN: bool = true;
    pub const SIGN_HITBOX_CENTER: [f64; 3] = [0.5; 3];
    pub fn shape() -> VoxelShape {
        column(8.0, 8.0, 0.0, 16.0)
    }
    pub fn wood_type(block: Option<&Self>) -> WoodType {
        block.map_or(WoodType::OAK, |sign| sign.wood)
    }

    pub fn use_item<E: SignEntity, I: SignApplicator<E>>(
        sign: Option<&mut E>,
        player: &E::Player,
        applicator: Option<&mut I>,
        may_build: bool,
        server_level: bool,
    ) -> Interaction {
        let Some(sign) = sign else {
            return Interaction::Pass;
        };
        let applicator = applicator.filter(|_| may_build);
        if !server_level {
            return if applicator.is_none() && !sign.is_waxed() {
                Interaction::Consume
            } else {
                Interaction::Success
            };
        }
        let Some(applicator) = applicator
            .filter(|_| !sign.is_waxed() && sign.editor().is_none_or(|editor| editor == player))
        else {
            return Interaction::TryWithEmptyHand;
        };
        let slot = sign.slot_facing(player);
        if !applicator.can_apply(sign, slot, player) || !applicator.try_apply(sign, slot, player) {
            return Interaction::TryWithEmptyHand;
        }
        sign.execute_click_commands(player, slot);
        applicator.award_used_stat(player);
        applicator.emit_block_change(sign, player);
        applicator.consume(player);
        Interaction::Success
    }

    pub fn use_without_item<E: SignEntity>(
        sign: Option<&mut E>,
        player: &E::Player,
        server_level: bool,
        may_build: bool,
        filtered: bool,
        events: &mut impl SignOpenEvents<E>,
    ) -> Interaction {
        let Some(sign) = sign else {
            return Interaction::Pass;
        };
        if !server_level {
            return Interaction::Consume;
        }
        let slot = sign.slot_facing(player);
        let executed = sign.execute_click_commands(player, slot);
        if sign.is_waxed() {
            sign.play_failed_sound();
        } else if !executed {
            if !may_build
                || sign.editor().is_some_and(|editor| editor != player)
                || !sign.editable(slot, filtered)
            {
                return Interaction::Pass;
            }
            Self::open_text_edit(sign, player, slot, OpenSignCause::Interact, events);
        }
        Interaction::SuccessServer
    }

    pub fn open_text_edit<E: SignEntity>(
        sign: &mut E,
        player: &E::Player,
        slot: SignTextSlot,
        cause: OpenSignCause,
        events: &mut impl SignOpenEvents<E>,
    ) -> bool {
        if !events.modern(sign, player, slot, cause)
            || events.legacy(sign, player, slot, cause) == Some(false)
        {
            return false;
        }
        sign.set_editor(player);
        sign.show_editor(player, slot);
        true
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum SkullType {
    Player,
    Piglin,
    WitherSkeleton,
}

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct PlayerHeadBlock {
    rotation: u8,
    pub powered: bool,
}
impl PlayerHeadBlock {
    pub const TYPE: SkullType = SkullType::Player;
    pub const ENTITY_KIND: BlockEntityKind = BlockEntityKind::Skull;
    pub fn placement(yaw: f32, neighbor_signal: bool) -> Self {
        let rotation = RotationSegment::from_degrees(yaw) as u8;
        Self {
            rotation,
            powered: neighbor_signal,
        }
    }
    pub const fn rotation_segment(self) -> u8 {
        self.rotation
    }
    pub fn rotate(self, rotation: Rotation) -> Self {
        Self {
            rotation: rotation
                .rotate_index(i32::from(self.rotation), 16)
                .unwrap_or(0) as u8,
            ..self
        }
    }
    pub fn mirror(self, mirror: Mirror) -> Self {
        Self {
            rotation: mirror
                .mirror_index(i32::from(self.rotation), 16)
                .unwrap_or(0) as u8,
            ..self
        }
    }
    pub fn shape() -> VoxelShape {
        column(8.0, 8.0, 0.0, 8.0)
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct WallSkull {
    pub facing: HorizontalDirectionalBlock,
    pub powered: bool,
}
impl Default for WallSkull {
    fn default() -> Self {
        Self {
            facing: HorizontalDirectionalBlock::NORTH,
            powered: false,
        }
    }
}

impl WallSkull {
    pub fn placement(
        pos: BlockPos,
        nearest: impl IntoIterator<Item = Direction>,
        powered: bool,
        mut replaceable: impl FnMut(BlockPos) -> bool,
    ) -> Option<Self> {
        nearest.into_iter().find_map(|side| {
            let facing = HorizontalDirectionalBlock::new(side.opposite())?;
            let at = relative(pos, side)?;
            (!replaceable(at)).then_some(Self { facing, powered })
        })
    }
    pub const fn rotate(self, rotation: Rotation) -> Self {
        Self {
            facing: self.facing.rotate(rotation),
            ..self
        }
    }
    pub const fn mirror(self, mirror: Mirror) -> Self {
        Self {
            facing: self.facing.mirror(mirror),
            ..self
        }
    }
    pub fn shape(self, kind: SkullType) -> VoxelShape {
        let width = if kind == SkullType::Piglin { 10.0 } else { 8.0 };
        let radius = width / 2.0;
        orient_north(
            &cuboid([8.0 - radius, 4.0, 8.0], [8.0 + radius, 12.0, 16.0]),
            self.facing.facing(),
        )
    }
}

pub fn skull_power_update(
    powered: bool,
    client_side: bool,
    neighbor_signal: bool,
    permit_change: impl FnOnce(bool) -> bool,
) -> bool {
    if !client_side && powered != neighbor_signal && permit_change(neighbor_signal) {
        neighbor_signal
    } else {
        powered
    }
}

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct PlayerWallHeadBlock(pub WallSkull);
impl PlayerWallHeadBlock {
    pub const TYPE: SkullType = SkullType::Player;
}

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct PiglinWallSkullBlock(pub WallSkull);
impl PiglinWallSkullBlock {
    pub const TYPE: SkullType = SkullType::Piglin;
    pub fn shape(self) -> VoxelShape {
        self.0.shape(Self::TYPE)
    }
}

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct WitherWallSkullBlock(pub WallSkull);
impl WitherWallSkullBlock {
    pub const TYPE: SkullType = SkullType::WitherSkeleton;
    pub fn placed_by(pos: BlockPos, check_spawn: impl FnOnce(BlockPos)) {
        check_spawn(pos);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn colored_glass_and_skull_shapes() {
        let pane = StainedGlassPaneBlock::placement(DyeColor::Purple, [0; 3], true, |at, face| {
            PaneNeighbor {
                face_sturdy: at == [1, 0, 0] && face == Direction::West,
                ..PaneNeighbor::default()
            }
        });
        assert_eq!(pane.color(), DyeColor::Purple);
        assert!(pane.waterlogged && pane.connections.contains(Direction::East));
        assert!(pane.shape().contains([0.9, 0.5, 0.5].into()));
        let skull = PiglinWallSkullBlock::default().shape();
        assert_eq!(skull.min(Axis::X), 3.0 / 16.0);
        assert_eq!(skull.max(Axis::Z), 1.0);
        assert_eq!(
            PlayerHeadBlock::placement(-90.0, false).rotation_segment(),
            12
        );
    }

    #[test]
    fn sign_events_preserve_wax_and_editor_order() {
        #[derive(Default)]
        struct Sign {
            waxed: bool,
            editor: Option<u128>,
            commands: usize,
            failed: bool,
            shown: bool,
        }
        impl SignEntity for Sign {
            type Player = u128;
            fn is_waxed(&self) -> bool {
                self.waxed
            }
            fn editor(&self) -> Option<&u128> {
                self.editor.as_ref()
            }
            fn slot_facing(&self, _: &u128) -> SignTextSlot {
                SignTextSlot::Back
            }
            fn editable(&self, _: SignTextSlot, _: bool) -> bool {
                true
            }
            fn execute_click_commands(&mut self, _: &u128, _: SignTextSlot) -> bool {
                self.commands += 1;
                false
            }
            fn play_failed_sound(&mut self) {
                self.failed = true;
            }
            fn set_editor(&mut self, player: &u128) {
                self.editor = Some(*player);
            }
            fn show_editor(&mut self, _: &u128, _: SignTextSlot) {
                self.shown = true;
            }
        }
        struct Events(bool);
        impl SignOpenEvents<Sign> for Events {
            fn modern(
                &mut self,
                _: &Sign,
                _: &u128,
                slot: SignTextSlot,
                cause: OpenSignCause,
            ) -> bool {
                assert_eq!((slot, cause), (SignTextSlot::Back, OpenSignCause::Interact));
                true
            }
            fn legacy(
                &mut self,
                _: &Sign,
                _: &u128,
                _: SignTextSlot,
                _: OpenSignCause,
            ) -> Option<bool> {
                Some(self.0)
            }
        }
        let mut sign = Sign::default();
        assert_eq!(
            SignBlock::use_without_item(Some(&mut sign), &7, true, true, false, &mut Events(false)),
            Interaction::SuccessServer
        );
        assert_eq!((sign.editor, sign.shown), (None, false));
        SignBlock::use_without_item(Some(&mut sign), &7, true, true, false, &mut Events(true));
        assert_eq!((sign.editor, sign.shown), (Some(7), true));
        sign.waxed = true;
        SignBlock::use_without_item(Some(&mut sign), &8, true, false, false, &mut Events(false));
        assert_eq!((sign.commands, sign.failed), (3, true));
    }
}
