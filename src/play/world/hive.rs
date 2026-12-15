//! BeehiveBlock.playerWillDestroy and the two vanilla hive loot tables.
//! Prepare against a private clone. No bees escape and no stack is handed
//! to the ground store until the break is accepted and committed.
use super::*;
use crate::chunk::Hive;
use crate::player_data::Item;

pub(super) struct Release {
    pub hive: Hive,
    pub player: [u8; 16],
}

pub(super) struct Removal {
    pub item: Option<(Item, bool)>,
    pub release: Option<Release>,
}

pub(super) fn remove(
    chunk: &mut ChunkData,
    pos: [i32; 3],
    old: &BlockState,
    action: Option<&events::PlayerEdit>,
    registry: &RegistrySnapshot,
) -> io::Result<Removal> {
    let hive = chunk.remove_hive(pos)?;
    let level = old
        .property("honey_level")
        .and_then(|v| v.to_string_lossy().parse::<u8>().ok())
        .filter(|v| *v <= 5)
        .ok_or_else(|| invalid("invalid hive honey level"))?;
    let occupied = !hive.bees.is_empty();
    let mut result = Removal {
        item: None,
        release: None,
    };
    let Some(actor) = action else {
        if !occupied {
            return Ok(result);
        }
        return Err(invalid("cannot discard hive occupants"));
    };
    let creative = match &actor.action {
        events::Action::Harvest(tool) => {
            if tool
                .as_ref()
                .is_none_or(|stack| stack.enchantment("minecraft:silk_touch") == 0)
            {
                if *old.name() == "minecraft:beehive" {
                    result.item = Some((Item::new("minecraft:beehive", 1)?, false));
                }
                result.release = Some(Release {
                    hive,
                    player: actor.uuid,
                });
                return Ok(result);
            }
            false
        }
        events::Action::Break if occupied || level > 0 => true,
        events::Action::Break => return Ok(result),
        _ => return Err(invalid("unsupported hive replacement")),
    };
    let mut stack = Item::new(&old.name().to_string_lossy(), 1)?;
    stack.set_hive(&hive, level)?;
    crate::menu::metadata(registry, &stack)?;
    result.item = Some((stack, creative));
    Ok(result)
}

pub(super) fn place(
    chunk: &mut ChunkData,
    pos: [i32; 3],
    state: &BlockState,
    edit: Option<&events::PlayerEdit>,
    registry: &RegistrySnapshot,
) -> io::Result<()> {
    let hive = match edit.map(|e| &e.action) {
        Some(events::Action::Place(place)) => {
            let item = &place.item;
            crate::menu::metadata(registry, item)?;
            let level = item.honey_level()?.to_string();
            if *state.name() != item.id.as_str()
                || !state
                    .property("honey_level")
                    .is_some_and(|h| *h == level.as_str())
                || item.components().iter().any(|(key, _)| {
                    *key != Item::BLOCK_STATE
                        && *key != Item::BEES
                        && *key != crate::anvil::CUSTOM_NAME
                })
            {
                return Err(invalid("incompatible hive placement"));
            }
            item.hive()?
        }
        None => Hive::default(),
        _ => return Err(invalid("invalid hive placement action")),
    };
    chunk.set_hive(pos, &hive)
}
