// SPDX-License-Identifier: GPL-3.0-only
//! Typed component services backed by the same store-scoped server operations
//! as the original imports.
use crate::{ServerBackend, abi, host_state::HostState};
use abi::{
    block::BlockState,
    inventory, item, player, scoreboard, services as wit,
    text::TextComponent,
    types::{BlockPos, ChunkPos, Error, NamespacedKey, PluginError},
    world::{self, Weather},
};
use rustolia_plugin_api::{
    Uuid,
    services::{PluginError as ApiError, boss_progress, inventory_range, world_column},
    wire::{self, Request},
};

type Result<T = ()> = std::result::Result<T, PluginError>;

impl<B: ServerBackend> crate::lifecycle::Instance<B> {
    /// Access the typed host imports from the server side of this component store.
    pub fn services_mut(&mut self) -> &mut impl wit::Host {
        self.store.as_mut().unwrap().data_mut()
    }
}

impl From<ApiError> for PluginError {
    fn from(error: ApiError) -> Self {
        match error {
            ApiError::NotFound => Self::NotFound,
            ApiError::OutOfBounds => Self::OutOfBounds,
            ApiError::RegionNotOwned => Self::RegionNotOwned,
            ApiError::InvalidArgument(message) => Self::InvalidArgument(message),
            ApiError::PermissionDenied => Self::PermissionDenied,
            ApiError::Unavailable => Self::Unavailable,
            ApiError::Internal => Self::Internal,
        }
    }
}

impl From<Error> for ApiError {
    fn from(error: Error) -> Self {
        match error {
            Error::WrongRegion => Self::RegionNotOwned,
            Error::Retired => Self::NotFound,
            Error::Denied => Self::PermissionDenied,
            Error::Invalid(message) => Self::InvalidArgument(message),
            Error::Unavailable(_) => Self::Unavailable,
        }
    }
}

impl From<Error> for PluginError {
    fn from(error: Error) -> Self {
        ApiError::from(error).into()
    }
}

fn name(value: &str) -> Result {
    if value.is_empty() || value.len() > 256 {
        return Err(PluginError::InvalidArgument("invalid service name".into()));
    }
    Ok(())
}

fn inventory_slots(
    host: &mut impl inventory::Host,
    handle: u64,
    start: u32,
    count: u32,
) -> Result<Vec<Option<item::ItemStack>>> {
    let size = host.inspect(handle)?.size;
    inventory_range(size, start, count)?
        .map(|slot| Ok(host.get_slot(handle, slot)?))
        .collect()
}

fn show_title(
    host: &mut impl player::Host,
    id: Uuid,
    title: TextComponent,
    subtitle: TextComponent,
    times: Option<wit::TitleTimes>,
) -> Result {
    if let Some(times) = times {
        host.send_title_times(id, times.fade_in, times.stay, times.fade_out)?;
    }
    Ok(host.send_title(id, title, subtitle)?)
}

fn boss_names(color: wit::BossColor, overlay: wit::BossOverlay) -> (&'static str, &'static str) {
    use wit::{BossColor as Color, BossOverlay as Overlay};
    let color = match color {
        Color::Pink => "pink",
        Color::Blue => "blue",
        Color::Red => "red",
        Color::Green => "green",
        Color::Yellow => "yellow",
        Color::Purple => "purple",
        Color::White => "white",
    };
    let overlay = match overlay {
        Overlay::Progress => "progress",
        Overlay::Notched6 => "notched_6",
        Overlay::Notched10 => "notched_10",
        Overlay::Notched12 => "notched_12",
        Overlay::Notched20 => "notched_20",
    };
    (color, overlay)
}

fn score(
    snapshot: rustolia_plugin_api::scoreboard::BoardSnapshot,
    objective: &str,
    entry: &str,
) -> Result<Option<i32>> {
    if !snapshot.objectives.iter().any(|o| o.name == objective) {
        return Err(PluginError::NotFound);
    }
    Ok(snapshot
        .scores
        .into_iter()
        .find(|s| s.objective == objective && s.entry == entry)
        .map(|s| s.value))
}

impl<B: ServerBackend> wit::Host for HostState<B> {
    fn inventory_view(&mut self, handle: u64) -> Result<inventory::View> {
        Ok(inventory::Host::inspect(&mut self.backend, handle)?)
    }

    fn inventory_slots(
        &mut self,
        handle: u64,
        start: u32,
        count: u32,
    ) -> Result<Vec<Option<item::ItemStack>>> {
        inventory_slots(&mut self.backend, handle, start, count)
    }

    fn set_inventory_slot(
        &mut self,
        handle: u64,
        slot: u32,
        stack: Option<item::ItemStack>,
    ) -> Result {
        let size = inventory::Host::inspect(&mut self.backend, handle)?.size;
        inventory_range(size, slot, 1)?;
        Ok(self.backend.set_slot(handle, slot, stack)?)
    }

    fn open_menu(
        &mut self,
        player: Uuid,
        title: TextComponent,
        rows: u8,
        items: Vec<(u32, item::ItemStack)>,
    ) -> Result<u64> {
        if !(1..=6).contains(&rows) {
            return Err(PluginError::InvalidArgument("menu rows must be 1–6".into()));
        }
        for (slot, _) in &items {
            inventory_range(u32::from(rows) * 9, *slot, 1)?;
        }
        Ok(self.backend.open_menu(player, title, rows, items)?)
    }

    fn close_menu(&mut self, player: Uuid) -> Result {
        Ok(self.backend.close_menu(player)?)
    }

    fn show_title(
        &mut self,
        player: Uuid,
        title: TextComponent,
        subtitle: TextComponent,
        times: Option<wit::TitleTimes>,
    ) -> Result {
        show_title(&mut self.backend, player, title, subtitle, times)
    }

    fn clear_title(&mut self, player: Uuid) -> Result {
        Ok(self.backend.clear_title(player)?)
    }

    fn show_action_bar(&mut self, player: Uuid, message: TextComponent) -> Result {
        Ok(self.backend.send_action_bar(player, message)?)
    }

    fn update_boss_bar(
        &mut self,
        id: String,
        title: TextComponent,
        style: wit::BossStyle,
    ) -> Result {
        name(&id)?;
        boss_progress(style.progress)?;
        let (color, overlay) = boss_names(style.color, style.overlay);
        self.backend
            .update_boss_bar_style(id, title, style.progress, color, overlay, style.effects)
            .map_err(Into::into)
    }

    fn set_boss_bar_viewer(&mut self, id: String, player: Uuid, visible: bool) -> Result {
        name(&id)?;
        if visible {
            self.backend.show(id, player)?;
        } else {
            self.backend.hide(id, player)?;
        }
        Ok(())
    }

    fn remove_boss_bar(&mut self, id: String) -> Result {
        name(&id)?;
        Ok(abi::boss_bar::Host::remove(&mut self.backend, id)?)
    }

    fn set_objective(&mut self, board: String, objective: String, title: TextComponent) -> Result {
        Ok(self.backend.objective(board, objective, title)?)
    }

    fn set_display_slot(
        &mut self,
        board: String,
        objective: String,
        slot: wit::DisplaySlot,
    ) -> Result {
        let slot = match slot {
            wit::DisplaySlot::List => "list",
            wit::DisplaySlot::Sidebar => "sidebar",
            wit::DisplaySlot::BelowName => "below_name",
        };
        Ok(scoreboard::Host::set_display_slot(
            &mut self.backend,
            board,
            objective,
            slot.into(),
        )?)
    }

    fn set_score(&mut self, board: String, objective: String, entry: String, value: i32) -> Result {
        Ok(self.backend.set_score(board, objective, entry, value)?)
    }

    fn get_score(
        &mut self,
        board: String,
        objective: String,
        entry: String,
    ) -> Result<Option<i32>> {
        name(&board)?;
        name(&objective)?;
        name(&entry)?;
        let bytes = self
            .backend
            .extension(Request::Board(board))
            .map_err(|_| PluginError::Internal)?;
        let snapshot = wire::decode(&bytes).map_err(|_| PluginError::Internal)?;
        score(snapshot, &objective, &entry)
    }

    fn reset_score(&mut self, board: String, objective: String, entry: String) -> Result {
        Ok(self.backend.reset_score(board, objective, entry)?)
    }

    fn get_block(&mut self, id: Uuid, pos: BlockPos) -> Result<BlockState> {
        world_column(pos.x, pos.z)?;
        Ok(world::Host::get_block(&mut self.backend, id, pos)?)
    }

    fn set_block(&mut self, id: Uuid, state: BlockState, physics: bool) -> Result {
        world_column(state.pos.x, state.pos.z)?;
        Ok(world::Host::set_block(
            &mut self.backend,
            id,
            state,
            physics,
        )?)
    }

    fn get_time(&mut self, id: Uuid) -> Result<u64> {
        Ok(world::Host::info(&mut self.backend, id)?.time)
    }

    fn get_weather(&mut self, id: Uuid) -> Result<Weather> {
        Ok(world::Host::info(&mut self.backend, id)?.climate)
    }

    fn get_biome(&mut self, id: Uuid, pos: BlockPos) -> Result<NamespacedKey> {
        world_column(pos.x, pos.z)?;
        self.backend.biome_at(id, pos).map_err(Into::into)
    }

    fn locate_biome(
        &mut self,
        id: Uuid,
        pos: BlockPos,
        biome: NamespacedKey,
        radius: u32,
    ) -> Result<Option<BlockPos>> {
        world_column(pos.x, pos.z)?;
        let biome = rustolia_plugin_api::pdc::NamespacedKey::new(&biome.namespace, &biome.key)
            .map_err(PluginError::InvalidArgument)?;
        if radius > 256 {
            return Err(PluginError::OutOfBounds);
        }
        // The resident biome search requires an owned origin column.
        world::Host::get_highest_block_y(&mut self.backend, id, pos.x, pos.z)?;
        let bytes = self
            .backend
            .extension(Request::NearestBiome(id, pos.into(), biome, radius))
            .map_err(|_| PluginError::Internal)?;
        let result: Option<rustolia_plugin_api::world::BlockPos> =
            wire::decode(&bytes).map_err(|_| PluginError::Internal)?;
        Ok(result.map(Into::into))
    }

    fn is_chunk_loaded(&mut self, id: Uuid, pos: ChunkPos) -> Result<bool> {
        for coord in [pos.x, pos.z] {
            if !(-1_875_000..1_875_000).contains(&coord) {
                return Err(PluginError::OutOfBounds);
            }
        }
        self.backend.chunk_loaded(id, pos).map_err(Into::into)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use rustolia_plugin_api::scoreboard::{BoardSnapshot, Objective, Score};

    struct Inventory {
        reads: Vec<u32>,
    }

    impl inventory::Host for Inventory {
        fn inspect(&mut self, id: u64) -> std::result::Result<inventory::View, Error> {
            if id != 1 {
                return Err(Error::Retired);
            }
            Ok(inventory::View {
                id,
                title: vec![],
                size: 9,
                viewers: vec![],
            })
        }

        fn get_slot(
            &mut self,
            _: u64,
            slot: u32,
        ) -> std::result::Result<Option<item::ItemStack>, Error> {
            self.reads.push(slot);
            Ok(None)
        }

        fn set_slot(
            &mut self,
            _: u64,
            _: u32,
            _: Option<item::ItemStack>,
        ) -> std::result::Result<(), Error> {
            unreachable!()
        }

        fn open_menu(
            &mut self,
            _: Uuid,
            _: TextComponent,
            _: u8,
            _: Vec<(u32, item::ItemStack)>,
        ) -> std::result::Result<u64, Error> {
            unreachable!()
        }

        fn close_menu(&mut self, _: Uuid) -> std::result::Result<(), Error> {
            unreachable!()
        }
    }

    #[test]
    fn inventory_range_is_validated_before_reading() {
        let mut host = Inventory { reads: vec![] };
        assert!(matches!(
            inventory_slots(&mut host, 1, 8, 2),
            Err(PluginError::OutOfBounds)
        ));
        assert!(matches!(
            inventory_slots(&mut host, 2, 0, 1),
            Err(PluginError::NotFound)
        ));
        assert!(host.reads.is_empty());
        let stacks = inventory_slots(&mut host, 1, 7, 2).unwrap();
        assert_eq!(host.reads, [7, 8]);
        assert_eq!(stacks.len(), 2);
        assert!(stacks.iter().all(Option::is_none));
    }

    #[test]
    fn scoreboard_distinguishes_unknown_objectives_empty_entries_and_zero() {
        let snapshot = BoardSnapshot {
            objectives: vec![Objective {
                name: "kills".into(),
                criteria: "dummy".into(),
                title: rustolia_plugin_api::text::Component::default(),
            }],
            scores: vec![Score {
                objective: "kills".into(),
                entry: "guest".into(),
                value: 0,
            }],
            ..Default::default()
        };
        let wire = wire::encode(&snapshot).unwrap();
        assert_eq!(
            score(wire::decode(&wire).unwrap(), "kills", "guest").unwrap(),
            Some(0)
        );
        assert_eq!(
            score(wire::decode(&wire).unwrap(), "kills", "missing").unwrap(),
            None
        );
        assert!(matches!(
            score(snapshot, "deaths", "guest"),
            Err(PluginError::NotFound)
        ));
    }

    #[test]
    fn boss_styles_use_the_existing_protocol_names() {
        assert_eq!(
            boss_names(wit::BossColor::Red, wit::BossOverlay::Notched10),
            ("red", "notched_10")
        );
        assert_eq!(
            boss_names(wit::BossColor::White, wit::BossOverlay::Progress),
            ("white", "progress")
        );
        let flags = wit::BossFlags::DARKEN_SCREEN | wit::BossFlags::CREATE_WORLD_FOG;
        assert!(flags.contains(wit::BossFlags::DARKEN_SCREEN));
        assert!(!flags.contains(wit::BossFlags::PLAY_BOSS_MUSIC));
    }

    #[test]
    fn typed_host_failures_preserve_ownership_and_permissions() {
        assert!(matches!(
            PluginError::from(Error::WrongRegion),
            PluginError::RegionNotOwned
        ));
        assert!(matches!(
            PluginError::from(Error::Retired),
            PluginError::NotFound
        ));
        assert!(matches!(
            PluginError::from(Error::Denied),
            PluginError::PermissionDenied
        ));
        assert!(
            matches!(PluginError::from(Error::Invalid("bad argument".into())), PluginError::InvalidArgument(message) if message == "bad argument")
        );
        assert!(matches!(
            PluginError::from(Error::Unavailable("backend diagnostic".into())),
            PluginError::Unavailable
        ));
        assert!(matches!(
            PluginError::from(ApiError::Internal),
            PluginError::Internal
        ));
    }
}
