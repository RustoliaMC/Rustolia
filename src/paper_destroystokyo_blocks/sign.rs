//! CraftSign, CraftHangingSign and CraftSignSide.

use super::{
    Uuid,
    block::{BlockEntityKind, BlockError, BlockWorld, CraftBlock, CraftBlockEntityState},
    tiles::DyeColor,
};

pub const SIGN_LINES: usize = 4;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Side {
    Front,
    Back,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct InvalidLine(pub usize);

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CraftSignSide {
    lines: [String; SIGN_LINES],
    filtered: [String; SIGN_LINES],
    originals: [Option<(String, String)>; SIGN_LINES],
    pub color: DyeColor,
    pub glowing: bool,
}

impl Default for CraftSignSide {
    fn default() -> Self {
        Self {
            lines: Default::default(),
            filtered: Default::default(),
            originals: Default::default(),
            color: DyeColor::Black,
            glowing: false,
        }
    }
}

impl CraftSignSide {
    pub fn from_lines(
        lines: [String; SIGN_LINES],
        filtered: [String; SIGN_LINES],
        color: DyeColor,
        glowing: bool,
    ) -> Self {
        Self {
            lines,
            filtered,
            originals: Default::default(),
            color,
            glowing,
        }
    }

    pub fn sanitize_lines<'a>(
        lines: impl IntoIterator<Item = Option<&'a str>>,
    ) -> [String; SIGN_LINES] {
        let mut lines = lines.into_iter();
        std::array::from_fn(|_| lines.next().flatten().unwrap_or_default().to_owned())
    }

    pub fn lines(&self) -> &[String; SIGN_LINES] {
        &self.lines
    }
    pub fn filtered_lines(&self) -> &[String; SIGN_LINES] {
        &self.filtered
    }

    pub fn line(&self, index: usize) -> Result<&str, InvalidLine> {
        self.lines
            .get(index)
            .map(String::as_str)
            .ok_or(InvalidLine(index))
    }

    pub fn set_line(&mut self, index: usize, text: impl Into<String>) -> Result<(), InvalidLine> {
        let line = self.lines.get_mut(index).ok_or(InvalidLine(index))?;
        let text = text.into();
        if text != *line {
            let original = self.originals[index]
                .get_or_insert_with(|| (line.clone(), self.filtered[index].clone()));
            self.filtered[index] = if text == original.0 {
                original.1.clone()
            } else {
                text.clone()
            };
            *line = text;
        }
        Ok(())
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Sign {
    front: CraftSignSide,
    back: CraftSignSide,
    pub waxed: bool,
    pub operator_features_allowed: bool,
}

impl Sign {
    pub(crate) fn seal_lines(&mut self) {
        self.front.originals = Default::default();
        self.back.originals = Default::default();
    }

    pub fn side(&self, side: Side) -> &CraftSignSide {
        match side {
            Side::Front => &self.front,
            Side::Back => &self.back,
        }
    }

    pub fn side_mut(&mut self, side: Side) -> &mut CraftSignSide {
        match side {
            Side::Front => &mut self.front,
            Side::Back => &mut self.back,
        }
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct HangingSign(pub Sign);

pub type CraftSign = CraftBlockEntityState<Sign>;
pub type CraftHangingSign = CraftBlockEntityState<HangingSign>;

pub trait SignWorld: BlockWorld {
    fn allowed_sign_editor(&self, at: CraftBlock) -> Option<Uuid>;
    fn set_allowed_sign_editor(&mut self, at: CraftBlock, player: Option<Uuid>);
    fn sign_side_facing(&self, at: CraftBlock, x: f64, z: f64) -> Side;
    fn player_world(&self, player: Uuid) -> Option<super::block::WorldId>;
    /// Dispatches the Paper event, then the legacy event when it has listeners.
    fn allow_open_sign(&mut self, at: CraftBlock, player: Uuid, side: Side) -> bool;
    fn open_sign_editor(&mut self, at: CraftBlock, player: Uuid, side: Side);
}

fn live_sign(world: &impl SignWorld, at: Option<CraftBlock>) -> Result<CraftBlock, BlockError> {
    let at = at.ok_or(BlockError::Unplaced)?;
    if world.is_world_generation(at) {
        return Err(BlockError::WorldGeneration);
    }
    match world.block_entity(at).map(|tile| tile.snapshot.data.kind()) {
        Some(BlockEntityKind::Sign | BlockEntityKind::HangingSign) => Ok(at),
        Some(_) => Err(BlockError::WrongEntity),
        None => Err(BlockError::Unavailable),
    }
}

macro_rules! sign_actions {
    ($($craft:ident),*) => {$(impl $craft {
        pub fn allowed_editor(&self, world: &impl SignWorld) -> Result<Option<Uuid>, BlockError> {
            Ok(world.allowed_sign_editor(live_sign(world, self.state().handle())?))
        }

        pub fn set_allowed_editor(&self, world: &mut impl SignWorld, player: Option<Uuid>) -> Result<(), BlockError> {
            let at = live_sign(world, self.state().handle())?;
            world.set_allowed_sign_editor(at, player);
            Ok(())
        }

        pub fn interactable_side(&self, world: &impl SignWorld, x: f64, z: f64) -> Result<Side, BlockError> {
            Ok(world.sign_side_facing(live_sign(world, self.state().handle())?, x, z))
        }

        pub fn open_sign(&self, world: &mut impl SignWorld, player: Uuid, side: Side) -> Result<bool, BlockError> {
            let at = live_sign(world, self.state().handle())?;
            if world.player_world(player) != Some(at.world) { return Ok(false); }
            if !world.allow_open_sign(at, player, side) { return Ok(false); }
            live_sign(world, Some(at))?;
            world.set_allowed_sign_editor(at, Some(player));
            world.open_sign_editor(at, player, side);
            Ok(true)
        }
    })*};
}
sign_actions!(CraftSign, CraftHangingSign);
