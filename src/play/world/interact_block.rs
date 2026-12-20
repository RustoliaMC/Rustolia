use super::*;

impl World {
    /// Run on the actor owner before either the block or the held item acts.
    /// Never retain a chunk guard across a listener or request another owner.
    pub(in crate::play) fn interact_block(
        &self,
        view: &View,
        actor: &roster::Slot,
        click: BlockClick,
    ) -> io::Result<BlockUse> {
        let Some(handler) = self.block_interact_events.clone() else {
            return Ok(BlockUse {
                deny_block: click.spectator || click.item_only,
                deny_item: click.on_cooldown,
            });
        };
        let [x, y, z] = click.pos;
        let key = ChunkPos::new(x >> 4, z >> 4);
        let Some(expected) = view.block(click.pos) else {
            return Ok(BlockUse::DENY);
        };
        if !click.usable
            && click
                .item
                .as_ref()
                .filter(|item| item.count > 0)
                .and_then(|item| {
                    let registry = self.registry.as_ref()?;
                    registry.placement_state(registry.id("minecraft:item", &item.id)?)
                })
                .is_none()
            && *expected.name() != crate::chunk::SHELF
            && !crate::chunk::WoodenShelf::block(&expected)
            && !crate::chunk::Bed::is_pair(&expected.name().to_string_lossy())
            && !flower_pot::is_pot(&expected.name().to_string_lossy())
            && !farming::cake::block(&expected.name().to_string_lossy())
            && *expected.name() != crate::chunk::JUKEBOX
            && !crate::chunk::Campfire::block(&expected)
            && *expected.name() != crate::chunk::BEACON
            && *expected.name() != crate::chunk::DAYLIGHT
            && *expected.name() != crate::redstone::sulfur::ID
            && *expected.name() != mobs::tnt::ID
            && *expected.name() != crate::redstone::music::NOTE
            && *expected.name() != crate::chunk::CRAFTER
            && *expected.name() != crate::hopper::compost::ID
            && !click.item.as_ref().is_some_and(|item| {
                matches!(
                    item.id.as_str(),
                    "minecraft:brush"
                        | "minecraft:painting"
                        | "minecraft:item_frame"
                        | "minecraft:glow_item_frame"
                ) || Cushion::color(&item.id).is_some()
            })
            && *expected.name() != crate::chunk::pot::ID
            && *expected.name() != "minecraft:bell"
            && *expected.name() != "minecraft:respawn_anchor"
            && *expected.name() != crate::chunk::vault::ID
            && *expected.name() != "minecraft:end_portal_frame"
            && !(crate::redstone::rail::rail(&expected.name().to_string_lossy())
                && click
                    .item
                    .as_ref()
                    .is_some_and(|item| Boat::cart_item(&item.id).is_some()))
            && *expected.name() != "minecraft:pumpkin"
            && *expected.name() != "minecraft:beehive"
            && !crate::chunk::statue::named(&expected.name().to_string_lossy())
            && *expected.name() != "minecraft:bee_nest"
            && !(crate::chunk::Banner::dye(&expected).is_some()
                && click.item.as_ref().is_some_and(|item| item.is_map()))
            && !((*expected.name() == "minecraft:obsidian"
                || *expected.name() == "minecraft:bedrock")
                && click
                    .item
                    .as_ref()
                    .is_some_and(|item| item.id == "minecraft:end_crystal"))
        {
            return Ok(BlockUse::default());
        }
        let owner = self.live.clone();
        let (uuid, entity_id) = (actor.profile_id, actor.id);
        let result = self.call(view.center, move |chunks| {
            let loaded = chunks.get(&key)?;
            let player = loaded.effects.recipients.get()?.get(uuid)?;
            if player.id() as i32 != entity_id
                || player.is_retired()
                || !owner.owns(player.attached_chunk()?)
                || !owner.owns(key)
            {
                return None;
            }
            let chunk = loaded.chunk.read().unwrap().clone();
            if chunk.block(x, y, z)? != &expected {
                return None;
            }
            Some(handler(BlockInteractEvent {
                uuid,
                entity_id,
                click,
                chunk,
                owner,
            }))
        })?;
        Ok(result.unwrap_or(BlockUse::DENY))
    }
}
