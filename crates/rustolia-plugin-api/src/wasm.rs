// SPDX-License-Identifier: GPL-3.0-only
//! Synchronous component adapter. A store serializes calls to its guest.
//! Never retain a registry borrow across a user callback or a host import.
use crate::{commands::*, events::*, scheduler::*, *};
use std::{cell::RefCell, collections::BTreeMap, marker::PhantomData};
pub mod wit {
    wit_bindgen::generate!({
        path: "../../wit/rustolia-plugin",
        world: "plugin",
        pub_export_macro: true,
    });
}
use crate as api;
use wire::Request;
use wit::rustolia::plugin as abi;
pub mod extension {
    wit_bindgen::generate!({
        inline: "package rustolia:extensions;
        world extended {
            import subscribe-extended: func(subscription: list<u8>, handler: u64) -> result<_, string>;
            import rustolia-call: func(request: list<u8>) -> result<list<u8>, string>;
            export handle-extended-event: func(handler: u64, payload: list<u8>) -> result<list<u8>, string>;
        }",
        world: "extended",
        pub_export_macro: true,
    });
}

fn request<T: wire::Wire>(req: Request) -> Result<T> {
    wire::decode(&extension::rustolia_call(&wire::encode(&req)?)?)
}

mod convert;
use crate::wasm_tasks::{allocate, remove_task, teleport};
use convert::*;

#[derive(Default)]
struct Registry {
    plugin: Option<Box<dyn RustoliaPlugin>>,
    listeners: BTreeMap<u64, Listener>,
    world_unloads: BTreeMap<u64, region::WorldUnloadCallback>,
    commands: BTreeMap<u64, CommandBuilder>,
    subjects: BTreeMap<Uuid, Arc<std::sync::Mutex<permissions::PermissibleBase>>>,
    defaults: BTreeMap<String, PermissionDefault>,
    services: Arc<ServicesManager>,
}
thread_local! {
    static STATE: RefCell<Registry> = RefCell::default();
}

fn error(err: abi::types::Error) -> String {
    format!("{err:?}")
}
impl From<abi::types::PluginError> for services::PluginError {
    fn from(error: abi::types::PluginError) -> Self {
        use abi::types::PluginError as WitError;
        match error {
            WitError::NotFound => Self::NotFound,
            WitError::OutOfBounds => Self::OutOfBounds,
            WitError::RegionNotOwned => Self::RegionNotOwned,
            WitError::InvalidArgument(message) => Self::InvalidArgument(message),
            WitError::PermissionDenied => Self::PermissionDenied,
            WitError::Unavailable => Self::Unavailable,
            WitError::Internal => Self::Internal,
        }
    }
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
        pdc::PdcTarget::Chunk(world, x, z) => abi::pdc::chunk(*world, *x, *z).map_err(error),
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
        Ok(TaskHandle::for_owner(handle, owner, move || {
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
        for listener in events.0 {
            let id = allocate();
            if let Ok(kind) = event_kind(listener.kind) {
                abi::events::listen(
                    kind,
                    listener.priority.into(),
                    listener.ignore_cancelled,
                    id,
                )
                .map_err(error)?;
            } else {
                let sub = (
                    listener.kind,
                    (listener.priority, listener.ignore_cancelled),
                );
                extension::subscribe_extended(&wire::encode(&sub)?, id)?;
            }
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
        use permissions::Permissible;
        if let Some(subject) = STATE.with_borrow(|r| r.subjects.get(&player).cloned()) {
            let op = self.is_op(player).unwrap_or(false);
            let Ok(mut subject) = subject.try_lock() else {
                return false;
            };
            subject.set_op(op);
            if subject.is_permission_set(node) {
                return subject.has_permission(node);
            }
        }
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
    fn bukkit_version(&self) -> Result<String> {
        Ok(format!("{}-R0.1-SNAPSHOT", self.minecraft_version()?))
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
            .map(component)
            .map_err(error)
    }
    fn to_mini_message(&self, value: &Component) -> Result<String> {
        Ok(abi::text::to_mini_message(&spans(value.clone())))
    }
    fn from_json(&self, input: &str) -> Result<Component> {
        abi::text::from_json(input).map(component).map_err(error)
    }
    fn to_json(&self, value: &Component) -> Result<String> {
        Ok(abi::text::to_json(&spans(value.clone())))
    }

    // Permissions
    fn is_op(&self, player: Uuid) -> Result<bool> {
        Ok(abi::permissions::is_op(player))
    }
    fn register_permission(&self, node: &str, default: permissions::PermissionDefault) -> Result {
        abi::permissions::register(node, default.into()).map_err(error)?;
        STATE.with_borrow_mut(|r| {
            r.defaults.insert(node.into(), default);
            for subject in r.subjects.values() {
                if let Ok(mut s) = subject.try_lock() {
                    s.register(permissions::Permission::new(node, default));
                }
            }
        });
        Ok(())
    }
    // A typed Rust value cannot cross the component boundary. Keep these
    // services in the guest instance and release them on disable/reset.
    fn services_manager(&self) -> Result<Arc<ServicesManager>> {
        Ok(STATE.with_borrow(|r| r.services.clone()))
    }
    fn player_permissions(
        &self,
        p: Uuid,
    ) -> Result<Arc<std::sync::Mutex<permissions::PermissibleBase>>> {
        let op = self.is_op(p)?;
        let online = self.online_players()?;
        if !online.contains(&p) {
            return Err("player retired".into());
        }
        Ok(STATE.with_borrow_mut(|r| {
            r.subjects.retain(|id, _| online.contains(id));
            r.subjects
                .entry(p)
                .or_insert_with(|| {
                    let mut base = permissions::PermissibleBase::new(op);
                    for (key, &default) in &r.defaults {
                        base.register(permissions::Permission::new(key, default));
                    }
                    Arc::new(std::sync::Mutex::new(base))
                })
                .clone()
        }))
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

    fn reload_data(&self) -> Result {
        request(Request::ReloadData)
    }

    fn update_resources(&self) -> Result {
        request(Request::UpdateResources)
    }

    fn save_players(&self) -> Result {
        request(Request::SavePlayers)
    }

    fn datapack_manager(&self) -> Result<DatapackManager> {
        request(Request::DatapackManager)
    }

    fn set_default_gamemode(&self, mode: GameMode) -> Result {
        request(Request::SetDefaultGameMode(mode))
    }

    fn set_idle_timeout(&self, minutes: u32) -> Result {
        request(Request::SetIdleTimeout(minutes))
    }

    fn spigot_config(&self) -> Result<ServerConfig> {
        request(Request::SpigotConfig)
    }

    fn paper_config(&self) -> Result<ServerConfig> {
        request(Request::PaperConfig)
    }

    fn bukkit_config(&self) -> Result<ServerConfig> {
        request(Request::BukkitConfig)
    }

    fn global_tps(&self) -> Result<[f64; 5]> {
        request(Request::GlobalTps)
    }

    fn step_ticks(&self, ticks: u32) -> Result<bool> {
        request(Request::StepTicks(ticks))
    }

    fn open_merchant(&self, player: Uuid, merchant: Uuid, force: bool) -> Result<Option<u64>> {
        request(Request::OpenMerchant(player, merchant, force))
    }

    fn set_sneaking(&self, player: Uuid, sneaking: bool) -> Result {
        request(Request::SetSneaking(player, sneaking))
    }

    fn set_sprinting(&self, player: Uuid, sprinting: bool) -> Result {
        request(Request::SetSprinting(player, sprinting))
    }

    fn reset_cooldown(&self, player: Uuid) -> Result {
        request(Request::ResetCooldown(player))
    }

    fn reset_flying_ticks(&self, player: Uuid) -> Result {
        request(Request::ResetFlyingTicks(player))
    }

    fn set_player_profile(&self, player: Uuid, profile: PlayerProfile) -> Result {
        request(Request::SetPlayerProfile(player, profile))
    }

    fn save_data(&self, player: Uuid) -> Result {
        request(Request::SavePlayer(player))
    }

    fn attack_cooldown(&self, player: Uuid) -> Result<f32> {
        request(Request::AttackCooldown(player))
    }

    fn can_critical_attack(&self, player: Uuid, target: Uuid) -> Result<bool> {
        request(Request::CanCriticalAttack(player, target))
    }

    fn item_on_cursor(&self, player: Uuid) -> Result<Option<ItemStack>> {
        request(Request::ItemOnCursor(player))
    }

    fn set_item_on_cursor(&self, player: Uuid, stack: Option<ItemStack>) -> Result {
        request(Request::SetItemOnCursor(player, stack))
    }

    fn set_arrows_stuck(&self, player: Uuid, count: i32) -> Result {
        request(Request::SetArrowsStuck(player, count))
    }

    fn set_hardcore(&self, world: Uuid, hardcore: bool) -> Result {
        request(Request::SetHardcore(world, hardcore))
    }

    fn refresh_chunk(&self, world: Uuid, cx: i32, cz: i32) -> Result<bool> {
        request(Request::RefreshChunk(world, cx, cz))
    }

    fn spawn_arrow(
        &self,
        world: Uuid,
        pos: Vector3,
        direction: Vector3,
        speed: f32,
        spread: f32,
    ) -> Result<Uuid> {
        request(Request::SpawnArrow(world, pos, direction, speed, spread))
    }

    fn spawn_falling_block(&self, world: Uuid, pos: Vector3, block: &BlockState) -> Result<Uuid> {
        request(Request::SpawnFallingBlock(world, pos, block.clone()))
    }

    fn generate_tree(&self, world: Uuid, pos: BlockPos, kind: &NamespacedKey) -> Result<bool> {
        request(Request::GenerateTree(world, pos, kind.clone()))
    }

    fn propagate_save_all(&self, world: Uuid, cx: i32, cz: i32, flush: bool) -> Result {
        request(Request::PropagateSaveAll(world, cx, cz, flush))
    }

    fn save_world(&self, world: Uuid) -> Result {
        request(Request::SaveWorld(world))
    }

    fn open_workstation(
        &self,
        player: Uuid,
        kind: Workstation,
        at: Option<Location>,
        force: bool,
    ) -> Result<Option<u64>> {
        request(Request::OpenWorkstation(player, kind, at, force))
    }

    fn unload_world_async(
        &self,
        world: Uuid,
        save: bool,
        callback: region::WorldUnloadCallback,
    ) -> Result {
        let handler = allocate();
        STATE.with_borrow_mut(|state| state.world_unloads.insert(handler, callback));
        let result = request(Request::UnloadWorldAsync(world, save, handler));
        if result.is_err() {
            STATE.with_borrow_mut(|state| state.world_unloads.remove(&handler));
        }
        result
    }

    fn run_shutdown_at(&self, world: Uuid, cx: i32, cz: i32, task: Task) -> Result {
        request::<()>(Request::EnterShutdownRegion(world, cx, cz))?;
        task();
        request(Request::LeaveShutdownRegion)
    }

    fn set_keep_spawn_in_memory(&self, w: Uuid, keep: bool) -> Result {
        request(Request::KeepSpawn(w, keep))
    }
    fn unload_chunk_request(&self, w: Uuid, x: i32, z: i32) -> Result<bool> {
        request(Request::Unload(w, x, z))
    }
    fn get_map(&self, id: i32) -> Result<Option<MapView>> {
        request(Request::Map(id))
    }
    fn create_map(&self, w: Uuid) -> Result<MapView> {
        request(Request::CreateMap(w))
    }
    fn send_map(&self, p: Uuid, id: i32) -> Result {
        request(Request::SendMap(p, id))
    }
    fn default_gamemode(&self) -> Result<GameMode> {
        request(Request::DefaultGameMode)
    }
    fn idle_timeout(&self) -> Result<u32> {
        request(Request::IdleTimeout)
    }
    fn motd(&self) -> Result<Component> {
        request(Request::Motd(None))
    }
    fn set_motd(&self, message: Component) -> Result {
        request(Request::Motd(Some(message)))
    }
    fn resource_pack(&self) -> Result<Option<ResourcePack>> {
        request(Request::Pack)
    }
    fn recipes(&self) -> Result<Vec<Recipe>> {
        request(Request::Recipes(None))
    }
    fn recipes_for(&self, key: &NamespacedKey) -> Result<Vec<Recipe>> {
        request(Request::Recipes(Some(key.clone())))
    }
    fn add_recipe(&self, r: Recipe) -> Result<bool> {
        request(Request::AddRecipe(r))
    }
    fn has_recipe(&self, key: &NamespacedKey) -> Result<bool> {
        request(Request::HasRecipe(key.clone()))
    }
    fn remove_recipe(&self, key: &NamespacedKey) -> Result<bool> {
        request(Request::RemoveRecipe(key.clone()))
    }
    fn clear_recipes(&self) -> Result {
        request(Request::ClearRecipes(false))
    }
    fn reset_recipes(&self) -> Result {
        request(Request::ClearRecipes(true))
    }
    fn update_commands(&self, p: Uuid) -> Result {
        request(Request::Commands(p))
    }
    fn is_blocking(&self, p: Uuid) -> Result<bool> {
        request(Request::Blocking(p))
    }
    fn open_book(&self, p: Uuid, book: &ItemStack) -> Result {
        request(Request::Book(p, book.clone()))
    }
    fn locate_nearest_poi(
        &self,
        w: Uuid,
        origin: BlockPos,
        key: &NamespacedKey,
        r: u32,
    ) -> Result<Option<BlockPos>> {
        request(Request::Poi(w, origin, key.clone(), r))
    }
    fn locate_nearest_structure(
        &self,
        w: Uuid,
        origin: BlockPos,
        key: &NamespacedKey,
        r: u32,
        u: bool,
    ) -> Result<Option<BlockPos>> {
        request(Request::Structure(w, origin, key.clone(), r, u))
    }
    fn locate_nearest_raid(&self, w: Uuid, origin: BlockPos, r: u32) -> Result<Option<BlockPos>> {
        request(Request::Raid(w, origin, r))
    }
    fn locate_nearest_biome(
        &self,
        w: Uuid,
        pos: BlockPos,
        kind: &NamespacedKey,
        r: u32,
    ) -> Result<Option<BlockPos>> {
        request(Request::NearestBiome(w, pos, kind.clone(), r))
    }
    fn find_lightning_rod(&self, w: Uuid, pos: BlockPos) -> Result<Option<BlockPos>> {
        request(Request::LightningRod(w, pos))
    }
    fn find_lightning_target(&self, w: Uuid, pos: BlockPos) -> Result<Option<BlockPos>> {
        request(Request::LightningTarget(w, pos))
    }
    fn is_chunk_in_use(&self, w: Uuid, x: i32, z: i32) -> Result<bool> {
        request(Request::ChunkInUse(w, x, z))
    }
    fn is_chunk_loaded(&self, world: Uuid, cx: i32, cz: i32) -> Result<bool> {
        abi::services::is_chunk_loaded(world, abi::types::ChunkPos { x: cx, z: cz })
            .map_err(|error| services::PluginError::from(error).to_string())
    }
    fn is_chunk_generated(&self, world: Uuid, cx: i32, cz: i32) -> Result<bool> {
        request(Request::ChunkGenerated(world, cx, cz))
    }
    fn is_slime_chunk(&self, world: Uuid, cx: i32, cz: i32) -> Result<bool> {
        Ok(world::is_slime_chunk(self.world_info(world)?.seed, cx, cz))
    }
    fn is_owned_by_current_region(&self, world: Uuid, cx: i32, cz: i32) -> Result<bool> {
        self.is_owned_by_current_region_area(world, cx, cz, 0)
    }
    fn is_owned_by_current_region_area(
        &self,
        world: Uuid,
        cx: i32,
        cz: i32,
        radius: u32,
    ) -> Result<bool> {
        request(Request::OwnsRegion(world, cx, cz, radius))
    }
    fn is_owned_by_current_entity_region(&self, entity: Uuid) -> Result<bool> {
        request(Request::OwnsEntity(entity))
    }
    fn is_global_tick_thread(&self) -> Result<bool> {
        request(Request::OwnsGlobal)
    }
    fn current_tick(&self) -> Result<u64> {
        request(Request::CurrentTick)
    }
    fn tick_rate(&self) -> Result<f32> {
        request(Request::TickRate(None))
    }
    fn set_tick_rate(&self, rate: f32) -> Result {
        request(Request::TickRate(Some(rate)))
    }
    fn is_frozen(&self) -> Result<bool> {
        request(Request::TickFrozen(None))
    }
    fn set_frozen(&self, frozen: bool) -> Result {
        request(Request::TickFrozen(Some(frozen)))
    }
    fn sprint_ticks(&self, ticks: u32) -> Result<bool> {
        request(Request::TickSprint(ticks))
    }
    fn regionizer_config(&self, world: Uuid) -> Result<RegionizerConfig> {
        request(Request::RegionizerConfig(world))
    }
    fn region_at(&self, world: Uuid, cx: i32, cz: i32) -> Result<Option<RegionTickSnapshot>> {
        request(Request::RegionAt(world, cx, cz))
    }
    fn region_tps(&self, world: Uuid, cx: i32, cz: i32) -> Result<Option<[f64; 5]>> {
        Ok(self.region_at(world, cx, cz)?.map(|region| region.tps))
    }
    fn region_mspt(&self, world: Uuid, cx: i32, cz: i32) -> Result<Option<[f64; 5]>> {
        Ok(self.region_at(world, cx, cz)?.map(|region| region.mspt))
    }
    fn all_regions(&self, world: Uuid) -> Result<Vec<RegionTickSnapshot>> {
        request(Request::AllRegions(world))
    }
    fn chunk_region(&self, world: Uuid, region: u64) -> Result<Option<ChunkRegion>> {
        request(Request::ChunkRegion(world, region))
    }
    fn chunk_count(&self, world: Uuid) -> Result<usize> {
        request(Request::ChunkCount(world))
    }
    fn entity_count(&self, world: Uuid) -> Result<usize> {
        request(Request::EntityCount(world))
    }
    fn entity_state(&self, entity: Uuid) -> Result<EntityState> {
        request(Request::EntityState(entity))
    }
    fn set_living_entity_health(&self, entity: Uuid, health: f32) -> Result {
        request(Request::LivingHealth(entity, health))
    }
    fn create_world(&self, name: &str) -> Result<Uuid> {
        request(Request::WorldByName(name.into()))
    }
    fn set_spawn_flags(&self, w: Uuid, m: bool, a: bool) -> Result {
        request(Request::SpawnFlags(w, m, a))
    }
    fn spawn_limit(&self, w: Uuid, c: SpawnCategory) -> Result<i32> {
        request(Request::SpawnLimit(w, c, None))
    }
    fn set_spawn_limit(&self, w: Uuid, c: SpawnCategory, v: i32) -> Result {
        request(Request::SpawnLimit(w, c, Some(v)))
    }
    fn ticks_per_spawn(&self, w: Uuid, c: SpawnCategory) -> Result<i32> {
        request(Request::SpawnInterval(w, c, None))
    }
    fn set_ticks_per_spawn(&self, w: Uuid, c: SpawnCategory, v: i32) -> Result {
        request(Request::SpawnInterval(w, c, Some(v)))
    }
    fn world_border_set_warning_time(&self, w: Uuid, v: i32) -> Result {
        request(Request::BorderWarning(w, v))
    }
    fn set_allow_monster_spawning(&self, w: Uuid, v: bool) -> Result {
        request(Request::SpawnMonsters(w, v))
    }
    fn spawn_radius(&self) -> Result<u32> {
        request(Request::SpawnRadius(None))
    }
    fn set_spawn_radius(&self, v: u32) -> Result {
        request(Request::SpawnRadius(Some(v)))
    }
    fn swing_hand(&self, p: Uuid, hand: EquipmentSlot) -> Result {
        request(Request::Swing(p, hand))
    }
    fn health_scale(&self, p: Uuid) -> Result<f64> {
        request(Request::Scale(p, None))
    }
    fn set_health_scale(&self, p: Uuid, v: f64) -> Result {
        request(Request::Scale(p, Some(v)))
    }
    fn is_health_scaled(&self, p: Uuid) -> Result<bool> {
        request(Request::Scaled(p, None))
    }
    fn set_health_scaled(&self, p: Uuid, v: bool) -> Result {
        request(Request::Scaled(p, Some(v)))
    }
    fn is_sleeping_ignored(&self, p: Uuid) -> Result<bool> {
        request(Request::IgnoreSleep(p, None))
    }
    fn set_sleeping_ignored(&self, p: Uuid, v: bool) -> Result {
        request(Request::IgnoreSleep(p, Some(v)))
    }
    fn flying_fall_damage(&self, p: Uuid) -> Result<bool> {
        request(Request::FlyingDamage(p, None))
    }
    fn set_flying_fall_damage(&self, p: Uuid, v: bool) -> Result {
        request(Request::FlyingDamage(p, Some(v)))
    }
    fn has_seen_win_screen(&self, p: Uuid) -> Result<bool> {
        request(Request::SeenWin(p, None))
    }
    fn set_has_seen_win_screen(&self, p: Uuid, v: bool) -> Result {
        request(Request::SeenWin(p, Some(v)))
    }
    fn starvation_rate(&self, p: Uuid) -> Result<i32> {
        request(Request::Starvation(p, None))
    }
    fn set_starvation_rate(&self, p: Uuid, v: i32) -> Result {
        request(Request::Starvation(p, Some(v)))
    }
    fn last_death_location(&self, p: Uuid) -> Result<Option<Location>> {
        request(Request::DeathLocation(p, None))
    }
    fn set_last_death_location(&self, p: Uuid, v: Option<Location>) -> Result {
        request(Request::DeathLocation(p, Some(v)))
    }
    fn open_sign(&self, p: Uuid, pos: BlockPos, front: bool) -> Result {
        request(Request::OpenSign(p, pos, front))
    }
    fn idle_duration(&self, p: Uuid) -> Result<std::time::Duration> {
        request(Request::Idle(p, false)).map(std::time::Duration::from_millis)
    }
    fn reset_idle_duration(&self, p: Uuid) -> Result {
        request(Request::Idle(p, true))
    }
    fn bed_location(&self, p: Uuid) -> Result<Option<Location>> {
        request(Request::Bed(p))
    }
    fn sent_chunks(&self, p: Uuid) -> Result<Vec<(i32, i32)>> {
        request(Request::SentChunks(p))
    }
    fn send_health_update(&self, p: Uuid) -> Result {
        request(Request::Health(p))
    }
    fn send_op_level(&self, p: Uuid, level: u8) -> Result {
        request(Request::OpLevel(p, level))
    }
    fn play_hurt_animation(&self, p: Uuid, yaw: f32) -> Result {
        request(Request::Hurt(p, yaw))
    }
    fn look_at(&self, p: Uuid, v: Vector3) -> Result {
        request(Request::Look(p, v))
    }
    fn open_virtual_sign(&self, p: Uuid, pos: BlockPos, front: bool) -> Result {
        request(Request::Sign(p, pos, front))
    }
    fn arrows_stuck(&self, p: Uuid) -> Result<i32> {
        request(Request::Arrows(p))
    }
    fn is_deeply_sleeping(&self, p: Uuid) -> Result<bool> {
        request(Request::DeepSleep(p))
    }
    fn show_win_screen(&self, p: Uuid) -> Result {
        request(Request::WinScreen(p))
    }
    fn plugin_channel(&self, c: &str, i: bool, r: bool) -> Result {
        request(Request::Channel(c.into(), i, r))
    }
    fn send_plugin_message(&self, p: Uuid, c: &str, d: &[u8]) -> Result {
        request(Request::Message(p, c.into(), d.to_vec()))
    }
    fn scheduler_metrics(&self) -> Result<SchedulerMetrics> {
        request(Request::Metrics)
    }
    fn scoreboard_snapshot(&self, b: &str) -> Result<scoreboard::BoardSnapshot> {
        request(Request::Board(b.into()))
    }
    fn register_scoreboard_objective(&self, b: &str, o: &scoreboard::Objective) -> Result {
        request(Request::Objective(b.into(), o.clone()))
    }
    fn register_scoreboard_team(&self, b: &str, t: &str) -> Result {
        request(Request::Team(b.into(), t.into()))
    }
    fn clear_scoreboard_slot(&self, b: &str, s: &str) -> Result {
        request(Request::ClearSlot(b.into(), s.into()))
    }
    fn reset_scoreboard_scores(&self, b: &str, e: &str) -> Result {
        request(Request::ResetScores(b.into(), e.into()))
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
impl<P> extension::Guest for Adapter<P> {
    fn handle_extended_event(id: u64, payload: Vec<u8>) -> Result<Vec<u8>> {
        if let Some(callback) = STATE.with_borrow_mut(|state| state.world_unloads.remove(&id)) {
            callback(wire::decode(&payload)?);
            return wire::encode(&());
        }
        let mut event: Event = wire::decode(&payload)?;
        let listener = STATE
            .with_borrow(|r| r.listeners.get(&id).cloned())
            .ok_or("unknown event listener")?;
        listener.invoke(&mut event);
        wire::encode(&event)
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
        $crate::wasm::extension::export!(RustoliaGuest with_types_in $crate::wasm::extension);
        $crate::wasm::wit::export!(RustoliaGuest with_types_in $crate::wasm::wit);
    };
}
