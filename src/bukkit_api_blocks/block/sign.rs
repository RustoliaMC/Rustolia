//! Front and back text, sign editing, and interaction-side contracts.

use super::super::material::Colorable;
use super::{Component, PlayerId, TileState, Uuid};

#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
pub enum Side {
    Front,
    Back,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct LineIndexError(pub usize);
impl std::fmt::Display for LineIndexError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "sign line {} is outside 0..4", self.0)
    }
}
impl std::error::Error for LineIndexError {}

pub trait SignSide: Colorable {
    fn lines(&self) -> &[Component; 4];
    fn line(&self, index: usize) -> Result<&Component, LineIndexError> {
        self.lines().get(index).ok_or(LineIndexError(index))
    }
    fn set_line(&mut self, index: usize, line: Option<Component>) -> Result<(), LineIndexError>;
    fn legacy_lines(&self) -> [String; 4];
    fn legacy_line(&self, index: usize) -> Result<String, LineIndexError> {
        let mut lines = self.legacy_lines();
        lines
            .get_mut(index)
            .map(std::mem::take)
            .ok_or(LineIndexError(index))
    }
    fn set_legacy_line(&mut self, index: usize, line: Option<&str>) -> Result<(), LineIndexError>;
    fn is_glowing_text(&self) -> bool;
    fn set_glowing_text(&mut self, glowing: bool);
}

pub trait Sign: TileState + Colorable {
    fn side(&self, side: Side) -> &dyn SignSide;
    fn side_mut(&mut self, side: Side) -> &mut dyn SignSide;
    fn target_side(&self, player: PlayerId) -> &dyn SignSide;
    fn interactable_side(&self, x: f64, z: f64) -> Side;
    fn allowed_editor(&self) -> Option<PlayerId>;
    fn allowed_editor_uuid(&self) -> Option<Uuid>;
    fn set_allowed_editor_uuid(&mut self, editor: Option<Uuid>);
    fn is_waxed(&self) -> bool;
    fn set_waxed(&mut self, waxed: bool);
    fn is_operator_features_allowed(&self) -> bool;
    fn set_operator_features_allowed(&mut self, allowed: bool);

    fn lines(&self) -> &[Component; 4] {
        self.side(Side::Front).lines()
    }
    fn line(&self, index: usize) -> Result<&Component, LineIndexError> {
        self.side(Side::Front).line(index)
    }
    fn set_line(&mut self, index: usize, line: Option<Component>) -> Result<(), LineIndexError> {
        self.side_mut(Side::Front).set_line(index, line)
    }
    fn legacy_lines(&self) -> [String; 4] {
        self.side(Side::Front).legacy_lines()
    }
    fn legacy_line(&self, index: usize) -> Result<String, LineIndexError> {
        self.side(Side::Front).legacy_line(index)
    }
    fn set_legacy_line(&mut self, index: usize, line: Option<&str>) -> Result<(), LineIndexError> {
        self.side_mut(Side::Front).set_legacy_line(index, line)
    }
    fn is_editable(&self) -> bool {
        !self.is_waxed()
    }
    fn set_editable(&mut self, editable: bool) {
        self.set_waxed(!editable);
    }
    fn is_glowing_text(&self) -> bool {
        self.side(Side::Front).is_glowing_text()
    }
    fn set_glowing_text(&mut self, glowing: bool) {
        self.side_mut(Side::Front).set_glowing_text(glowing);
    }
}
