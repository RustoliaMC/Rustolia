// SPDX-License-Identifier: GPL-3.0-only
use super::*;
use crate::play::{BlockClick, BlockUse, ControlReply, PlayerControl};
use abi::types::BlockPos;

pub(super) fn install(
    settings: &mut PlaySettings,
    manager: &Arc<OnceLock<Arc<WasmPluginManager>>>,
) {
    let plugins = manager.clone();
    let prior = settings.chat_events.take();
    settings.chat_events = Some(Arc::new(move |id, message| {
        let Some(plugins) = plugins.get() else {
            return prior
                .as_ref()
                .map_or_else(Vec::new, |prior| prior(id, message));
        };
        plugins.chat(id, message, prior.as_deref())
    }));

    let plugins = manager.clone();
    let prior = settings.controls.take();
    settings.controls = Some(Arc::new(move |id, action| {
        // Retain the input required by the component before handing the
        // original action to the installed provider.
        let input = match &action {
            PlayerControl::Command(command) => ControlEvent::Command(command.clone()),
            PlayerControl::Damage { amount, .. } => ControlEvent::Damage(*amount),
            PlayerControl::Move { from, to } => ControlEvent::Move(*from, *to),
            PlayerControl::Death(_) => ControlEvent::Death,
            _ => ControlEvent::Other,
        };
        let mut reply = prior
            .as_ref()
            .map(|prior| prior(id, action))
            .unwrap_or_default();
        if let Some(plugins) = plugins.get() {
            plugins.control(id, input, &mut reply);
        }
        reply
    }));

    let plugins = manager.clone();
    let prior = settings.block_events.take();
    settings.block_events = Some(Arc::new(move |event| {
        let allowed = plugins
            .get()
            .is_none_or(|plugins| plugins.block_event(&event));
        allowed && prior.as_ref().is_none_or(|prior| prior(event))
    }));

    // The specialized break handler replaces the general block hook at
    // its call site. Keep its rewards and veto semantics.
    if let Some(prior) = settings.break_events.take() {
        let plugins = manager.clone();
        settings.break_events = Some(Arc::new(move |event, rewards| {
            if plugins
                .get()
                .is_none_or(|plugins| plugins.block_event(&event))
            {
                prior(event, rewards)
            } else {
                None
            }
        }));
    }

    let plugins = manager.clone();
    let prior = settings.block_multi_place_events.take();
    settings.block_multi_place_events = Some(Arc::new(move |event| {
        let allowed = plugins.get().is_none_or(|plugins| {
            event.blocks.first().is_none_or(|(pos, _, state)| {
                plugins.block_change(&event.owner, event.uuid, *pos, state, true)
            })
        });
        allowed && prior.as_ref().is_none_or(|prior| prior(event))
    }));

    let plugins = manager.clone();
    let prior = settings.block_interact_events.take();
    settings.block_interact_events = Some(Arc::new(move |event| {
        if plugins
            .get()
            .is_some_and(|plugins| plugins.interaction_cancelled(&event))
        {
            BlockUse::DENY
        } else {
            prior.as_ref().map(|prior| prior(event)).unwrap_or_default()
        }
    }));
}

enum ControlEvent {
    Other,
    Command(String),
    Damage(f32),
    Move(crate::play::PlayerLocation, crate::play::PlayerLocation),
    Death,
}

pub(super) fn valid_command(body: &str) -> bool {
    !body.trim().is_empty()
        && body.encode_utf16().count() <= 256
        && !body.contains(['\r', '\n', '\0'])
}

fn apply_command(player: Uuid, result: Event, reply: &mut ControlReply) {
    let Payload::PlayerCommandPreprocess((actor, command)) = result.data else {
        return;
    };
    if result.cancelled {
        reply.cancelled = true;
    } else if actor == player && command.strip_prefix('/').is_some_and(valid_command) {
        reply.command = Some(command);
    }
}

type ChatCallback = dyn Fn(i32, &str) -> Vec<(i32, String)> + Send + Sync;

impl WasmPluginManager {
    fn gameplay(&self, kind: EventKind, payload: Payload) -> Event {
        self.dispatch_event(kind, payload, None, true)
    }

    fn chat(&self, id: i32, message: &str, prior: Option<&ChatCallback>) -> Vec<(i32, String)> {
        let Some(player) = self.live.players.plugin_player_uuid(id).map(uuid) else {
            return Vec::new();
        };
        let event = self.gameplay(
            EventKind::PlayerChat,
            Payload::PlayerChat((player, plain(message.into()))),
        );
        if event.cancelled {
            return Vec::new();
        }
        let message = match event.data {
            Payload::PlayerChat((actor, content)) if actor == player => {
                let edited = text(content);
                if edited.len() > 8192 || edited.contains(['\r', '\n', '\0']) {
                    return Vec::new();
                }
                edited
            }
            _ => message.into(),
        };
        if let Some(prior) = prior {
            return prior(id, &message);
        }
        let players = (self.live.snapshots)();
        let Some(sender) = players.iter().find(|player| player.id == id) else {
            return Vec::new();
        };
        let rendered = format!("<{}> {message}", sender.name);
        players
            .into_iter()
            .map(|player| (player.id, rendered.clone()))
            .collect()
    }

    fn control(&self, id: i32, input: ControlEvent, reply: &mut ControlReply) {
        if matches!(input, ControlEvent::Other) || reply.cancelled {
            return;
        }
        let Some(player) = self.live.players.plugin_player_uuid(id).map(uuid) else {
            return;
        };
        match input {
            ControlEvent::Other => {}
            ControlEvent::Command(original) => {
                let input = reply.command.as_ref().unwrap_or(&original).clone();
                let event = self.gameplay(
                    EventKind::PlayerCommandPreprocess,
                    Payload::PlayerCommandPreprocess((player, input.clone())),
                );
                if event.cancelled
                    || matches!(&event.data, Payload::PlayerCommandPreprocess((_, command)) if *command != input)
                {
                    apply_command(player, event, reply);
                }
            }
            ControlEvent::Damage(amount) => {
                let damage = match reply.life.as_ref() {
                    Some(crate::play::LifeChange::Damage { base, .. }) => *base,
                    _ => amount,
                };
                reply.cancelled = self
                    .gameplay(
                        EventKind::EntityDamage,
                        Payload::EntityDamage((player, damage)),
                    )
                    .cancelled;
            }
            ControlEvent::Move(from, to) => {
                if let Some(dimension) = self.live.players.dimension(id)
                    && let Some(world) = self
                        .live
                        .worlds
                        .iter()
                        .find(|world| world.access.dimension() == dimension)
                {
                    let world = LiveServer::world_id(&world.access);
                    let from = live_imports::location(world, from);
                    let to = live_imports::location(world, reply.destination.unwrap_or(to));
                    reply.cancelled = self
                        .gameplay(
                            EventKind::PlayerMove,
                            Payload::PlayerMove((player, from, to)),
                        )
                        .cancelled;
                }
            }
            ControlEvent::Death => {
                reply.cancelled = self
                    .gameplay(EventKind::EntityDeath, Payload::EntityDeath(player))
                    .cancelled;
            }
        }
    }

    fn event_world(&self, owner: &Arc<crate::scheduler::TickWorld>) -> Option<Uuid> {
        self.live
            .worlds
            .iter()
            .find(|world| Arc::ptr_eq(owner, &world.access.scheduler()))
            .map(|world| LiveServer::world_id(&world.access))
    }

    fn block_event(&self, event: &crate::play::BlockEvent) -> bool {
        let place = event.place.is_some();
        let state = if place { &event.new } else { &event.old };
        self.block_change(&event.owner, event.uuid, event.pos, state, place)
    }

    fn block_change(
        &self,
        owner: &Arc<crate::scheduler::TickWorld>,
        player: [u8; 16],
        pos: [i32; 3],
        state: &crate::chunk::BlockState,
        place: bool,
    ) -> bool {
        let Some(world) = self.event_world(owner) else {
            return true;
        };
        let state = live_imports::block_state(pos, state);
        let player = uuid(player);
        let (kind, payload) = if place {
            (
                EventKind::BlockPlace,
                Payload::BlockPlace((player, world, state)),
            )
        } else {
            (
                EventKind::BlockBreak,
                Payload::BlockBreak((player, world, state)),
            )
        };
        !self.gameplay(kind, payload).cancelled
    }

    fn interaction_cancelled(&self, event: &crate::play::BlockInteractEvent) -> bool {
        let Some(world) = self.event_world(&event.owner) else {
            return false;
        };
        let [x, y, z] = event.click.pos;
        let action = if event.click.face == BlockClick::AIR_FACE {
            "right-click-air"
        } else {
            "right-click-block"
        };
        self.gameplay(
            EventKind::PlayerInteract,
            Payload::PlayerInteract(abi::events::Interaction {
                player: uuid(event.uuid),
                world,
                pos: BlockPos { x, y, z },
                action: action.into(),
            }),
        )
        .cancelled
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn command_event_cancels_or_applies_a_valid_rewrite_for_the_same_player() {
        let player = (1, 2);
        let mut reply = ControlReply::default();
        let output = |actor, command: &str, cancelled| Event {
            data: Payload::PlayerCommandPreprocess((actor, command.into())),
            cancelled,
        };
        apply_command(player, output(player, "/help", false), &mut reply);
        assert_eq!(reply.command.as_deref(), Some("/help"));
        for (actor, input) in [((1, 3), "/stop"), (player, "stop"), (player, "/help\nstop")] {
            apply_command(player, output(actor, input, false), &mut reply);
            assert_eq!(reply.command.as_deref(), Some("/help"));
        }
        apply_command(player, output(player, "/help", true), &mut reply);
        assert!(reply.cancelled);
    }
}
