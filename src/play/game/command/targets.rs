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
    select_in(Some(worlds), world, roster, sender, origin, selector, false)
}

pub(in crate::play) fn console(
    worlds: &Worlds,
    world: &World,
    roster: &Roster,
    origin: [f64; 3],
    raw: &str,
    players: bool,
) -> Vec<Target> {
    let mut tail = raw;
    let Ok(selector) = Selector::read_entities(&mut tail, true) else {
        return Vec::new();
    };
    if !tail.is_empty() {
        return Vec::new();
    }
    select_in(
        Some(worlds),
        world,
        roster,
        None,
        origin,
        &selector,
        players,
    )
}

pub(super) fn select_in(
    worlds: Option<&Worlds>,
    world: &World,
    roster: &Roster,
    sender: Option<i32>,
    origin: [f64; 3],
    selector: &Selector,
    players: bool,
) -> Vec<Target> {
    let mut actors = Vec::new();
    let mut owners = HashMap::new();
    let current = selector.current_only() || matches!(selector, Selector::SelfPlayer);
    let mut current_is_player = false;
    for player in roster.snapshots() {
        current_is_player |= sender == Some(player.id);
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
    let levels = || {
        worlds
            .into_iter()
            .flat_map(Worlds::active_levels)
            .map(|mount| mount.world.as_ref())
            .chain(worlds.is_none().then_some(world))
    };
    let current_entity = selector.current_only() && !current_is_player;
    if !players && (!selector.players_only() || current_entity) {
        for level in levels() {
            if selector.world_limited() && level.dimension() != world.dimension() {
                continue;
            }
            let start = actors.len();
            level.data_candidates(selector, origin, &mut actors);
            level.other_candidates(selector, origin, &mut actors);
            if current {
                let mut end = start;
                while end < actors.len() {
                    if Some(actors[end].id) == sender {
                        end += 1;
                    } else {
                        actors.swap_remove(end);
                    }
                }
            }
            for actor in &actors[start..] {
                owners.insert((actor.id, actor.uuid), (level.dimension(), None));
            }
        }
    }
    if let Some(tests) = selector.conditions() {
        let primary = worlds.map_or(world, |worlds| worlds.primary().as_ref());
        let time = primary.time.as_ref();
        let board = time
            .filter(|_| tests.scores.is_some())
            .map(|t| t.objectives());
        let teams = time.filter(|_| !tests.teams.is_empty()).map(|t| t.teams());
        let registry = primary.registry.as_deref();
        let predicate_tables = (!tests.predicates.is_empty())
            .then(|| primary.command_loot_tables())
            .flatten();
        let advancements = tests
            .advancements
            .as_ref()
            .filter(|tests| !tests.is_empty())
            .and_then(|_| primary.active_advancements());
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
            let Some(level) = levels().find(|level| level.dimension() == *dimension) else {
                return false;
            };
            let (rotation, size, tags) = if player.is_some() {
                let Some((mode, xp_level, rotation, tags)) =
                    roster.selector_state(actor.id, actor.uuid)
                else {
                    return false;
                };
                if tests
                    .level
                    .is_some_and(|(lo, hi)| xp_level < lo || xp_level > hi)
                    || tests
                        .modes
                        .iter()
                        .any(|(neg, want)| *neg == (mode == *want))
                {
                    return false;
                }
                if let Some(tests) = &tests.advancements
                    && !tests.is_empty()
                {
                    let Some(catalog) = advancements.as_ref() else {
                        return false;
                    };
                    let entities = roster.entities_for(*dimension);
                    let id = actor.id;
                    let [x, _, z] = actor.pos.map(|p| p.floor() as i32);
                    let chunk = crate::region::ChunkPos::new(x >> 4, z >> 4);
                    let checks = tests.clone();
                    let catalog = catalog.clone();
                    if !crate::play::roster::Slot::on_region(&level.live, chunk, move || {
                        checks.iter().all(|(key, check)| {
                            let Some(definition) = catalog.get(key) else {
                                return false;
                            };
                            entities.plugin_advancement_progress(id, key).is_ok_and(
                                |(complete, times)| {
                                    check.matches(complete, &definition.criteria, &times)
                                },
                            )
                        })
                    })
                    .unwrap_or(false)
                    {
                        return false;
                    }
                }
                let tags = tags.lock().unwrap().clone();
                let entities = roster.entities_for(*dimension);
                if !tests.nbt.is_empty() {
                    let data = player_selector_data(
                        *actor, mode, xp_level, rotation, &tags, entities.details(actor.id),
                    );
                    if !selector.matches_nbt(crate::nbt::Tag::Compound(data)) {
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
                if tests.level.is_some() || !tests.modes.is_empty() || tests.advancements.is_some()
                {
                    return false;
                }
                if !tests.nbt.is_empty() {
                    let filter = selector.clone();
                    if !level
                        .access_data(*actor, move |data| {
                            Ok(filter.matches_nbt(crate::nbt::Tag::Compound(data.clone())))
                        })
                        .unwrap_or(false)
                    {
                        return false;
                    }
                }
                let Some(properties) = level.selector_properties(*actor) else {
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
            if !selector.matches_bounds(origin, *actor, rotation, size) {
                return false;
            }
            if tests.predicates.is_empty() {
                return true;
            }
            let Some((tables, registry)) = &predicate_tables else {
                return false;
            };
            Target {
                actor: *actor,
                player: player.clone(),
                dimension: *dimension,
            }
            .matches_predicates(level, roster, time, registry, tables, &tests.predicates)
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

pub(super) fn player_selector_data(
    actor: Candidate,
    mode: crate::properties::GameMode,
    xp_level: i32,
    rotation: [f32; 2],
    tags: &crate::auxiliary::EntityTags,
    details: Option<crate::play::roster::PlayerDetails>,
) -> crate::nbt::Compound {
    use crate::nbt::{Compound, Tag};
    let mut data = Compound::new();
    tags.write(&mut data);
    data.insert("XpLevel", Tag::Int(xp_level));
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
    if let Some(d) = details {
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
    data
}

impl Target {
    pub(super) fn world<'a>(
        &self,
        worlds: Option<&'a Worlds>,
        source: &'a World,
    ) -> Option<&'a World> {
        if self.dimension == source.dimension() {
            Some(source)
        } else {
            Some(&worlds?.get(self.dimension)?.world)
        }
    }

    pub(super) fn rotation(&self, world: &World, roster: &Roster) -> Option<[f32; 2]> {
        if self.player.is_some() {
            roster
                .selector_state(self.actor.id, self.actor.uuid)
                .map(|state| state.2)
        } else {
            world.selector_properties(self.actor).map(|state| state.0)
        }
    }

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
