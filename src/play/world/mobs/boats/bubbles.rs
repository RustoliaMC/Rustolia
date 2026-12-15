//! BubbleColumnBlock.entityInside dispatches once per contact pass. Only
//! AbstractBoat replaces the surface impulse with a sixty-tick countdown.
use super::*;
use crate::play::VehicleAction;
use crate::random::RandomSource;

impl Boat {
    pub(super) fn bubble_contacts(
        &mut self,
        sim: &Simulation,
        terrain: &Terrain,
        blocks: &mut Blocks<'_, impl FnMut(i32, i32, i32) -> Option<u32>>,
        mut surface: impl FnMut(bool),
    ) -> io::Result<()> {
        let body = self.body();
        let [x0, y0, z0] = body.min.map(|v| (v + 1e-5).floor() as i32);
        let [x1, y1, z1] = body.max.map(|v| (v - 1e-5).floor() as i32);
        for z in z0..=z1 {
            for y in y0..=y1 {
                for x in x0..=x1 {
                    let pos = [x, y, z];
                    let Some((state, _)) = blocks.at(pos)? else {
                        continue;
                    };
                    if state.name != "minecraft:bubble_column"
                        || !sim.cart_event(terrain, self, || VehicleAction::BubbleColumn(pos))
                    {
                        continue;
                    }
                    let column = crate::drops::contact::Column::at(blocks, pos, state)?;
                    if column.open && !self.is_cart() {
                        surface(column.down);
                        continue;
                    }
                    column.apply(&mut self.pose.motion);
                    if column.open {
                        farming::bubble::particles(sim, pos)?;
                    } else if let Some(charge) = &mut self.charge {
                        charge.reset_fall();
                    }
                }
            }
        }
        Ok(())
    }

    pub(super) fn boat_bubbles(
        &mut self,
        sim: &Simulation,
        terrain: &Terrain,
        blocks: &mut Blocks<'_, impl FnMut(i32, i32, i32) -> Option<u32>>,
        splashes: &mut Vec<([f64; 3], i32)>,
    ) -> io::Result<()> {
        let mut surface = None;
        for _ in 0..2 {
            let mut splashed = 0;
            let above = !self.underwater();
            self.bubble_contacts(sim, terrain, blocks, |down| {
                surface = Some(down);
                if above && sim.sound_seed.lock().unwrap().next_bounded(100) == 0 {
                    splashed += 1;
                }
            })?;
            for _ in 0..splashed {
                let driver = self.driver_seats().next().map_or(-1, |seat| seat.player);
                splashes.push((self.pose.pos, driver));
            }
        }
        let Some(down) = surface else {
            self.bubble_time = 0;
            return Ok(());
        };
        if self.bubble_time == 0 {
            self.bubble_time = 60;
        }
        self.bubble_time -= 1;
        if self.bubble_time == 0 {
            let event = if down {
                self.pose.motion[1] -= 0.7;
                71 // BOAT_SINK
            } else {
                self.pose.motion[1] = 0.6;
                72 // BOAT_LAUNCH
            };
            self.bubble_event = (self.bubble_event.0.wrapping_add(1), event);
        }
        Ok(())
    }
}

