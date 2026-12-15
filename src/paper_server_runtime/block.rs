use super::{Key, util::BlockPos};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BedEnterProblem {
    TooFarAway,
    Obstructed,
    NotSafe,
    Explosion,
    OtherProblem,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FluidKind {
    Empty,
    Source { falling: bool },
    Flowing { falling: bool },
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PaperFluidData<S> {
    pub state: S,
    pub fluid_type: Key,
    pub amount: u8,
    pub kind: FluidKind,
}

pub trait FluidHost<S> {
    type World;
    fn flow(&self, state: &S, world: Self::World, position: BlockPos) -> [f64; 3];
    fn height(&self, state: &S, world: Self::World, position: BlockPos) -> f32;
}

impl<S> PaperFluidData<S> {
    pub fn is_source(&self) -> bool {
        matches!(self.kind, FluidKind::Source { .. })
    }
    pub fn is_falling(&self) -> Option<bool> {
        match self.kind {
            FluidKind::Source { falling } | FluidKind::Flowing { falling } => Some(falling),
            _ => None,
        }
    }

    pub fn compute_flow<H: FluidHost<S>>(
        &self,
        host: &H,
        world: H::World,
        position: [f64; 3],
    ) -> Option<[f64; 3]> {
        Some(host.flow(&self.state, world, BlockPos::from_point(position)?))
    }

    pub fn compute_height<H: FluidHost<S>>(
        &self,
        host: &H,
        world: H::World,
        position: [f64; 3],
    ) -> Option<f32> {
        Some(host.height(&self.state, world, BlockPos::from_point(position)?))
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PaperPotPatternType<H> {
    pub key: Key,
    pub holder: H,
}
