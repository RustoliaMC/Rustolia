//! CakeBlock, CandleCakeBlock and CandleBlock use player-owned, staged block edits.
//! In particular a food veto does not veto the bite or retain the candle.
use super::actions::Decision;
use super::*;
use crate::play::{EntityChangeBlockEvent, EntityChangeSource, LifeChange, PlayerControl, PlayerControls};

pub(in crate::play) const CAKE: &str = "minecraft:cake";

pub(in crate::play) fn candle(name: &str) -> bool {
    name == "minecraft:candle" || name.ends_with("_candle")
}

pub(in crate::play) fn cake(name: &str) -> bool {
    name == CAKE || name.strip_suffix("_cake").is_some_and(candle)
}

pub(in crate::play) fn block(name: &str) -> bool {
    candle(name) || cake(name)
}

pub(in crate::play) enum Action {
    Add(String),
    Extinguish,
    Eat(i32, Option<PlayerControls>),
}

#[derive(Default)]
pub(in crate::play) struct Reply {
    pub veto: bool,
    pub level: Option<i32>,
    pub messages: Vec<String>,
}

fn bites(state: &BlockState) -> Option<u8> {
    if *state.name() != CAKE {
        return Some(0);
    }
    state.property("bites")?.to_string_lossy().parse().ok().filter(|n| *n <= 6)
}

fn drop_candles(patch: &mut Patch<'_>, pos: Pos, state: &BlockState) -> io::Result<()> {
    let name = state.name().to_string_lossy();
    if name == CAKE {
        return Ok(());
    }
    let id = name.strip_suffix("_cake").unwrap_or(&name);
    let count = state.property("candles")
        .and_then(|n| n.to_string_lossy().parse::<u8>().ok())
        .filter(|n| (1..=4).contains(n))
        .unwrap_or(1);
    patch.drops.push((ground::Source::Block(pos), Item::new(id, count)?));
    Ok(())
}

pub(super) fn remove_unsupported(
    patch: &mut Patch<'_>, pos: Pos, state: &BlockState,
) -> io::Result<()> {
    let next = if state.property("waterlogged").is_some_and(|v| *v == "true") {
        BlockState::new("minecraft:water").with_property("level", "0")
    } else {
        BlockState::new("minecraft:air")
    };
    if patch.set(pos, next)? {
        if let Some(id) = patch.registry.block_id(state) {
            patch.batch.events.push((pos, 2001, id));
        }
        drop_candles(patch, pos, state)?;
    }
    Ok(())
}

impl World {
    pub(in crate::play) fn use_cake(
        &self,
        view: &View,
        slot: &roster::Slot,
        pos: Pos,
        expected: BlockState,
        action: Action,
    ) -> io::Result<Option<Reply>> {
        let center = view.center;
        let key = cell(pos);
        let (id, uuid) = (slot.id, slot.profile_id);
        if self.copied() || !visible(center, key)
            || self.spawn_protection.as_ref().is_some_and(|p| p.applies(pos, uuid))
        {
            return Ok(None);
        }
        let owner = self.live.clone();
        self.apply_player_patch(center, vec![key], None, move |patch, chunks| {
            let stale = || Ok(Decision::Return(None));
            let name = expected.name().to_string_lossy();
            if !block(&name) || !owner.owns(key) || patch.writing.contains(&key)
                || patch.sim.players.shot_player(id, &owner) != Some(uuid)
                || patch.block(pos).as_ref() != Some(&expected)
                || !patch.terrain[&key].bed_space(pos)
            {
                return stale();
            }
            let Some(mode) = patch.sim.players.block_user(id, Some(center), pos, 1.) else {
                return stale();
            };
            let next = match &action {
                Action::Add(item) if name == CAKE && bites(&expected) == Some(0) && candle(item) => {
                    BlockState::new(format!("{item}_cake")).with_property("lit", "false")
                }
                Action::Extinguish if (cake(&name) || mode.may_build())
                    && expected.property("lit").is_some_and(|v| *v == "true") => {
                    expected.clone().with_property("lit", "false")
                }
                Action::Eat(food, _) if cake(&name) && (*food < 20 || mode == GameMode::Creative) => {
                    let Some(n) = bites(&expected) else { return stale() };
                    if n == 6 {
                        BlockState::new("minecraft:air")
                    } else {
                        BlockState::new(CAKE).with_property("bites", (n + 1).to_string())
                    }
                }
                _ => return stale(),
            };
            if patch.registry.block_id(&next).is_none() {
                return stale();
            }
            // Extinguishing a candle is a direct setLit, not a bite.
            if !matches!(action, Action::Extinguish)
                && let Some(change) = &patch.sim.entity_change_block_events
                && !change(EntityChangeBlockEvent {
                    source: EntityChangeSource::Player(uuid),
                    default_cancelled: false,
                    pos,
                    old: expected.clone(),
                    new: next.clone(),
                    chunk: patch.terrain[&key].clone(),
                    owner,
                })
            {
                return Ok(Decision::Return(Some(Reply { veto: true, ..Reply::default() })));
            }
            let mut reply = Reply::default();
            if let Action::Eat(food, controls) = action {
                let level = food.saturating_add(2);
                reply.level = Some(level);
                if let Some(controls) = controls {
                    let result = controls(id, PlayerControl::Food { level, item: None });
                    reply.messages = result.messages;
                    reply.level = match (result.cancelled, result.life) {
                        (false, Some(LifeChange::Food(value))) => Some(value),
                        (false, None) => Some(level),
                        _ => None,
                    };
                }
                if let Some(circuits) = patch.sim.circuit.upgrade()
                    && let Some(power) = circuits.get()
                {
                    power.game_event(chunks, pos.map(|v| f64::from(v) + 0.5), "minecraft:eat", Some(id));
                }
                drop_candles(patch, pos, &expected)?;
            }
            if !patch.set(pos, next)? {
                return stale();
            }
            patch.batch.notify_neighbors.push(patch.batch.edits.len() - 1);
            Ok(Decision::Publish(Some(reply)))
        })
    }
}
