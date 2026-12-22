use super::*;
use crate::play::world::{FarmResult, farming::FarmAction};
use crate::random::RandomSource;

pub(super) enum FarmItem {
    Hoe,
    Shovel,
    Shears,
    Axe,
    Honeycomb,
    Plant(&'static str),
    Bonemeal,
    Water,
}

pub(super) fn item(id: &str) -> Option<FarmItem> {
    Some(match id {
        "minecraft:wooden_hoe"
        | "minecraft:stone_hoe"
        | "minecraft:copper_hoe"
        | "minecraft:iron_hoe"
        | "minecraft:golden_hoe"
        | "minecraft:diamond_hoe"
        | "minecraft:netherite_hoe" => FarmItem::Hoe,
        name if name.starts_with("minecraft:") && name.ends_with("_shovel") => FarmItem::Shovel,
        "minecraft:bone_meal" => FarmItem::Bonemeal,
        "minecraft:shears" => FarmItem::Shears,
        "minecraft:honeycomb" => FarmItem::Honeycomb,
        name if name.starts_with("minecraft:") && name.ends_with("_axe") => FarmItem::Axe,
        "minecraft:potion" | "minecraft:splash_potion" | "minecraft:lingering_potion" => {
            FarmItem::Water
        }
        "minecraft:wheat_seeds"
        | "minecraft:pumpkin_seeds"
        | "minecraft:melon_seeds"
        | "minecraft:beetroot_seeds"
        | "minecraft:carrot"
        | "minecraft:potato"
        | "minecraft:pitcher_pod"
        | "minecraft:torchflower_seeds" => FarmItem::Plant("minecraft:item.crop.plant"),
        "minecraft:sweet_berries" => FarmItem::Plant("minecraft:block.sweet_berry_bush.place"),
        "minecraft:glow_berries" => FarmItem::Plant("minecraft:block.cave_vines.place"),
        "minecraft:kelp" | "minecraft:seagrass" => {
            FarmItem::Plant("minecraft:block.wet_grass.place")
        }
        "minecraft:sea_pickle" => FarmItem::Plant("minecraft:block.slime_block.place"),
        "minecraft:nether_wart" => FarmItem::Plant("minecraft:item.nether_wart.plant"),
        "minecraft:warped_fungus" | "minecraft:crimson_fungus" => {
            FarmItem::Plant("minecraft:block.fungus.place")
        }
        "minecraft:warped_roots" | "minecraft:crimson_roots" => {
            FarmItem::Plant("minecraft:block.roots.place")
        }
        "minecraft:nether_sprouts" => FarmItem::Plant("minecraft:block.nether_sprouts.place"),
        "minecraft:twisting_vines" | "minecraft:weeping_vines" => {
            FarmItem::Plant("minecraft:block.weeping_vines.place")
        }
        "minecraft:sugar_cane" => FarmItem::Plant("minecraft:block.grass.place"),
        "minecraft:bamboo" => FarmItem::Plant("minecraft:block.bamboo.place"),
        "minecraft:chorus_plant" | "minecraft:chorus_flower" => {
            FarmItem::Plant("minecraft:block.wood.place")
        }
        "minecraft:cactus_flower" => FarmItem::Plant("minecraft:block.cactus_flower.place"),
        "minecraft:cactus" => FarmItem::Plant("minecraft:block.wool.place"),
        "minecraft:farmland" => FarmItem::Plant("minecraft:block.gravel.place"),
        "minecraft:snow" => FarmItem::Plant("minecraft:block.snow.place"),
        "minecraft:azalea_leaves" | "minecraft:flowering_azalea_leaves" => {
            FarmItem::Plant("minecraft:block.azalea_leaves.place")
        }
        "minecraft:cherry_leaves" => FarmItem::Plant("minecraft:block.cherry_leaves.place"),
        "minecraft:red_poplar_leaves"
        | "minecraft:orange_poplar_leaves"
        | "minecraft:yellow_poplar_leaves" => {
            FarmItem::Plant("minecraft:block.poplar_leaves.place")
        }
        name if world::farming::leaf_name(name) || world::farming::sapling_name(name) => {
            FarmItem::Plant("minecraft:block.grass.place")
        }
        _ => FarmItem::Plant(
            world::farming::garden_sound(id).or_else(|| world::farming::coral_sound(id))?,
        ),
    })
}

impl Player {
    pub(super) fn harvest_berries(
        &mut self,
        session: &mut Session<'_>,
        pos: [i32; 3],
        state: &BlockState,
        face: usize,
    ) -> io::Result<bool> {
        // SweetBerryBushBlock.useItemOn yields to bone meal before maturity.
        let cave = *state.name() != "minecraft:sweet_berry_bush";
        let mature = state.property("age").is_some_and(|age| *age == "3");
        if cave {
            if !state.property("berries").is_some_and(|v| *v == "true") {
                return Ok(false);
            }
        } else if !mature
            && (state.property("age").is_none_or(|age| *age != "2")
                || self.inventory[self.selected]
                    .as_ref()
                    .is_some_and(|stack| stack.id == "minecraft:bone_meal"))
        {
            return Ok(false);
        }
        if self.dead()
            || self.has_transient_items()
            || (session.world.copied() && !session.world.in_place_java())
        {
            return Ok(true);
        }
        let sound = session
            .registry
            .id(
                "minecraft:sound_event",
                if cave {
                    "minecraft:block.cave_vines.pick_berries"
                } else {
                    "minecraft:block.sweet_berry_bush.pick_berries"
                },
            )
            .ok_or_else(|| invalid("missing berry harvest sound"))?;
        let result = session.world.farm(
            &session.view,
            state.clone(),
            session.slot,
            face,
            FarmAction::Pick(pos),
        )?;
        if result == FarmResult::Harvest {
            let pitch = 0.8 + self.random.next_float() * 0.4;
            session
                .world
                .effects
                .block_sound(pos, sound, 1., pitch, None);
        }
        if matches!(result, FarmResult::Harvest | FarmResult::HarvestCancelled) {
            session.flush()?;
            self.swing_interaction(session, false, true)?;
        }
        // A stale harvest must not redirect to the item in hand.
        Ok(true)
    }

    pub(super) fn use_farm_item(
        &mut self,
        session: &mut Session<'_>,
        against: [i32; 3],
        hand: u32,
        face: usize,
        kind: FarmItem,
    ) -> io::Result<bool> {
        let index = if hand == 0 { self.selected } else { 40 };
        let Some(stack) = self.inventory[index].as_ref() else {
            return Ok(false);
        };
        let Some(expected) = session.view.block(against) else {
            return Ok(false);
        };
        if matches!(kind, FarmItem::Water) && !world::farming::makes_mud(&expected, face, stack) {
            return Ok(false);
        }
        if matches!(kind, FarmItem::Axe | FarmItem::Honeycomb)
            && !world::farming::CopperUse::applies(&expected, &stack.id, self.motion.shift)
        {
            return Ok(false);
        }
        // BlockTransformer yields to an offhand shield unless sneaking.
        let tool = matches!(kind, FarmItem::Hoe | FarmItem::Axe | FarmItem::Shovel);
        if tool
            && hand == 0
            && !self.motion.shift
            && self.inventory[40]
                .as_ref()
                .is_some_and(|s| s.id == "minecraft:shield")
        {
            return Ok(false);
        }
        let tool = tool || matches!(kind, FarmItem::Shears);
        let registry = session.registry;
        let Ok(meta) = crate::menu::metadata(registry, stack) else {
            return Ok(false);
        };
        if self.dead()
            || self.has_transient_items()
            || (session.world.copied() && !session.world.in_place_java())
            || (tool && meta.max_damage == 0)
        {
            self.force_held_slot(session, index)?;
            return Ok(false);
        }
        let original = stack.clone();
        let sound_id = |name: &str| {
            registry
                .id("minecraft:sound_event", name)
                .ok_or_else(|| invalid("missing farming sound"))
        };
        let sound = match kind {
            FarmItem::Hoe => Some(("minecraft:item.hoe.till", 1.)),
            FarmItem::Shovel => Some(("minecraft:item.shovel.flatten", 1.)),
            FarmItem::Shears => Some(("minecraft:block.growing_plant.crop", 1.)),
            FarmItem::Plant(name) => Some((name, 0.8)),
            FarmItem::Bonemeal | FarmItem::Water | FarmItem::Axe | FarmItem::Honeycomb => None,
        }
        .map(|(name, pitch)| sound_id(name).map(|id| (id, pitch)))
        .transpose()?;
        let sapling_sound = (stack.id == "minecraft:bamboo")
            .then(|| sound_id("minecraft:block.bamboo_sapling.place"))
            .transpose()?;
        let placement = BlockPlacement {
            door: None,
            against,
            hand,
            item: stack.clone(),
        };
        let result = session.world.farm(
            &session.view,
            expected,
            session.slot,
            face,
            FarmAction::Use(placement),
        )?;
        let predicted = match result {
            FarmResult::Pass => return Ok(false),
            FarmResult::MudCancelled
                if original.count > 1 || self.abilities.mode == GameMode::Creative =>
            {
                self.sync_contents(session)?;
                return Ok(false);
            }
            FarmResult::Denied | FarmResult::MudCancelled => {
                self.force_held_slot(session, index)?;
                return Ok(false);
            }
            FarmResult::BonemealCancelled => {
                // ItemStack.useOn restores the count but retains SUCCESS_SERVER.
                // The growth event and swing still precede the actor corrections.
                session.flush()?;
                self.swing_interaction(session, hand == 1, false)?;
                return Ok(true);
            }
            FarmResult::Till
            | FarmResult::WaterPlant(_)
            | FarmResult::Trim
            | FarmResult::Mud
            | FarmResult::Plant(_)
            | FarmResult::Copper(_) => true,
            FarmResult::Bonemeal => false,
            FarmResult::Harvest | FarmResult::HarvestCancelled => {
                unreachable!("harvesting has no placement")
            }
        };

        // A veto or stale target must leave the stack and Unbreaking RNG intact.
        let survival = self.abilities.mode == GameMode::Survival;
        if survival {
            let stack = self.inventory[index].as_mut().unwrap();
            if !tool {
                stack.count -= 1;
                if stack.count == 0 {
                    self.inventory[index] = None;
                }
            } else {
                self.wear_and_break(session, index, 1, meta.max_damage)?;
            }
        }
        self.complete_block_action(session, index, &original)?;
        if let FarmResult::Plant(pos) = result
            && let Some(state) = session.view.block(pos)
        {
            let placed = state.name().to_string_lossy();
            self.advance_with_item(session, &original, |tool| {
                crate::triggers::TriggerEvent::PlacedBlock { pos, tool }
            })?;
            self.advance_event(session, crate::advancements::Event::Place, &placed)?;
        }
        // ItemStack.useOn takes the sound from the placed state, even though
        // the sound plays at the clicked block and excludes the actor.
        if let Some((mut sound, pitch)) = sound {
            if let (FarmResult::Plant(pos), Some(sapling)) = (result, sapling_sound)
                && session
                    .view
                    .block(pos)
                    .is_some_and(|s| *s.name() == "minecraft:bamboo_sapling")
            {
                sound = sapling;
            }
            session
                .world
                .effects
                .block_sound(against, sound, 1., pitch, Some(session.slot.id));
        }
        session.flush()?;
        self.swing_interaction(session, hand == 1, predicted)?;
        if survival {
            self.send_slot(session.conn, registry, index)?;
        }
        Ok(true)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Cursor;

    #[test]
    fn cactus_flower_uses_its_own_planting_sound() {
        assert!(matches!(
            item("minecraft:cactus_flower"),
            Some(FarmItem::Plant("minecraft:block.cactus_flower.place"))
        ));
    }

    #[test]
    fn shovel_interactions_recognize_each_material() {
        for material in [
            "wooden",
            "stone",
            "copper",
            "iron",
            "golden",
            "diamond",
            "netherite",
        ] {
            assert!(matches!(
                item(&format!("minecraft:{material}_shovel")),
                Some(FarmItem::Shovel)
            ));
        }
        assert!(item("example:wooden_shovel").is_none());
    }

    #[test]
    #[ignore = "requires the Canvas registry snapshot"]
    fn shovel_flattening_wears_and_breaks_only_in_survival() -> io::Result<()> {
        let dir = tempfile::tempdir()?;
        let registry = Arc::new(RegistrySnapshot::load(crate::registry::VANILLA_SNAPSHOT)?);
        let settings = PlaySettings::default();
        let (mut world, executor) = World::open(dir.path(), settings.rate)?;
        world.registry = Some(registry.clone());
        world.install_ground(
            dir.path(),
            registry.clone(),
            Default::default(),
            Default::default(),
        )?;
        let time = time::Time::start(dir.path(), &registry, &world, None)?;
        world.time = Some(time.clone());
        let roster = Roster::default();
        world.install_mobs(
            dir.path(),
            registry.clone(),
            roster.entities(),
            &settings,
            false,
        )?;
        let profile = Profile {
            id: [5; 16],
            name: "Digger".into(),
            properties: Vec::new(),
        };
        let slot = roster.reserve(&world, &profile)?.unwrap();
        let (view, _) = world.watch(CENTER)?;
        let mut conn = Connection::new(transport::Transport::Memory(Cursor::default()));
        let mut session = Session::new(&mut conn, &registry, &world, &slot, &time, &settings, view);
        session.revisions.insert(CENTER, 0);
        let mut player = Player {
            waiting: false,
            ..Default::default()
        };
        let pos = [40, 66, 40];
        let mut shovel = Item::new("iron_shovel", 1)?;
        let max = crate::menu::metadata(&registry, &shovel)?.max_damage;
        shovel.set_damage(max - 2)?;
        player.inventory[0] = Some(shovel);

        for (mode, damage) in [
            (GameMode::Creative, Some(max - 2)),
            (GameMode::Survival, Some(max - 1)),
            (GameMode::Survival, None),
        ] {
            player.abilities = PlayerAbilities::new(mode);
            world.set_block(&session.view, pos, BlockState::new("minecraft:dirt"))?;
            let before = player.inventory[0].as_ref().map(Item::damage);
            assert!(!player.use_farm_item(&mut session, pos, 0, 0, FarmItem::Shovel)?);
            assert_eq!(player.inventory[0].as_ref().map(Item::damage), before);
            assert!(player.place(&mut session, [40, 67, 40], 0, 1, [0.5; 3])?);
            assert_eq!(
                *session.view.block(pos).unwrap().name(),
                "minecraft:dirt_path"
            );
            assert_eq!(player.inventory[0].as_ref().map(Item::damage), damage);
        }
        drop(session);
        executor.shutdown().unwrap();
        Ok(())
    }
}
