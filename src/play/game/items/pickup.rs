use super::*;
use crate::physics::PickupArea;
use world::ground::pickup::Attempt;

pub(super) fn collect(
    session: &mut Session<'_>,
    player: &mut Player,
    area: PickupArea,
    items: &BTreeMap<i32, GroundItem>,
    controls: &PlayerControls,
) -> io::Result<()> {
    let mut candidates = items
        .values()
        .filter(|entity| entity.pickup_delay() <= 0 && area.touches(&entity.bounds()))
        .collect::<Vec<_>>();
    candidates.sort_unstable_by_key(|item| world::ground::pickup::order(item));
    for entity in candidates {
        if session.player_details {
            session.slot.refresh_details(player.details());
        }
        let (next, messages) = session.world.pick_up_controlled(
            &session.view,
            session.slot,
            Attempt {
                cell: entity.chunk(),
                id: entity.id(),
                area,
                inventory: player.inventory.clone(),
                selected: player.selected,
                mode: player.abilities.mode,
            },
            controls,
        )?;
        player.inventory = next;
        for message in messages {
            session.message(&message)?;
        }
    }
    Ok(())
}
