//! RegionBarSubCommand updates the selected player's preferences on that
//! login. Changing placement never enables a disabled bar.
use super::{
    Player, Session,
    mailbox::Receipt,
    team::{self, Reply},
};
use crate::commands::RegionBar;
use crate::player_data::BarPlacement;
use std::io;

impl Player {
    pub(super) fn apply_region_bar(
        &mut self,
        session: &mut Session<'_>,
        bar: RegionBar,
        placement: Option<BarPlacement>,
        receipt: Option<Receipt>,
    ) -> io::Result<()> {
        let slot = session.slot;
        let at = session.view.center;
        let entity = slot.entity_handle();
        let previous = self.bars;
        let next = slot.on_owner(&session.world.live, move || {
            entity.while_attached(at, || {
                let mut bars = previous;
                let entry = match bar {
                    RegionBar::Tps => &mut bars.tps,
                    RegionBar::Ram => &mut bars.ram,
                };
                if let Some(placement) = placement {
                    entry.placement = placement;
                } else {
                    entry.enabled = !entry.enabled;
                }
                let enabled = entry.enabled;
                (bars, enabled)
            })
        })?;
        let reply = match next {
            None => team::failure("No player was found"),
            Some((bars, enabled)) => {
                self.bars = bars;
                Reply::plain(match placement {
                    Some(value) => {
                        let name = match value {
                            BarPlacement::ActionBar => "action_bar",
                            BarPlacement::BossBar => "boss_bar",
                        };
                        format!(
                            "Set {} bar placement for {} to {name}",
                            bar.name(),
                            slot.name
                        )
                    }
                    None => {
                        let verb = if enabled { "Enabled" } else { "Disabled" };
                        format!("{verb} {} for {}", bar.name(), slot.name)
                    }
                })
            }
        };
        if let Some(receipt) = receipt {
            receipt.accept(reply, || self.bars = previous);
            Ok(())
        } else {
            session.command_reply(reply)
        }
    }
}
