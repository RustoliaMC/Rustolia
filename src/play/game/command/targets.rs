use super::{Roster, World};
use crate::commands::data::{Candidate, Selector};
use crate::level::BuiltinDimension;
use crate::play::dimensions::Worlds;
use std::collections::HashMap;

#[derive(Clone)]
pub(in crate::play) struct Target {
    pub actor: Candidate,
    pub player: Option<String>,
    pub dimension: BuiltinDimension,
}

/// Select once across all mounted levels before sorting or applying a limit.
/// The recipient must check the identity again after crossing an owner queue.
pub(in crate::play) fn select(
    worlds: &Worlds,
    world: &World,
    roster: &Roster,
    sender: Option<i32>,
    origin: [f64; 3],
    selector: &Selector,
) -> Vec<Target> {
    let mut actors = Vec::new();
    let mut owners = HashMap::new();
    let current = selector.current_only() || matches!(selector, Selector::SelfPlayer);
    for player in roster.snapshots() {
        if (current && sender != Some(player.id))
            || (selector.world_limited() && world.dimension() != player.dimension)
        {
            continue;
        }
        let before = actors.len();
        selector.consider(
            &mut actors,
            origin,
            player.pos,
            player.id,
            player.uuid,
            "minecraft:player",
            Some(&player.name),
        );
        if actors.len() > before {
            owners.insert(
                (player.id, player.uuid),
                (player.dimension, Some(player.name)),
            );
        }
    }
    if !selector.players_only() {
        for mounted in worlds.active_levels() {
            let level = &mounted.world;
            if selector.world_limited() && level.dimension() != world.dimension() {
                continue;
            }
            let start = actors.len();
            level.data_candidates(selector, origin, &mut actors);
            level.other_candidates(selector, origin, &mut actors);
            for actor in &actors[start..] {
                owners.insert((actor.id, actor.uuid), (level.dimension(), None));
            }
        }
    }
    if let Some(tests) = selector.conditions() {
        let primary = worlds.primary();
        let time = primary.time.as_ref();
        let board = time
            .filter(|_| tests.scores.is_some())
            .map(|t| t.objectives());
        let teams = time.filter(|_| !tests.teams.is_empty()).map(|t| t.teams());
        let registry = primary.registry.as_deref();
        let types: Vec<_> = tests
            .type_tags
            .iter()
            .map(|(neg, key)| {
                (
                    *neg,
                    registry
                        .and_then(|r| r.tag_ids("minecraft:entity_type", key).ok().flatten())
                        .unwrap_or_default(),
                )
            })
            .collect();
        actors.retain(|actor| {
            let Some((dimension, player)) = owners.get(&(actor.id, actor.uuid)) else {
                return false;
            };
            if !types.is_empty() {
                let Some(id) = registry.and_then(|r| r.id("minecraft:entity_type", actor.kind))
                else {
                    return false;
                };
                if types.iter().any(|(neg, set)| *neg == set.contains(&id)) {
                    return false;
                }
            }
            if tests.scores.is_some() || !tests.teams.is_empty() {
                let uuid;
                let holder = if let Some(name) = player {
                    name.as_str()
                } else {
                    uuid = crate::play::operators::format_uuid(actor.uuid);
                    &uuid
                };
                if let Some(scores) = &tests.scores
                    && scores.iter().any(|(name, (lo, hi))| {
                        board
                            .as_ref()
                            .and_then(|v| v.score(holder, name))
                            .is_none_or(|n| n < *lo || n > *hi)
                    })
                {
                    return false;
                }
                let team = teams
                    .as_ref()
                    .and_then(|t| t.by_member(holder))
                    .map_or("", |t| t.name.as_str());
                if tests.teams.iter().any(|(neg, want)| *neg == (team == want)) {
                    return false;
                }
            }
            let Some(mount) = worlds.get(*dimension) else {
                return false;
            };
            let (rotation, size, tags) = if player.is_some() {
                let Some((mode, level, rotation, tags)) =
                    roster.selector_state(actor.id, actor.uuid)
                else {
                    return false;
                };
                if tests.level.is_some_and(|(lo, hi)| level < lo || level > hi)
                    || tests
                        .modes
                        .iter()
                        .any(|(neg, want)| *neg == (mode == *want))
                {
                    return false;
                }
                let tags = tags.lock().unwrap().clone();
                let entities = roster.entities_for(*dimension);
                if !tests.nbt.is_empty() {
                    use crate::nbt::{Compound, Tag};
                    let mut data = Compound::new();
                    tags.write(&mut data);
                    data.insert("XpLevel", Tag::Int(level));
                    data.insert("playerGameType", Tag::Int(i32::from(mode.id())));
                    data.insert(
                        "Pos",
                        Tag::List(actor.pos.map(|x| Tag::Double(x.to_bits())).to_vec()),
                    );
                    data.insert(
                        "Rotation",
                        Tag::List(rotation.map(|x| Tag::Float(x.to_bits())).to_vec()),
                    );
                    data.insert(
                        "UUID",
                        Tag::IntArray(
                            actor
                                .uuid
                                .as_chunks::<4>()
                                .0
                                .iter()
                                .map(|&b| i32::from_be_bytes(b))
                                .collect(),
                        ),
                    );
                    if let Some(d) = entities.details(actor.id) {
                        data.insert("SelectedItemSlot", Tag::Int(d.selected as i32));
                        data.insert("Health", Tag::Float(d.vitals.health.to_bits()));
                        data.insert("XpTotal", Tag::Int(d.experience.total));
                        if let Some(Some(stack)) = d.inventory.get(d.selected) {
                            data.insert("SelectedItem", stack.compound(None));
                        }
                        data.insert(
                            "Inventory",
                            Tag::List(
                                d.inventory
                                    .iter()
                                    .enumerate()
                                    .filter_map(|(i, s)| Some(s.as_ref()?.compound(Some(i))))
                                    .collect(),
                            ),
                        );
                    }
                    if !selector.matches_nbt(Tag::Compound(data)) {
                        return false;
                    }
                }
                let dimensions = if tests.delta.iter().any(Option::is_some) {
                    entities.dimensions(actor.id).unwrap_or([0.6, 1.8])
                } else {
                    [0.6, 1.8]
                };
                (rotation, dimensions, tags)
            } else {
                if tests.level.is_some() || !tests.modes.is_empty() {
                    return false;
                }
                if !tests.nbt.is_empty() {
                    let filter = selector.clone();
                    if !mount
                        .world
                        .access_data(*actor, move |data| {
                            Ok(filter.matches_nbt(crate::nbt::Tag::Compound(data.clone())))
                        })
                        .unwrap_or(false)
                    {
                        return false;
                    }
                }
                let Some(properties) = mount.world.selector_properties(*actor) else {
                    return false;
                };
                properties
            };
            if tests.tags.iter().any(|(neg, test)| {
                *neg == if test.is_empty() {
                    tags.names().is_empty()
                } else {
                    tags.names().contains(test)
                }
            }) {
                return false;
            }
            selector.matches_bounds(origin, *actor, rotation, size)
        });
    }
    selector.finish(&mut actors);
    actors
        .into_iter()
        .filter_map(|actor| {
            let (dimension, player) = owners.remove(&(actor.id, actor.uuid))?;
            Some(Target {
                actor,
                player,
                dimension,
            })
        })
        .collect()
}

impl Target {
    pub(super) fn label(&self) -> super::team::Arg {
        use super::team::{self, Arg, string};
        use crate::nbt::{Compound, Tag};
        if let Some(name) = &self.player {
            team::member(name, true, None)
        } else {
            let mut display = Compound::new();
            display.insert(
                "translate",
                string(&format!("entity.{}", self.actor.kind.replace(':', "."))),
            );
            let label = self
                .actor
                .kind
                .trim_start_matches("minecraft:")
                .split('_')
                .map(|part| {
                    let mut chars = part.chars();
                    chars.next().map_or_else(String::new, |c| {
                        format!("{}{}", c.to_ascii_uppercase(), chars.as_str())
                    })
                })
                .collect::<Vec<_>>()
                .join(" ");
            Arg(Tag::Compound(display), label)
        }
    }
}
