//! The block supplies location and validity. The menu owns a visible
//! prefix of one player's EnderItems, unrelated to the world save.
use super::*;
use crate::menu::EnderRows;

#[derive(Clone, Copy)]
pub(super) struct Screen {
    pub pos: [i32; 3],
    pub revision: u64,
}

pub(super) fn exists(session: &Session<'_>, [x, y, z]: [i32; 3]) -> bool {
    session
        .view
        .chunk(ChunkPos::new(x >> 4, z >> 4))
        .is_some_and(|chunk| {
            chunk.ender_chest(x, y, z).is_ok()
                && (!(session.world.copied() && !session.world.in_place_java())
                    || chunk.accepts_copied_ender([x, y, z], session.registry))
        })
}

fn rows(session: &Session<'_>) -> io::Result<Option<EnderRows>> {
    let config = session.containers;
    if config.ender_chest_six_rows
        && config.ender_chest_permission_rows
        && let Some(provider) = session.permissions.cloned()
    {
        let config = config.clone();
        let id = session.slot.id;
        session.slot.require_location(session.view.center)?;
        return session.slot.on_owner(&session.world.live, move || {
            EnderRows::try_resolve(&config, |key| provider(id, key))
        });
    }
    Ok(Some(EnderRows::resolve(config, |_| false)))
}

impl Player {
    pub(in crate::play::game) fn open_ender_chest(
        &mut self,
        session: &mut Session<'_>,
        pos: [i32; 3],
    ) -> io::Result<bool> {
        let [x, y, z] = pos;
        if !self.in_reach(pos)
            || !exists(session, pos)
            || (!session.world.supports_chests()
                && (!(session.world.copied() && !session.world.in_place_java())
                    || session
                        .world
                        .storage_snapshot(&session.view, pos)?
                        .is_none()))
        {
            return Ok(false);
        }
        if session.view.block([x, y + 1, z]).is_some_and(|state| {
            session
                .registry
                .chunk_metadata(&state)
                .is_none_or(|m| m.redstone_conductor)
        }) {
            return Ok(true); // a blocked lid still consumes the use
        }
        let Some(rows) = rows(session)? else {
            return Ok(true);
        };
        self.open_ender_rows(session, pos, rows)
    }

    fn open_ender_rows(
        &mut self,
        session: &mut Session<'_>,
        pos: [i32; 3],
        rows: EnderRows,
    ) -> io::Result<bool> {
        let id = self.menus.next_id;
        let Some(slots) = self.ender.preview(rows, session.registry) else {
            return Ok(true);
        };
        let candidate = Menu::chest(id, rows.visible, slots)?;
        let packet = candidate.open_ender_packet(session.registry)?;
        if !self.stage_native_menu(
            session,
            id,
            pos,
            "Ender Chest",
            Some((&candidate, "ENDER_CHEST")),
        )? {
            return Ok(true);
        }
        let opened = (|| {
            if self.abilities.mode != GameMode::Spectator {
                let Some(viewer) = session.world.open_ender_lid(
                    &session.view,
                    pos,
                    session.slot.id,
                    self.abilities.mode != GameMode::Creative,
                )?
                else {
                    return Ok(false);
                };
                self.menus.lid = Some(viewer);
                session.flush_effects(true)?;
            }
            let Some(snapshot) = self.ender.open(rows, pos, session.registry) else {
                return Ok(false);
            };
            self.menus.active = Menu::chest(id, rows.visible, snapshot.slots)?;
            self.menus.ender = Some(Screen {
                pos,
                revision: snapshot.revision,
            });
            session.conn.send(menu::OPEN_SCREEN, &packet)?;
            self.sync_contents(session)?;
            Ok(true)
        })();
        if matches!(opened, Ok(true)) {
            self.stats.custom(session, "minecraft:open_enderchest", 1);
        } else {
            self.menus.lid = None;
            self.menus.ender = None;
            self.ender.close();
            self.menus.next_id = id;
            self.menus.event_menu = None;
            self.menus.return_to_inventory();
            if session.player_details {
                session.publish(self);
            }
        }
        opened
    }

    pub(super) fn poll_ender(
        &mut self,
        session: &mut Session<'_>,
        screen: Screen,
    ) -> io::Result<()> {
        if self.waiting || !self.within_range(screen.pos, 4.) || !exists(session, screen.pos) {
            return self.close_screen(session, true);
        }
        let Some(current) = self.ender.changed(screen.revision) else {
            return Ok(());
        };
        if current.position != Some(screen.pos)
            || current.slots.len() != self.menus.active.container().len()
        {
            return self.close_screen(session, true);
        }
        self.menus.ender = Some(Screen {
            pos: screen.pos,
            revision: current.revision,
        });
        for (i, stack) in current.slots.into_iter().enumerate() {
            if self.menus.active.set_container_slot(i, stack)? {
                let packet = self
                    .menus
                    .active
                    .slot_sync(i, &self.inventory, session.registry)?;
                session.conn.send(menu::SET_SLOT, &packet)?;
            }
        }
        Ok(())
    }
}

#[test]
#[ignore = "requires the vanilla registry snapshot"]
fn native_ender_preview_cancel_close_and_generation_claim() -> io::Result<()> {
    let players = Arc::new(std::sync::OnceLock::<PlayerEntities>::new());
    let owner = players.clone();
    let (tx, rx) = mpsc::channel();
    let cancel = Arc::new(AtomicBool::new(true));
    let veto = cancel.clone();
    let settings = PlaySettings {
        player_details: true,
        container_events: Some(Arc::new(move |event| {
            let id = event.player.unwrap();
            let owner = owner.get().unwrap();
            let opening = event.action == ContainerAction::Open;
            let view = owner.plugin_menu_snapshot(id, opening).unwrap();
            assert_eq!(view.kind, "ENDER_CHEST");
            assert_eq!(view.top.len(), 27);
            assert_eq!(view.top[0], Some(Item::new("diamond", 2).unwrap()));
            assert_eq!(i32::from(view.window), event.aux1);
            assert_eq!(owner.ender_chest(id).unwrap().position.is_some(), !opening);
            tx.send((event.action, view.token, event.aux2)).unwrap();
            !veto.load(Ordering::Relaxed)
        })),
        ..Default::default()
    };
    with_menu_session(&settings, |player, session| {
        let id = session.slot.id;
        let owner = players.get_or_init(|| session.slot.roster.entities());
        let pos = [40, 67, 40];
        let rows = EnderRows {
            visible: 3,
            stored: 3,
        };
        let mut slots = vec![None; 27];
        slots[0] = Some(Item::new("diamond", 2)?);
        player.ender.commit(0, &slots).unwrap();
        player.abilities.mode = GameMode::Spectator;
        let open = |player: &mut Player, session: &mut Session<'_>| {
            player.open_ender_rows(session, pos, rows)
        };
        assert!(open(player, session)?);
        let cancelled = rx.try_recv().unwrap().1;
        assert!(owner.plugin_menu_snapshot(id, true).is_none());
        assert_eq!(owner.plugin_menu_snapshot(id, false).unwrap().window, 0);
        assert_eq!(player.ender.command_snapshot().position, None);
        assert!(player.menus.lid.is_none());
        assert_eq!(player.menus.next_id, 1);
        cancel.store(false, Ordering::Relaxed);
        assert!(open(player, session)?);
        let first = owner.plugin_menu_snapshot(id, false).unwrap();
        assert_ne!(first.token, cancelled);
        assert_eq!(first.top.as_ref(), slots);
        assert_eq!(
            rx.try_recv().unwrap(),
            (ContainerAction::Open, first.token, 0)
        );
        player.handle_close(session, &[first.window])?;
        assert_eq!(
            rx.try_recv().unwrap(),
            (
                ContainerAction::Close,
                first.token,
                CloseReason::Player as i32
            )
        );
        assert!(player.ender.command_snapshot().position.is_none());
        player.menus.next_id = first.window;
        assert!(open(player, session)?);
        let second = rx.try_recv().unwrap().1;
        assert_ne!(first.token, second);
        assert_eq!(owner.plugin_close_menu(id, first.token), Some(false));
        let carried = Some(Item::new("gold_ingot", 3)?);
        assert_eq!(
            owner.plugin_menu_cursor(id, second, carried.clone()),
            Some(true)
        );
        player.poll_commands(session)?;
        assert_eq!(owner.plugin_close_menu(id, second), Some(true));
        assert_eq!(owner.plugin_close_menu(id, second), Some(false));
        player.poll_commands(session)?;
        assert_eq!(player.menus.active.id(), 0);
        assert!(player.ender.command_snapshot().position.is_none());
        assert!(rx.try_recv().is_err());
        assert_eq!(player.inventory[0], carried);
        session.conn.flush_packets()?;
        let transport::Transport::Memory(stream) = session.conn.stream() else {
            unreachable!()
        };
        let mut client = Connection::new(std::io::Cursor::new(stream.get_ref().clone()));
        let mut closes = Vec::new();
        while client.stream().position() < stream.get_ref().len() as u64 {
            let packet = client.receive()?;
            if packet.id == menu::CLOSE_SCREEN {
                closes.push(packet.payload);
            }
        }
        assert_eq!(closes, [vec![first.window]]);
        Ok(())
    })
}

#[test]
#[ignore = "requires the vanilla registry snapshot"]
fn native_ender_without_listeners_publishes_personal_items() -> io::Result<()> {
    with_menu_session(
        &PlaySettings {
            player_details: true,
            ..Default::default()
        },
        |player, session| {
            let players = session.slot.roster.entities();
            player.abilities.mode = GameMode::Spectator;
            let mut slots = vec![None; 27];
            slots[0] = Some(Item::new("emerald", 3)?);
            player.ender.commit(0, &slots).unwrap();
            player.open_ender_rows(
                session,
                [40, 67, 40],
                EnderRows {
                    visible: 3,
                    stored: 3,
                },
            )?;
            let view = players
                .plugin_menu_snapshot(session.slot.id, false)
                .unwrap();
            assert_eq!(view.kind, "ENDER_CHEST");
            assert_eq!(view.top.as_ref(), slots);
            assert_eq!(view.window, player.menus.active.id());
            player.handle_close(session, &[view.window])?;
            assert_eq!(
                players
                    .plugin_menu_snapshot(session.slot.id, false)
                    .unwrap()
                    .kind,
                "CRAFTING"
            );
            Ok(())
        },
    )
}
