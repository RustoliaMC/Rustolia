// SPDX-License-Identifier: GPL-3.0-only
#![forbid(unsafe_code)]
use rustolia_plugin_api::{
    PluginContext, PluginMeta, Result, RustoliaPlugin,
    commands::CommandBuilder,
    events::{EventPriority, EventRegistry, PlayerJoinEvent},
    pdc::{NamespacedKey, PersistentDataContainer},
    permissions::PermissionDefault,
    register_plugin,
    scheduler::{GlobalRegionScheduler, RegionScheduler, TaskHandle},
    text::{Component, NamedTextColor},
    world::BlockPos,
};

#[derive(Default)]
pub struct HelloFolia {
    announcement: Option<TaskHandle>,
}

const TIP: &str = "<gray>Run <yellow>/hello</yellow> any time.</gray>";
const GREET_PERMISSION: &str = "hello_folia.greet";

fn greeting() -> Component {
    Component::text("Hello")
        .color(NamedTextColor::Gold)
        .bold()
        .not_italic()
        .append(
            Component::text(" from Folia!")
                .color(NamedTextColor::Aqua)
                .italic(),
        )
}

fn welcome(ctx: &PluginContext, event: &mut PlayerJoinEvent) -> Result {
    // Join is delivered on the player owner. Keep the PDC read/modify/write here.
    let player = &event.player;
    let key = NamespacedKey::new("hello_folia", "visits")?;
    let mut data: PersistentDataContainer = player.data(ctx, std::slice::from_ref(&key))?;
    let visits = data
        .get::<i64>(&key)
        .copied()
        .unwrap_or_default()
        .saturating_add(1);
    data.set(key, visits);
    player.update_data(ctx, data)?;
    player.send_message(
        ctx,
        greeting().append(Component::text(format!(" Visit #{visits}"))),
    )?;
    // Hosts may not support MiniMessage yet, so the tip is optional.
    if let Ok(tip) = Component::from_mini_message(ctx, TIP) {
        player.send_message(ctx, tip)?;
    }

    // Snapshot coordinates before scheduling. The player may move meanwhile.
    let at = player.location;
    let (x, z) = at.chunk();
    let pos = BlockPos {
        x: at.x.floor() as i32,
        y: (at.y.floor() as i32).saturating_sub(1),
        z: at.z.floor() as i32,
    };
    let region: RegionScheduler<'_> = ctx.region();
    let host = ctx.clone();
    region.run(at.world, x, z, move || {
        match host.world(at.world).get_block(pos) {
            Ok(block) => host
                .server()
                .info(&format!("Arrival block: {}", block.material.key)),
            Err(reason) => host.server().warn(&reason),
        }
    })?;
    Ok(())
}

impl RustoliaPlugin for HelloFolia {
    fn metadata(&self) -> PluginMeta {
        PluginMeta {
            name: "HelloFolia".into(),
            version: env!("CARGO_PKG_VERSION").into(),
            api_version: "0.1.0".into(),
            authors: vec!["Rustolia".into()],
            description: "Greets players and counts visits.".into(),
            folia_supported: true,
            ..PluginMeta::default()
        }
    }
    fn on_load(&mut self, ctx: &PluginContext) -> Result {
        ctx.server().info("Loading HelloFolia");
        // Declaring the node is best effort: older hosts treat it as unavailable.
        if let Err(reason) = ctx.register_permission(GREET_PERMISSION, PermissionDefault::Everyone)
        {
            ctx.server().warn(&reason);
        }
        Ok(())
    }
    fn on_enable(&mut self, ctx: &PluginContext) -> Result {
        let host = ctx.clone();
        ctx.register_command(
            CommandBuilder::literal("hello")
                .executes(move |cmd| cmd.reply(&host, greeting()).is_ok()),
        )?;
        let mut events = EventRegistry::default();
        let host = ctx.clone();
        events.listen(
            EventPriority::Normal,
            true,
            move |event: &mut PlayerJoinEvent| {
                if let Err(reason) = welcome(&host, event) {
                    host.server().warn(&reason)
                }
            },
        );
        ctx.register_events(events)?;
        let global: GlobalRegionScheduler<'_> = ctx.global();
        let host = ctx.clone();
        self.announcement = Some(global.run(move || host.server().broadcast(greeting()))?);
        Ok(())
    }
    fn on_disable(&mut self, ctx: &PluginContext) {
        if let Some(handle) = self.announcement.take() {
            handle.cancel();
        }
        ctx.server().info("HelloFolia disabled");
    }
}
register_plugin!(HelloFolia);

#[cfg(test)]
mod tests;
