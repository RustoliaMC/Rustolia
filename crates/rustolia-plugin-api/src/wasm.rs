// SPDX-License-Identifier: GPL-3.0-only
//! Synchronous component adapter. A store serializes calls to its guest.
//! Never retain a registry borrow across a user callback or a host import.
use crate::{commands::*, events::*, player::Player, scheduler::*, *};
use std::{cell::RefCell, collections::BTreeMap, marker::PhantomData};
pub mod wit {
    wit_bindgen::generate!({
        path: "../../wit/rustolia-plugin",
        world: "plugin",
        pub_export_macro: true,
    });
}
use wit::rustolia::plugin as abi;
mod convert;
use crate::wasm_tasks::{allocate, remove_task, teleport};
use convert::*;

#[derive(Default)]
struct Registry {
    plugin: Option<Box<dyn RustoliaPlugin>>,
    listeners: BTreeMap<u64, Listener>,
    commands: BTreeMap<u64, CommandBuilder>,
}
thread_local! {
    static STATE: RefCell<Registry> = RefCell::default();
}

fn error(err: abi::types::Error) -> String {
    format!("{err:?}")
}
fn wit_key(key: &pdc::NamespacedKey) -> abi::types::NamespacedKey {
    key.clone().into()
}
fn wit_states(states: &[world::BlockState]) -> Vec<abi::block::BlockState> {
    states.iter().cloned().map(Into::into).collect()
}
/// Resolve a target to the opaque container handle used by `abi::pdc`.
fn container(target: &pdc::PdcTarget) -> Result<u64> {
    match target {
        pdc::PdcTarget::Player(id) | pdc::PdcTarget::Entity(id) => {
            abi::entity::inspect(*id).map(|e| e.pdc).map_err(error)
        }
        pdc::PdcTarget::Container(id) => Ok(*id),
        pdc::PdcTarget::Chunk(..) => unavailable("chunk persistent data"),
    }
}
struct Bridge;
impl HostBridge for Bridge {
    fn schedule(&self, request: Schedule, task: Task, retired: Option<Task>) -> Result<TaskHandle> {
        use abi::{
            async_scheduler as pool, entity_scheduler as entity, global_region_scheduler as global,
            region_scheduler as region,
        };
        let id = allocate();
        // Retiring an entity also releases its execution handler when the
        // caller supplied no retirement callback.
        let retired = match request.owner {
            Owner::Entity(_) => Some(retired.unwrap_or_else(|| Arc::new(|| {}))),
            _ => retired,
        };
        let retire = retired.map(|callback| {
            let other = allocate();
            wasm_tasks::insert(other, callback, Some(id));
            other
        });
        wasm_tasks::insert(id, task, retire);
        let Schedule {
            owner,
            delay,
            period,
        } = request;
        type Cancel = fn(u64) -> bool;
        let (scheduled, cancel): (_, Cancel) = match owner {
            Owner::Global => (
                match period {
                    Some(p) => global::run_at_fixed_rate(id, delay, p),
                    None if delay == 0 => global::run(id),
                    None => global::run_delayed(id, delay),
                },
                global::cancel,
            ),
            Owner::Region(w, x, z) => (
                match period {
                    Some(p) => region::run_at_fixed_rate(w, x, z, id, delay, p),
                    None if delay == 0 => region::run(w, x, z, id),
                    None => region::run_delayed(w, x, z, id, delay),
                },
                region::cancel,
            ),
            Owner::Entity(e) => (
                match period {
                    Some(p) => entity::run_at_fixed_rate(e, id, retire, delay, p),
                    None if delay == 0 => entity::run(e, id, retire),
                    None => entity::run_delayed(e, id, retire, delay),
                },
                entity::cancel,
            ),
            Owner::Async => (
                match period {
                    Some(p) => pool::run_at_fixed_rate_ms(id, delay, p),
                    None if delay == 0 => pool::run_now(id),
                    None => pool::run_delayed_ms(id, delay),
                },
                pool::cancel,
            ),
        };
        let handle = scheduled.inspect_err(|_| remove_task(id)).map_err(error)?;
        Ok(TaskHandle::new(handle, move || {
            if cancel(handle) {
                remove_task(id);
                true
            } else {
                false
            }
        }))
    }
    fn register_command(&self, builder: CommandBuilder) -> Result {
        let id = allocate();
        let nodes: Vec<_> = builder.nodes().iter().map(node).collect();
        abi::command::register(&nodes, id).map_err(error)?;
        STATE.with_borrow_mut(|r| r.commands.insert(id, builder));
        Ok(())
    }
    fn register_events(&self, events: EventRegistry) -> Result {
        let kinds = events
            .0
            .iter()
            .map(|listener| event_kind(listener.kind))
            .collect::<Result<Vec<_>>>()?;
        for (listener, kind) in events.0.into_iter().zip(kinds) {
            let id = allocate();
            abi::events::listen(
                kind,
                listener.priority.into(),
                listener.ignore_cancelled,
                id,
            )
            .map_err(error)?;
            STATE.with_borrow_mut(|r| r.listeners.insert(id, listener));
        }
        Ok(())
    }
    fn broadcast(&self, message: Component) {
        abi::server::broadcast(&spans(message))
    }
    fn send_message(&self, player: Uuid, message: Component) -> Result {
        abi::player::send_message(player, &spans(message)).map_err(error)
    }
    fn log_trace(&self, message: &str) {
        abi::logging::trace(message, &abi::logging::Fields::new())
    }
    fn log_debug(&self, message: &str) {
        abi::logging::debug(message, &abi::logging::Fields::new())
    }
    fn log_warn(&self, message: &str) {
        abi::logging::warn(message, &abi::logging::Fields::new())
    }
    fn log_error(&self, message: &str) {
        abi::logging::error(message, &abi::logging::Fields::new())
    }
    fn log(&self, message: &str) {
        abi::logging::info(message, &abi::logging::Fields::new())
    }
    fn has_permission(&self, player: Uuid, node: &str) -> bool {
        abi::permissions::has_permission(player, node)
    }
    fn get_block(&self, world: Uuid, pos: world::BlockPos) -> Result<world::BlockState> {
        abi::world::get_block(world, pos.into())
            .map(Into::into)
            .map_err(error)
    }
    fn set_block(&self, world: Uuid, state: world::BlockState, physics: bool) -> Result {
        abi::world::set_block(world, &state.into(), physics).map_err(error)
    }
    fn player_data(&self, player: Uuid, key: &pdc::NamespacedKey) -> Result<Option<pdc::Value>> {
        let id = abi::entity::inspect(player).map_err(error)?.pdc;
        abi::pdc::get(id, &key.clone().into())
            .map(|v| v.map(Into::into))
            .map_err(error)
    }
    fn set_player_data(&self, player: Uuid, key: &pdc::NamespacedKey, value: pdc::Value) -> Result {
        let id = abi::entity::inspect(player).map_err(error)?.pdc;
        abi::pdc::set(id, &key.clone().into(), &value.into()).map_err(error)
    }
    fn pdc_get(
        &self,
        target: &pdc::PdcTarget,
        key: &pdc::NamespacedKey,
    ) -> Result<Option<pdc::Value>> {
        abi::pdc::get(container(target)?, &wit_key(key))
            .map(|v| v.map(Into::into))
            .map_err(error)
    }
    fn pdc_set(
        &self,
        target: &pdc::PdcTarget,
        key: &pdc::NamespacedKey,
        value: pdc::Value,
    ) -> Result {
        abi::pdc::set(container(target)?, &wit_key(key), &value.into()).map_err(error)
    }
    fn pdc_has(&self, target: &pdc::PdcTarget, key: &pdc::NamespacedKey) -> Result<bool> {
        abi::pdc::has(container(target)?, &wit_key(key)).map_err(error)
    }
    fn pdc_remove(&self, target: &pdc::PdcTarget, key: &pdc::NamespacedKey) -> Result {
        abi::pdc::remove(container(target)?, &wit_key(key)).map_err(error)
    }
    fn pdc_keys(&self, target: &pdc::PdcTarget) -> Result<Vec<pdc::NamespacedKey>> {
        abi::pdc::keys(container(target)?)
            .map(|keys| keys.into_iter().map(Into::into).collect())
            .map_err(error)
    }

    // Server
    fn server_name(&self) -> Result<String> {
        Ok(abi::server::name())
    }
    fn server_version(&self) -> Result<String> {
        Ok(abi::server::version())
    }
    fn minecraft_version(&self) -> Result<String> {
        Ok(abi::server::minecraft_version())
    }
    fn online_players(&self) -> Result<Vec<Uuid>> {
        Ok(abi::server::online_players())
    }
    fn worlds(&self) -> Result<Vec<Uuid>> {
        Ok(abi::server::worlds())
    }
    fn dispatch_command(&self, command: &str) -> Result<bool> {
        abi::server::dispatch_command(command).map_err(error)
    }
    fn data_folder(&self) -> Result<String> {
        Ok(abi::server::data_folder())
    }
    fn plugin_list(&self) -> Result<Vec<PluginMeta>> {
        Ok(abi::server::plugin_list()
            .into_iter()
            .map(Into::into)
            .collect())
    }

    // Text
    fn from_mini_message(&self, input: &str) -> Result<Component> {
        abi::text::from_mini_message(input)
            .map(Into::into)
            .map_err(error)
    }
    fn to_mini_message(&self, value: &Component) -> Result<String> {
        Ok(abi::text::to_mini_message(&spans(value.clone())))
    }
    fn from_json(&self, input: &str) -> Result<Component> {
        abi::text::from_json(input).map(Into::into).map_err(error)
    }
    fn to_json(&self, value: &Component) -> Result<String> {
        Ok(abi::text::to_json(&spans(value.clone())))
    }

    // Permissions
    fn is_op(&self, player: Uuid) -> Result<bool> {
        Ok(abi::permissions::is_op(player))
    }
    fn register_permission(&self, node: &str, default: permissions::PermissionDefault) -> Result {
        abi::permissions::register(node, default.into()).map_err(error)
    }

    // Player
    fn inspect_player(&self, player: Uuid) -> Result<player::PlayerSnapshot> {
        abi::player::inspect(player).map(Into::into).map_err(error)
    }
    fn send_action_bar(&self, player: Uuid, message: Component) -> Result {
        abi::player::send_action_bar(player, &spans(message)).map_err(error)
    }
    fn send_title(&self, player: Uuid, title: Component, subtitle: Component) -> Result {
        abi::player::send_title(player, &spans(title), &spans(subtitle)).map_err(error)
    }
    fn send_title_times(&self, player: Uuid, fade_in: u32, stay: u32, fade_out: u32) -> Result {
        abi::player::send_title_times(player, fade_in, stay, fade_out).map_err(error)
    }
    fn clear_title(&self, player: Uuid) -> Result {
        abi::player::clear_title(player).map_err(error)
    }
    fn kick_player(&self, player: Uuid, reason: Component) -> Result {
        abi::player::kick(player, &spans(reason)).map_err(error)
    }
    fn perform_command(&self, player: Uuid, command: &str) -> Result<bool> {
        abi::player::perform_command(player, command).map_err(error)
    }
    fn teleport_player_async(
        &self,
        player: Uuid,
        target: world::Location,
        on_complete: Option<Task>,
    ) -> Result {
        teleport(on_complete, |id| {
            abi::player::teleport_async(player, target.into(), id).map_err(error)
        })
    }
    fn play_player_sound(
        &self,
        player: Uuid,
        sound: &pdc::NamespacedKey,
        volume: f32,
        pitch: f32,
    ) -> Result {
        abi::player::play_sound(player, &wit_key(sound), volume, pitch).map_err(error)
    }
    fn play_player_sound_in(
        &self,
        player: Uuid,
        sound: &pdc::NamespacedKey,
        category: &str,
        volume: f32,
        pitch: f32,
    ) -> Result {
        abi::player::play_sound_in(player, &wit_key(sound), category, volume, pitch).map_err(error)
    }
    fn stop_player_sound(
        &self,
        player: Uuid,
        sound: Option<&pdc::NamespacedKey>,
        category: Option<&str>,
    ) -> Result {
        let sound = sound.map(wit_key);
        abi::player::stop_sound(player, sound.as_ref(), category).map_err(error)
    }
    fn set_game_mode(&self, player: Uuid, mode: player::GameMode) -> Result {
        abi::player::set_game_mode(player, mode.into()).map_err(error)
    }
    fn set_health(&self, player: Uuid, health: f32) -> Result {
        abi::player::set_health(player, health).map_err(error)
    }
    fn set_food(&self, player: Uuid, food: u32, saturation: f32) -> Result {
        abi::player::set_food(player, food, saturation).map_err(error)
    }
    fn set_exp(&self, player: Uuid, level: u32, progress: f32, total: u32) -> Result {
        abi::player::set_exp(player, level, progress, total).map_err(error)
    }
    fn add_potion_effect(&self, player: Uuid, effect: &player::PotionEffect) -> Result {
        abi::player::add_potion_effect(player, &effect.clone().into()).map_err(error)
    }
    fn remove_potion_effect(&self, player: Uuid, kind: &pdc::NamespacedKey) -> Result {
        abi::player::remove_potion_effect(player, &wit_key(kind)).map_err(error)
    }
    fn clear_potion_effects(&self, player: Uuid) -> Result {
        abi::player::clear_potion_effects(player).map_err(error)
    }
    fn set_allow_flight(&self, player: Uuid, allow: bool) -> Result {
        abi::player::set_allow_flight(player, allow).map_err(error)
    }
    fn set_flying(&self, player: Uuid, flying: bool) -> Result {
        abi::player::set_flying(player, flying).map_err(error)
    }
    fn hide_player(&self, viewer: Uuid, target: Uuid) -> Result {
        abi::player::hide_player(viewer, target).map_err(error)
    }
    fn show_player(&self, viewer: Uuid, target: Uuid) -> Result {
        abi::player::show_player(viewer, target).map_err(error)
    }
    fn get_item_cooldown(&self, player: Uuid, item: &pdc::NamespacedKey) -> Result<u32> {
        abi::player::get_item_cooldown(player, &wit_key(item)).map_err(error)
    }
    fn set_item_cooldown(&self, player: Uuid, item: &pdc::NamespacedKey, ticks: u32) -> Result {
        abi::player::set_item_cooldown(player, &wit_key(item), ticks).map_err(error)
    }
    fn set_compass_target(&self, player: Uuid, world: Uuid, pos: world::BlockPos) -> Result {
        abi::player::set_compass_target(player, world, pos.into()).map_err(error)
    }
    fn kill_player(&self, player: Uuid, source: &str) -> Result {
        abi::player::kill(player, source).map_err(error)
    }
    fn set_listed(&self, viewer: Uuid, target: Uuid, listed: bool) -> Result {
        abi::player::set_listed(viewer, target, listed).map_err(error)
    }
    fn damage_player(&self, player: Uuid, amount: f32, source: &str) -> Result {
        abi::player::damage(player, amount, source).map_err(error)
    }
    fn send_block_change(&self, player: Uuid, state: &world::BlockState) -> Result {
        abi::player::send_block_change(player, &state.clone().into()).map_err(error)
    }
    fn send_multi_block_change(&self, player: Uuid, states: &[world::BlockState]) -> Result {
        abi::player::send_multi_block_change(player, &wit_states(states)).map_err(error)
    }

    // Inventory and menus
    fn inspect_inventory(&self, inventory: u64) -> Result<inventory::InventoryView> {
        abi::inventory::inspect(inventory)
            .map(Into::into)
            .map_err(error)
    }
    fn get_slot(&self, inventory: u64, slot: u32) -> Result<Option<inventory::ItemStack>> {
        abi::inventory::get_slot(inventory, slot)
            .map(|item| item.map(Into::into))
            .map_err(error)
    }
    fn set_slot(&self, inventory: u64, slot: u32, stack: Option<&inventory::ItemStack>) -> Result {
        let stack: Option<abi::item::ItemStack> = stack.cloned().map(Into::into);
        abi::inventory::set_slot(inventory, slot, stack.as_ref()).map_err(error)
    }
    fn open_menu(
        &self,
        player: Uuid,
        title: Component,
        rows: u8,
        items: &[(u32, inventory::ItemStack)],
    ) -> Result<u64> {
        let items: Vec<(u32, abi::item::ItemStack)> = items
            .iter()
            .cloned()
            .map(|(slot, stack)| (slot, stack.into()))
            .collect();
        abi::inventory::open_menu(player, &spans(title), rows, &items).map_err(error)
    }
    fn close_menu(&self, player: Uuid) -> Result {
        abi::inventory::close_menu(player).map_err(error)
    }

    // World
    fn world_info(&self, world: Uuid) -> Result<world::WorldInfo> {
        abi::world::info(world).map(Into::into).map_err(error)
    }
    fn set_blocks(&self, world: Uuid, states: &[world::BlockState], physics: bool) -> Result<u32> {
        abi::world::set_blocks(world, &wit_states(states), physics).map_err(error)
    }
    fn get_highest_block_y(&self, world: Uuid, x: i32, z: i32) -> Result<i32> {
        abi::world::get_highest_block_y(world, x, z).map_err(error)
    }
    fn spawn_entity(
        &self,
        world: Uuid,
        pos: world::Vector3,
        kind: &pdc::NamespacedKey,
    ) -> Result<Uuid> {
        abi::world::spawn_entity(world, pos.into(), &wit_key(kind)).map_err(error)
    }
    fn drop_item(
        &self,
        world: Uuid,
        pos: world::Vector3,
        stack: &inventory::ItemStack,
    ) -> Result<Uuid> {
        abi::world::drop_item(world, pos.into(), &stack.clone().into()).map_err(error)
    }
    fn play_world_sound(
        &self,
        world: Uuid,
        pos: world::Vector3,
        sound: &pdc::NamespacedKey,
        volume: f32,
        pitch: f32,
    ) -> Result {
        abi::world::play_sound(world, pos.into(), &wit_key(sound), volume, pitch).map_err(error)
    }
    fn spawn_particle_styled(
        &self,
        world: Uuid,
        pos: Vector3,
        kind: &NamespacedKey,
        count: u32,
        options: &ParticleOptions,
    ) -> Result {
        abi::world::spawn_particle_styled(
            world,
            pos.into(),
            &wit_key(kind),
            count,
            &options.clone().into(),
        )
        .map_err(error)
    }
    fn spawn_particle(
        &self,
        world: Uuid,
        pos: world::Vector3,
        kind: &pdc::NamespacedKey,
        count: u32,
    ) -> Result {
        abi::world::spawn_particle(world, pos.into(), &wit_key(kind), count).map_err(error)
    }

    // Entity
    fn inspect_entity(&self, entity: Uuid) -> Result<entity::EntitySnapshot> {
        abi::entity::inspect(entity).map(Into::into).map_err(error)
    }
    fn set_entity_velocity(&self, entity: Uuid, velocity: world::Vector3) -> Result {
        abi::entity::set_velocity(entity, velocity.into()).map_err(error)
    }
    fn set_entity_custom_name(&self, entity: Uuid, name: Option<Component>) -> Result {
        let name: Option<Vec<abi::text::Span>> = name.map(spans);
        abi::entity::set_custom_name(entity, name.as_deref()).map_err(error)
    }
    fn teleport_entity_async(
        &self,
        entity: Uuid,
        target: world::Location,
        on_complete: Option<Task>,
    ) -> Result {
        teleport(on_complete, |id| {
            abi::entity::teleport_async(entity, target.into(), id).map_err(error)
        })
    }
    fn remove_entity(&self, entity: Uuid) -> Result {
        abi::entity::remove(entity).map_err(error)
    }

    // Boss bars
    fn update_boss_bar(&self, id: &str, title: Component, progress: f32, color: &str) -> Result {
        abi::boss_bar::update(id, &spans(title), progress, color).map_err(error)
    }
    fn update_boss_bar_styled(
        &self,
        id: &str,
        title: Component,
        progress: f32,
        color: &str,
        overlay: &str,
    ) -> Result {
        abi::boss_bar::update_styled(id, &spans(title), progress, color, overlay).map_err(error)
    }
    fn show_boss_bar(&self, id: &str, player: Uuid) -> Result {
        abi::boss_bar::show(id, player).map_err(error)
    }
    fn hide_boss_bar(&self, id: &str, player: Uuid) -> Result {
        abi::boss_bar::hide(id, player).map_err(error)
    }
    fn remove_boss_bar(&self, id: &str) -> Result {
        abi::boss_bar::remove(id).map_err(error)
    }

    // Scoreboards
    fn assign_scoreboard(&self, player: Uuid, board: &str) -> Result {
        abi::scoreboard::assign(player, board).map_err(error)
    }
    fn set_scoreboard_objective(&self, board: &str, name: &str, title: Component) -> Result {
        abi::scoreboard::objective(board, name, &spans(title)).map_err(error)
    }
    fn set_scoreboard_display_slot(&self, board: &str, objective: &str, slot: &str) -> Result {
        abi::scoreboard::set_display_slot(board, objective, slot).map_err(error)
    }
    fn set_score(&self, board: &str, objective: &str, entry: &str, score: i32) -> Result {
        abi::scoreboard::set_score(board, objective, entry, score).map_err(error)
    }
    fn reset_score(&self, board: &str, objective: &str, entry: &str) -> Result {
        abi::scoreboard::reset_score(board, objective, entry).map_err(error)
    }
    fn clear_objective(&self, board: &str, objective: &str) -> Result {
        abi::scoreboard::clear_objective(board, objective).map_err(error)
    }
    fn set_scoreboard_team(&self, board: &str, name: &str, members: &[String]) -> Result {
        abi::scoreboard::team(board, name, members).map_err(error)
    }
    fn configure_scoreboard_team(
        &self,
        board: &str,
        name: &str,
        options: &scoreboard::TeamOptions,
        members: &[String],
    ) -> Result {
        abi::scoreboard::configure_team(board, name, &options.clone().into(), members)
            .map_err(error)
    }
    fn remove_scoreboard(&self, board: &str) -> Result {
        abi::scoreboard::remove(board).map_err(error)
    }
}

pub struct Adapter<P>(PhantomData<P>);
impl<P: RustoliaPlugin + Default + 'static> Adapter<P> {
    fn with_plugin<T>(f: impl FnOnce(&mut dyn RustoliaPlugin, &PluginContext) -> T) -> T {
        let mut plugin = STATE
            .with_borrow_mut(|r| r.plugin.take())
            .unwrap_or_else(|| Box::new(P::default()));
        let result = f(plugin.as_mut(), &PluginContext(Arc::new(Bridge)));
        STATE.with_borrow_mut(|r| r.plugin = Some(plugin));
        result
    }
}
impl<P: RustoliaPlugin + Default + 'static> wit::Guest for Adapter<P> {
    fn metadata() -> abi::types::PluginMeta {
        Self::with_plugin(|p, _| p.metadata().into())
    }
    fn on_load() -> Result {
        Self::with_plugin(|p, c| p.on_load(c))
    }
    fn on_enable() -> Result {
        Self::with_plugin(|p, c| p.on_enable(c))?;
        wasm_tasks::begin_runtime();
        Ok(())
    }
    fn on_disable() {
        Self::with_plugin(|p, c| p.on_disable(c));
        STATE.with_borrow_mut(|r| *r = Registry::default());
        wasm_tasks::clear();
    }
    fn handle_task(handler: u64, finished: bool) {
        wasm_tasks::handle_task(handler, finished)
    }
    fn handle_command(handler: u64, input: abi::command::Invocation) -> bool {
        STATE
            .with_borrow(|r| r.commands.get(&handler).cloned())
            .is_some_and(|c| c.execute(&input.into()))
    }
    fn handle_tab_complete(handler: u64, input: abi::command::Invocation) -> Vec<String> {
        STATE
            .with_borrow(|r| r.commands.get(&handler).cloned())
            .map(|c| c.complete(&input.into()))
            .unwrap_or_default()
    }
    fn handle_event(handler: u64, input: abi::events::Event) -> abi::events::Event {
        let mut event: Event = input.clone().into();
        if let Some(listener) = STATE.with_borrow(|r| r.listeners.get(&handler).cloned()) {
            listener.invoke(&mut event)
        }
        event.try_into().unwrap_or(input)
    }
}
#[macro_export]
macro_rules! register_plugin {
    ($plugin:ty) => {
        type RustoliaGuest = $crate::wasm::Adapter<$plugin>;
        $crate::wasm::wit::export!(RustoliaGuest with_types_in $crate::wasm::wit);
    };
}
