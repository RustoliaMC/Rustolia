//! Canvas FlowableFluidUtils.needsPostProcessing. This prefilter is
//! intentionally less restrictive than actually trying to spread the fluid.
use super::*;

impl Fluids {
    pub(crate) fn liquid_block(&self, id: u32) -> bool {
        self.states.get(id as usize).is_some_and(|s| s.liquid)
    }

    pub(crate) fn needs_post_processing(
        &self,
        registry: &RegistrySnapshot,
        settings: &FluidSettings,
        pos: Pos,
        block: impl FnMut(i32, i32, i32) -> Option<u32>,
    ) -> io::Result<bool> {
        let mut view = self.context(registry, settings, pos, block)?;
        let keep = view.get(pos).is_some_and(|cell| {
            cell.state.fluid.is_some_and(|fluid| {
                !fluid.kind.source() || view.can_flow_normally(cell, fluid.kind)
            })
        });
        view.finish()?;
        Ok(keep)
    }
}

impl<F: FnMut(i32, i32, i32) -> Option<u32>> Context<'_, F> {
    fn can_flow_normally(&mut self, source: Cell, kind: FluidKind) -> bool {
        for face in [DOWN, NORTH, EAST, SOUTH, WEST] {
            let Some(target) = self.adjacent(source, face) else {
                continue;
            };
            if !self.maybe(source, target, face, kind) {
                continue;
            }
            // The source is above or beside this target across a passable
            // face. In either case getUpdatedState predicts flowing fluid.
            // Only the downward check considers replacement of another fluid.
            if target.state.holds(kind.flowing())
                && (face != DOWN || self.replaceable(target, kind.flowing(), face))
            {
                return true;
            }
            // The pin also keeps a target with two contributing sources,
            // even if source conversion is off or the target rejects flow.
            let mut count = 0;
            for side in HORIZONTAL {
                if let Some(peer) = self.adjacent(target, side)
                    && peer.state.source(kind)
                    && self.pass(target, peer, side)
                {
                    count += 1;
                    if count == 2 {
                        return true;
                    }
                }
            }
        }
        false
    }
}
