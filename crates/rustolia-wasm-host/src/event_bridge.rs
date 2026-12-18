// SPDX-License-Identifier: GPL-3.0-only
//! Merge registrations across stores in registration order before dispatch.
use crate::{
    ServerBackend,
    abi::events::{Event, EventPriority},
    lifecycle::Instance,
};
use wasmtime::{Result, ensure};

#[derive(Clone, Debug)]
pub struct Subscription<T> {
    pub target: T,
    pub priority: EventPriority,
    pub ignore_cancelled: bool,
    pub handler: u64,
}
pub fn order<T>(listeners: &mut [Subscription<T>]) {
    listeners.sort_by_key(|l| match l.priority {
        EventPriority::Lowest => 0,
        EventPriority::Low => 1,
        EventPriority::Normal => 2,
        EventPriority::High => 3,
        EventPriority::Highest => 4,
        EventPriority::Monitor => 5,
    })
}
impl<B: ServerBackend> Instance<B> {
    /// The backend must additionally validate identity and game-specific fields
    /// before applying the final event to live state.
    pub fn event<T>(&mut self, listener: &Subscription<T>, input: &mut Event) -> Result<()> {
        dispatch(listener, input, |input| {
            self.dispatch(|g, s| g.call_handle_event(s, listener.handler, input))
        })
    }
}

fn dispatch<T>(
    listener: &Subscription<T>,
    input: &mut Event,
    call: impl FnOnce(&Event) -> Result<Event>,
) -> Result<()> {
    if listener.ignore_cancelled && input.cancelled {
        return Ok(());
    }
    let edited = call(input)?;
    if !matches!(listener.priority, EventPriority::Monitor) {
        ensure!(
            std::mem::discriminant(&input.data) == std::mem::discriminant(&edited.data),
            "guest changed event type"
        );
        *input = edited;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::abi::{events::Payload, types::BlockPos};

    #[test]
    fn gameplay_veto_skips_filtered_listeners_and_survives_monitor_edits() -> Result<()> {
        let mut input = Event {
            data: Payload::PlayerInteract(crate::abi::events::Interaction {
                player: (1, 2),
                world: (0, 1),
                pos: BlockPos { x: -1, y: 65, z: 0 },
                action: "right-click-block".into(),
                hand: "main-hand".into(),
                face: "up".into(),
                sneaking: false,
                item: None,
            }),
            cancelled: false,
        };
        let mut listener = Subscription {
            target: (),
            priority: EventPriority::Low,
            ignore_cancelled: false,
            handler: 0,
        };
        dispatch(&listener, &mut input, |input| {
            let mut output = input.clone();
            output.cancelled = true;
            Ok(output)
        })?;
        listener.ignore_cancelled = true;
        dispatch(&listener, &mut input, |_| {
            panic!("cancelled event reached listener")
        })?;
        listener.ignore_cancelled = false;
        listener.priority = EventPriority::Monitor;
        dispatch(&listener, &mut input, |input| {
            let mut output = input.clone();
            output.cancelled = false;
            Ok(output)
        })?;
        assert!(input.cancelled);
        assert!(matches!(input.data, Payload::PlayerInteract(_)));
        Ok(())
    }

    fn stack() -> crate::abi::item::ItemStack {
        crate::abi::item::ItemStack {
            material: crate::abi::types::NamespacedKey {
                namespace: "minecraft".into(),
                key: "stick".into(),
            },
            count: 1,
            display_name: Some(vec![crate::abi::text::Span {
                value: crate::abi::text::Content::Plain("Stick".into()),
                color: None,
                style: crate::abi::text::Decorations::BOLD,
                unset: crate::abi::text::Decorations::ITALIC,
                click: None,
                hover: None,
            }]),
            damage: None,
            unbreakable: false,
            dye_color: None,
            potion_type: None,
            potion_color: None,
            potion_effects: vec![],
            hide_flags: vec![],
            lore: vec![],
            custom_model_data: None,
            enchantments: vec![],
            pdc: vec![],
        }
    }

    fn position() -> crate::abi::types::Location {
        crate::abi::types::Location {
            world: (0, 1),
            position: crate::abi::types::Vector3 {
                x: 1.0,
                y: 64.0,
                z: -1.0,
            },
            yaw: 0.0,
            pitch: 0.0,
        }
    }

    fn explode() -> crate::abi::events::ExplodeData {
        crate::abi::events::ExplodeData {
            source: None,
            world: (0, 1),
            at: position(),
            blocks: vec![BlockPos { x: 1, y: 64, z: -1 }],
            yield_: 0.5,
        }
    }

    #[test]
    fn new_event_kinds_keep_their_payload_through_dispatch() -> Result<()> {
        use crate::abi::events::*;
        let player = (1, 2);
        let payloads = vec![
            Payload::PlayerInteractEntity(EntityInteraction {
                player,
                entity: (3, 4),
                entity_kind: crate::abi::types::NamespacedKey {
                    namespace: "minecraft".into(),
                    key: "cow".into(),
                },
                hand: "main-hand".into(),
                sneaking: false,
            }),
            Payload::PlayerRespawn(RespawnData {
                player,
                destination: position(),
                is_bed: true,
                is_anchor: false,
            }),
            Payload::PlayerDropItem(ItemDropData {
                player,
                stack: stack(),
            }),
            Payload::PlayerSwapHandItems(SwapHandsData {
                player,
                main_hand: Some(stack()),
                off_hand: None,
            }),
            Payload::PlayerItemHeld(ItemHeldData {
                player,
                previous_slot: 0,
                new_slot: 4,
            }),
            Payload::PlayerToggleSneak(ToggleSneakData {
                player,
                sneaking: true,
            }),
            Payload::FoodLevelChange(FoodLevelData {
                player,
                food: 10,
                saturation: 2.0,
            }),
            Payload::InventoryClick(InventoryClickData {
                player,
                inventory: 7,
                slot: 3,
                click: "left".into(),
                shift: false,
                clicked: Some(stack()),
                cursor: None,
            }),
            Payload::InventoryOpen(InventoryViewData {
                player,
                inventory: 7,
                title: vec![],
            }),
            Payload::EntityExplode(explode()),
            Payload::BlockExplode(explode()),
            Payload::BlockPistonExtend(PistonData {
                world: (0, 1),
                pos: BlockPos { x: 0, y: 70, z: 0 },
                direction: "north".into(),
                blocks: vec![],
            }),
        ];
        let listener = Subscription {
            target: (),
            priority: EventPriority::Normal,
            ignore_cancelled: false,
            handler: 0,
        };
        for data in payloads {
            let mut input = Event {
                data,
                cancelled: false,
            };
            let kind = std::mem::discriminant(&input.data);
            dispatch(&listener, &mut input, |input| {
                let mut output = input.clone();
                output.cancelled = true;
                Ok(output)
            })?;
            assert!(input.cancelled);
            assert_eq!(kind, std::mem::discriminant(&input.data));
        }
        Ok(())
    }

    #[test]
    fn guest_cannot_change_event_kind() {
        use crate::abi::events::*;
        let listener = Subscription {
            target: (),
            priority: EventPriority::High,
            ignore_cancelled: false,
            handler: 0,
        };
        let mut input = Event {
            data: Payload::PlayerToggleSneak(ToggleSneakData {
                player: (1, 2),
                sneaking: true,
            }),
            cancelled: false,
        };
        let result = dispatch(&listener, &mut input, |_| {
            Ok(Event {
                data: Payload::BlockExplode(explode()),
                cancelled: false,
            })
        });
        assert!(result.is_err());
        assert!(matches!(input.data, Payload::PlayerToggleSneak(_)));
    }
}
