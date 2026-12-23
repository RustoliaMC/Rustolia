use super::tree::ROOTS;
use super::{
    CommandKind, CommandSet, DIFFICULTIES, MODES, RegistrySnapshot, STOPWATCH_ACTIONS,
    ScoreSuggestions, TEAM_COLLISION, TEAM_COLORS, TEAM_VISIBILITY, WEATHER, block, bossbar, clear,
    coordinates, effect, experience, scoreboard, team, time_number,
};
use crate::gamerules::Rule;
use crate::protocol::{put_string, put_varint};

#[derive(Default)]
struct Candidates {
    start: usize,
    values: Vec<String>,
}

fn starts_with(value: &str, prefix: &str) -> bool {
    value
        .get(..prefix.len())
        .is_some_and(|s| s.eq_ignore_ascii_case(prefix))
}

const MAX_SUGGESTIONS: usize = 1000;

fn suggest_biome(input: &str, tail: &str, registry: &RegistrySnapshot, filter: bool) -> Candidates {
    use super::locate::BIOME;
    let mut result = Candidates::resources(
        input,
        tail,
        registry
            .entries(BIOME)
            .unwrap_or_default()
            .iter()
            .map(String::as_str),
    );
    if filter && (tail.is_empty() || tail.starts_with('#')) {
        let prefix = tail.strip_prefix('#').unwrap_or(tail);
        let tags = registry
            .selected_tag_ids(|table, _| table == BIOME)
            .unwrap_or_default();
        let tags = Candidates::resources(input, prefix, tags.keys().map(|&(_, key)| key));
        result
            .values
            .extend(tags.values.into_iter().map(|tag| format!("#{tag}")));
    }
    result
}

fn matches_component(name: &str, remaining: &str) -> bool {
    starts_with(name, remaining)
        || name
            .match_indices(['.', '_', '/'])
            .any(|(i, _)| starts_with(&name[i + 1..], remaining))
}

impl Candidates {
    fn at<'a>(input: &str, remaining: &str, values: impl IntoIterator<Item = &'a str>) -> Self {
        Self {
            start: input.len() - remaining.len(),
            values: values
                .into_iter()
                .filter(|v| *v != remaining)
                .map(str::to_owned)
                .collect(),
        }
    }

    fn prefix<'a>(input: &str, remaining: &str, values: impl IntoIterator<Item = &'a str>) -> Self {
        Self::at(
            input,
            remaining,
            values.into_iter().filter(|v| starts_with(v, remaining)),
        )
    }

    fn resources<'a>(
        input: &str,
        remaining: &str,
        values: impl IntoIterator<Item = &'a str>,
    ) -> Self {
        // SharedSuggestionProvider matches the beginning of each component
        // following a path separator, dot or underscore.
        let matches = |s: &str| matches_component(s, remaining);
        Self::at(
            input,
            remaining,
            values.into_iter().filter(|name| {
                if !remaining.contains(':')
                    && let Some((namespace, path)) = name.split_once(':')
                {
                    matches(namespace) || matches(path)
                } else {
                    matches(name)
                }
            }),
        )
    }

    fn packet(mut self, id: i32, input: &str) -> Vec<u8> {
        // Brigadier compares integer property suggestions numerically.
        let body = input.strip_prefix('/').unwrap_or(input);
        if body.starts_with("advancement ")
            || body.starts_with("attribute ")
            || body.starts_with("bossbar ")
            || body.starts_with("canvas ")
            || body.starts_with("canvas:regionbar ")
            || body.starts_with("playsound ")
            || body.starts_with("stopsound ")
            || CommandSet::all().private_message(body)
            || body.starts_with("tellraw ")
            || body.starts_with("title ")
            || body.starts_with("recipe ")
            || body.starts_with("regionbar ")
            || body.starts_with("team ")
            || body.starts_with("clear ")
            || body.starts_with("effect ")
            || body.starts_with("give ")
            || body.starts_with("enchant ")
            || body.starts_with("experience ")
            || body.starts_with("xp ")
            || body.starts_with("spawnpoint ")
            || body.starts_with("scoreboard ")
            || body.starts_with("trigger ")
        {
            // Scoreboard and player names, even digits, are string suggestions.
            self.values.sort_by_cached_key(|s| s.to_ascii_lowercase());
        } else if self.values.iter().all(|s| s.parse::<i32>().is_ok()) {
            self.values
                .sort_unstable_by_key(|s| s.parse::<i32>().unwrap());
        } else {
            self.values.sort_unstable();
        }
        self.values.dedup();
        self.values.truncate(MAX_SUGGESTIONS);
        let (start, length) = if self.values.is_empty() {
            (0, 0)
        } else {
            (
                input[..self.start].encode_utf16().count(),
                input[self.start..].encode_utf16().count(),
            )
        };
        let mut out = Vec::new();
        for value in [id as u32 as usize, start, length, self.values.len()] {
            put_varint(&mut out, value);
        }
        let summon = body
            .strip_prefix("summon ")
            .is_some_and(|args| !args.contains(' '));
        let teleport = body.starts_with("tp ") || body.starts_with("teleport ");
        for text in self.values {
            put_string(&mut out, &text);
            let key = if summon {
                text.split_once(':').map(|(namespace, path)| {
                    format!("entity.{namespace}.{}", path.replace('/', "."))
                })
            } else if teleport {
                let selector = match text.as_str() {
                    "@a" => Some("allPlayers"),
                    "@e" => Some("allEntities"),
                    "@n" => Some("nearestEntity"),
                    "@p" => Some("nearestPlayer"),
                    "@r" => Some("randomPlayer"),
                    "@s" => Some("self"),
                    _ => None,
                };
                selector.map(|name| format!("argument.entity.selector.{name}"))
            } else {
                None
            };
            if let Some(key) = key {
                let tooltip = crate::chat::Component::translatable(key, Vec::new());
                out.extend(
                    crate::chat::ComponentSerialization::write_optional_network(Some(&tooltip))
                        .expect("translation key serializes as a component"),
                );
            } else {
                out.push(0);
            }
        }
        out
    }
}

impl CommandSet {
    /// Play packet 15 payload. Brigadier replacement ranges are UTF-16
    /// offsets in the original input, including the optional leading slash.
    pub fn suggestions(self, id: i32, input: &str, registry: &RegistrySnapshot) -> Vec<u8> {
        self.complete(input, registry, &[], &[], &[], ScoreSuggestions::default())
            .packet(id, input)
    }

    /// Canvas suppresses the response if the suggestions list is empty.
    pub fn suggestions_if_any(
        self,
        id: i32,
        input: &str,
        registry: &RegistrySnapshot,
    ) -> Option<Vec<u8>> {
        self.suggestions_with_stopwatches(id, input, registry, &[])
    }

    /// Supply the saved identifiers for the stopwatch actions that accept
    /// an existing ID. Creation has no custom suggestion provider.
    pub fn suggestions_with_stopwatches<'a>(
        self,
        id: i32,
        input: &str,
        registry: &RegistrySnapshot,
        ids: impl IntoIterator<Item = &'a String>,
    ) -> Option<Vec<u8>> {
        let completions =
            self.complete(input, registry, ids, &[], &[], ScoreSuggestions::default());
        (!completions.values.is_empty()).then(|| completions.packet(id, input))
    }

    /// Existing boss IDs are suggested for remove, set and get. Only the
    /// set players branch accepts an online player name or selector.
    pub fn suggestions_with_bossbars<'a>(
        self,
        id: i32,
        input: &str,
        registry: &RegistrySnapshot,
        ids: impl IntoIterator<Item = &'a String>,
        players: &[String],
    ) -> Option<Vec<u8>> {
        let completions = self.complete(
            input,
            registry,
            &[],
            ids,
            &[],
            ScoreSuggestions {
                players,
                ..ScoreSuggestions::default()
            },
        );
        (!completions.values.is_empty()).then(|| completions.packet(id, input))
    }

    /// Supply current teams and visible players for commands with name arguments.
    pub fn suggestions_with_teams(
        self,
        id: i32,
        input: &str,
        registry: &RegistrySnapshot,
        teams: &[String],
        players: &[String],
    ) -> Option<Vec<u8>> {
        let completions = self.complete(
            input,
            registry,
            &[],
            &[],
            teams,
            ScoreSuggestions {
                players,
                ..ScoreSuggestions::default()
            },
        );
        (!completions.values.is_empty()).then(|| completions.packet(id, input))
    }

    pub(crate) fn advancement_suggestions(
        self,
        id: i32,
        input: &str,
        players: &[String],
        catalog: &crate::advancements::Advancements,
    ) -> Option<Vec<u8>> {
        if !self.contains(CommandKind::Advancement) || input.encode_utf16().count() > 32_500 {
            return None;
        }
        let args = input
            .strip_prefix('/')
            .unwrap_or(input)
            .strip_prefix("advancement ")?;
        let result = suggest_advancement(input, args, players, Some(catalog));
        (!result.values.is_empty()).then(|| result.packet(id, input))
    }

    pub(crate) fn recipe_suggestions<'a>(
        self,
        id: i32,
        input: &str,
        players: &[String],
        recipes: impl Iterator<Item = &'a str>,
    ) -> Option<Vec<u8>> {
        if !self.contains(CommandKind::Recipe) || input.encode_utf16().count() > 32_500 {
            return None;
        }
        let args = input
            .strip_prefix('/')
            .unwrap_or(input)
            .strip_prefix("recipe ")?;
        let result = suggest_recipe(input, args, players, recipes);
        (!result.values.is_empty()).then(|| result.packet(id, input))
    }

    pub(crate) fn entity_tag_suggestions(
        self,
        id: i32,
        input: &str,
        name: &str,
        names: &[String],
    ) -> Option<Vec<u8>> {
        let suggestions = Candidates::prefix(input, name, names.iter().map(String::as_str));
        (!suggestions.values.is_empty()).then(|| suggestions.packet(id, input))
    }

    pub(crate) fn attribute_suggestions(
        self,
        id: i32,
        input: &str,
        players: &[String],
        registry: &RegistrySnapshot,
        lookup: impl FnOnce(super::data::Selector, crate::attributes::Key) -> Vec<String>,
    ) -> Option<Vec<u8>> {
        if !self.contains(CommandKind::Attribute) {
            return None;
        }
        let args = input
            .strip_prefix('/')
            .unwrap_or(input)
            .strip_prefix("attribute ")?;
        let result = suggest_attributes(input, args, players, registry, lookup);
        (!result.values.is_empty()).then(|| result.packet(id, input))
    }

    pub(crate) fn storage_suggestions(
        self,
        id: i32,
        input: &str,
        ids: &[String],
        players: &[String],
        registry: &RegistrySnapshot,
    ) -> Option<Vec<u8>> {
        if !self.contains(CommandKind::Data) || input.encode_utf16().count() > 32_500 {
            return None;
        }
        let args = input
            .strip_prefix('/')
            .unwrap_or(input)
            .strip_prefix("data ")?;
        let result = suggest_data(input, args, ids, players, registry);
        (!result.values.is_empty()).then(|| result.packet(id, input))
    }

    pub(crate) fn execute_suggestions(
        self,
        id: i32,
        input: &str,
        registry: &RegistrySnapshot,
        players: &[String],
        dimensions: &[crate::level::BuiltinDimension],
    ) -> Option<Vec<u8>> {
        if input.encode_utf16().count() > 32_500 {
            return None;
        }
        let (root, args) = input.strip_prefix('/').unwrap_or(input).split_once(' ')?;
        let result = match self.root_kind(root)? {
            CommandKind::Execute => {
                self.suggest_execute(input, args, registry, players, dimensions)
            }
            CommandKind::Clone => suggest_clone(input, args, registry, dimensions),
            _ => return None,
        };
        (!result.values.is_empty()).then(|| result.packet(id, input))
    }

    /// ScoreHolderArgument suggests online names, not offline score owners.
    pub fn suggestions_with_scoreboard(
        self,
        id: i32,
        input: &str,
        registry: &RegistrySnapshot,
        names: ScoreSuggestions<'_>,
    ) -> Option<Vec<u8>> {
        let completions = self.complete(input, registry, &[], &[], &[], names);
        (!completions.values.is_empty()).then(|| completions.packet(id, input))
    }

    /// Merge plugin labels at the root, or use the plugin's replacement
    /// text for only the final argument. All ranges use UTF-16 indices.
    pub fn suggestions_with_plugins(
        self,
        id: i32,
        input: &str,
        registry: &RegistrySnapshot,
        values: &[String],
    ) -> Option<Vec<u8>> {
        let body = input.strip_prefix('/').unwrap_or(input);
        let result = if let Some((_, remaining)) = body.rsplit_once(' ') {
            Candidates::at(input, remaining, values.iter().map(String::as_str))
        } else {
            let mut result =
                self.complete(input, registry, &[], &[], &[], ScoreSuggestions::default());
            result
                .values
                .extend(Candidates::prefix(input, body, self.plugin_roots(values)).values);
            result
        };
        (!result.values.is_empty()).then(|| result.packet(id, input))
    }

    fn complete<'a>(
        self,
        input: &str,
        registry: &RegistrySnapshot,
        ids: impl IntoIterator<Item = &'a String>,
        bars: impl IntoIterator<Item = &'a String>,
        teams: &[String],
        scores: ScoreSuggestions<'_>,
    ) -> Candidates {
        if input.encode_utf16().count() > 32_500 {
            return Candidates::default();
        }
        let body = input.strip_prefix('/').unwrap_or(input);
        let Some((root, args)) = body.split_once(' ') else {
            return Candidates::prefix(
                input,
                body,
                ROOTS
                    .iter()
                    .copied()
                    .filter(|name| self.root_kind(name).is_some()),
            );
        };
        let players = scores.players;
        let (root, args) = if root == "canvas" {
            match args.split_once(' ') {
                None => {
                    return Candidates::prefix(
                        input,
                        args,
                        super::canvas::ROOTS
                            .into_iter()
                            .filter_map(|(name, kind, _)| self.contains(kind).then_some(name)),
                    );
                }
                Some((name, tail)) if self.canvas_child(name).is_some() => (name, tail),
                _ => return Candidates::default(),
            }
        } else {
            (root, args)
        };
        match self.root_kind(root) {
            Some(CommandKind::RegionTick) => {
                let handle = match args.split_once(' ') {
                    None => {
                        return Candidates::prefix(
                            input,
                            args,
                            ["rate", "sprint", "walk", "pause", "play"],
                        );
                    }
                    Some(("pause" | "walk" | "play", tail)) => tail,
                    Some(("sprint", rest)) => match rest.split_once(' ') {
                        Some((_, tail)) => tail,
                        None => return Candidates::default(),
                    },
                    _ => return Candidates::default(),
                };
                Candidates::prefix(input, handle, ["global", "server", "~", "~ ~"])
            }
            Some(CommandKind::MobCaps) => match args.split_once(' ') {
                None => Candidates::prefix(input, args, ["get", "set", "reset"]),
                Some(("get" | "set" | "reset", value)) if !value.contains(' ') => {
                    Candidates::at(input, value, super::canvas::CATEGORIES)
                }
                _ => Candidates::default(),
            },
            Some(CommandKind::WorldDistance) => match args.split_once(' ') {
                None => Candidates::at(input, args, ["view", "simulation"]),
                Some((_, tail)) => match tail.split_once(' ') {
                    None => Candidates::resources(
                        input,
                        tail,
                        [
                            "minecraft:overworld",
                            "minecraft:the_nether",
                            "minecraft:the_end",
                        ],
                    ),
                    Some((_, value)) => Candidates::prefix(input, value, ["set", "unset", "get"]),
                },
            },
            Some(CommandKind::SetMaxPlayers) => match args.split_once(' ') {
                Some((_, value)) => Candidates::prefix(input, value, ["true", "false"]),
                _ => Candidates::default(),
            },
            Some(CommandKind::Advancement) => suggest_advancement(input, args, players, None),
            Some(
                kind @ (CommandKind::Rotate
                | CommandKind::Spectate
                | CommandKind::Swing
                | CommandKind::PostEffect
                | CommandKind::Waypoint
                | CommandKind::Ride),
            ) => suggest_view(input, args, kind, players),
            Some(kind @ (CommandKind::PlaySound | CommandKind::StopSound)) => suggest_sound(
                input,
                args,
                players,
                registry,
                kind == CommandKind::PlaySound,
            ),
            Some(CommandKind::Tag) if args.contains(' ') => {
                let mut rest = args;
                if super::data::Selector::read_entities(&mut rest, true).is_ok() {
                    Candidates::prefix(input, rest, ["add", "remove", "list"])
                } else {
                    Candidates::default()
                }
            }
            Some(CommandKind::Kill | CommandKind::Tag) if !args.contains(' ') => {
                Candidates::resources(
                    input,
                    args,
                    players
                        .iter()
                        .map(String::as_str)
                        .chain(["@a", "@e", "@s", "@n", "@p", "@r"]),
                )
            }
            Some(CommandKind::Damage) => {
                let entity = |word: &str| {
                    Candidates::resources(
                        input,
                        word,
                        players.iter().map(String::as_str).chain([
                            "@s",
                            "@p",
                            "@n",
                            "@r",
                            "@e[limit=1]",
                        ]),
                    )
                };
                let words: Vec<_> = args.split(' ').collect();
                match words.as_slice() {
                    [name] | [_, _, _, "by", name] | [_, _, _, "by", _, "from", name] => {
                        entity(name)
                    }
                    [_, _, kind] => Candidates::resources(
                        input,
                        kind,
                        registry
                            .entries(super::harm::REGISTRY)
                            .unwrap_or_default()
                            .iter()
                            .map(String::as_str),
                    ),
                    [_, _, _, where_] => Candidates::prefix(input, where_, ["at", "by"]),
                    [_, _, _, "by", _, from] => Candidates::prefix(input, from, ["from"]),
                    [_, _, _, "at", _, _, z] => Candidates::prefix(input, z, ["~", "^"]),
                    [_, _, _, "at", _, y] => Candidates::prefix(input, y, ["~ ~", "^ ^"]),
                    [_, _, _, "at", x] => Candidates::prefix(input, x, ["~ ~ ~", "^ ^ ^"]),
                    _ => Candidates::default(),
                }
            }
            Some(CommandKind::Message) if !args.contains(' ') => {
                Candidates::resources(input, args, players.iter().map(String::as_str))
            }
            Some(CommandKind::TellRaw) if !args.contains(' ') => Candidates::resources(
                input,
                args,
                players.iter().map(String::as_str).chain(["@a", "@s"]),
            ),
            Some(CommandKind::Title) => suggest_title(input, args, players),
            Some(CommandKind::Raid) => Candidates::prefix(input, args, super::raid::ACTIONS),
            Some(CommandKind::Recipe) => suggest_recipe(input, args, players, std::iter::empty()),
            Some(CommandKind::DataPack) if !self.contains(CommandKind::Reload) => {
                match args.split_once(' ') {
                    None => Candidates::prefix(input, args, ["list"]),
                    Some(("list", tail)) => Candidates::prefix(input, tail, ["enabled"]),
                    _ => Candidates::default(),
                }
            }
            Some(CommandKind::DataPack) => match args.split_once(' ') {
                None => Candidates::prefix(input, args, ["list", "enable", "disable"]),
                Some(("list", tail)) => Candidates::prefix(input, tail, ["enabled", "available"]),
                _ => Candidates::default(),
            },
            Some(CommandKind::Data) => suggest_data(input, args, &[], players, registry),
            Some(CommandKind::Attribute) => {
                suggest_attributes(input, args, players, registry, |_, _| Vec::new())
            }
            Some(CommandKind::Loot) => suggest_loot(input, args, players, registry),
            Some(CommandKind::Item) => suggest_item_command(input, args, players, registry),
            Some(CommandKind::Execute) => {
                use crate::level::BuiltinDimension::{End, Nether, Overworld};
                self.suggest_execute(input, args, registry, players, &[Overworld, Nether, End])
            }
            Some(CommandKind::Clone) => {
                use crate::level::BuiltinDimension::{End, Nether, Overworld};
                suggest_clone(input, args, registry, &[Overworld, Nether, End])
            }
            Some(kind @ (CommandKind::Fill | CommandKind::FillBiome)) => {
                let mut tail = args;
                for _ in 0..2 {
                    if tail.splitn(4, ' ').nth(3).is_none() {
                        return suggest_position(input, tail, true);
                    }
                    let Ok((_, rest)) = coordinates(tail, [0.; 3], true) else {
                        return Candidates::default();
                    };
                    tail = rest;
                }
                if kind == CommandKind::FillBiome {
                    let Some((biome, mode)) = tail.split_once(' ') else {
                        return suggest_biome(input, tail, registry, false);
                    };
                    if !super::stopwatch_id(biome)
                        .is_some_and(|id| registry.id(super::locate::BIOME, &id).is_some())
                    {
                        return Candidates::default();
                    }
                    return match mode.strip_prefix("replace ") {
                        Some(filter) => suggest_biome(input, filter, registry, true),
                        None => Candidates::prefix(input, mode, ["replace"]),
                    };
                }
                let Some((state, mode)) = super::fill::split_state(tail) else {
                    return suggest_block(input, tail, registry);
                };
                if block::parse(state, registry).is_err() {
                    return Candidates::default();
                }
                if let Some(filter) = mode.strip_prefix("replace ") {
                    let Some((_, mode)) = super::fill::split_state(filter) else {
                        return suggest_filter(input, filter, registry);
                    };
                    Candidates::prefix(input, mode, ["outline", "hollow", "strict"])
                } else {
                    Candidates::prefix(
                        input,
                        mode,
                        ["outline", "hollow", "strict", "replace", "keep"],
                    )
                }
            }
            Some(CommandKind::ForceLoad) => match args.split_once(' ') {
                None => Candidates::prefix(input, args, ["add", "remove", "query"]),
                Some(("remove", rest)) if !rest.contains(' ') => {
                    Candidates::prefix(input, rest, ["all", "~ ~"])
                }
                Some((kind @ ("add" | "remove" | "query"), rest)) => {
                    let parts = rest.splitn(4, ' ').collect::<Vec<_>>();
                    match parts.as_slice() {
                        [x] => Candidates::prefix(input, x, ["~ ~"]),
                        [x, z] if *x != "all" => Candidates::prefix(input, z, ["~"]),
                        [_, _, x] if kind != "query" => Candidates::prefix(input, x, ["~ ~"]),
                        [_, _, _, z] if kind != "query" => Candidates::prefix(input, z, ["~"]),
                        _ => Candidates::default(),
                    }
                }
                _ => Candidates::default(),
            },
            Some(CommandKind::SpreadPlayers) => {
                let mut parts = args.splitn(5, ' ');
                let (Some(x), Some(z)) = (parts.next(), parts.next()) else {
                    return Candidates::prefix(input, args, ["~ ~"]);
                };
                if z.is_empty() && !x.is_empty() {
                    return Candidates::prefix(input, z, ["~"]);
                }
                let Some(rest) = parts.nth(2) else {
                    return Candidates::default();
                };
                let flag = if let Some(under) = rest.strip_prefix("under ") {
                    let Some((_, flag)) = under.split_once(' ') else {
                        return Candidates::default();
                    };
                    flag
                } else if !rest.contains(' ') {
                    return Candidates::prefix(input, rest, ["true", "false", "under"]);
                } else {
                    rest
                };
                match flag.split_once(' ') {
                    None => Candidates::prefix(input, flag, ["true", "false"]),
                    Some(("true" | "false", target)) => Candidates::resources(
                        input,
                        target,
                        players.iter().map(String::as_str).chain(["@a", "@s"]),
                    ),
                    _ => Candidates::default(),
                }
            }
            Some(CommandKind::Locate) => match args.split_once(' ') {
                None => Candidates::prefix(input, args, ["structure", "biome", "poi"]),
                Some(("poi", rest)) if !rest.contains(' ') => {
                    let mut result = Candidates::resources(
                        input,
                        rest,
                        super::locate::POI_BLOCKS
                            .iter()
                            .map(|&(id, _)| format!("minecraft:{id}"))
                            .collect::<Vec<_>>()
                            .iter()
                            .map(String::as_str),
                    );
                    result.values.extend(
                        [
                            "#minecraft:acquirable_job_site",
                            "#minecraft:bee_home",
                            "#minecraft:village",
                        ]
                        .into_iter()
                        .filter(|id| {
                            id.starts_with(rest)
                                || id.strip_prefix("#minecraft:").is_some_and(|path| {
                                    rest.strip_prefix('#')
                                        .is_some_and(|rest| path.starts_with(rest))
                                })
                        })
                        .map(str::to_owned),
                    );
                    result
                }
                Some(("biome", rest)) if !rest.contains(' ') => {
                    suggest_biome(input, rest, registry, true)
                }
                Some(("structure", rest)) if !rest.contains(' ') => {
                    use super::locate::{STRUCTURES, TAGS};
                    let mut result = Candidates::resources(input, rest, STRUCTURES.iter().copied());
                    if rest.is_empty() || rest.starts_with('#') {
                        let prefix = rest.strip_prefix('#').unwrap_or(rest);
                        let tags = Candidates::resources(
                            input,
                            prefix,
                            TAGS.iter().map(|&(name, _)| name),
                        );
                        result
                            .values
                            .extend(tags.values.into_iter().map(|tag| format!("#{tag}")));
                    }
                    result
                }
                _ => Candidates::default(),
            },
            Some(CommandKind::RegionBar) => suggest_regionbar(input, root, args, players),
            Some(CommandKind::BossBar) => suggest_bossbar(input, args, bars, players),
            Some(CommandKind::Scoreboard) => suggest_scoreboard(input, args, scores, registry),
            Some(CommandKind::Trigger) => match args.split_once(' ') {
                None => {
                    Candidates::resources(input, args, scores.triggers.iter().map(String::as_str))
                }
                Some((name, action)) if team::word(name) => {
                    Candidates::prefix(input, action, scoreboard::TRIGGER_ACTIONS)
                }
                _ => Candidates::default(),
            },
            Some(CommandKind::Team) => suggest_team(input, args, teams, players),
            Some(CommandKind::Clear) => suggest_clear(input, args, players, registry),
            Some(CommandKind::Effect) => suggest_effect(input, args, players, registry),
            Some(CommandKind::Experience) => suggest_experience(input, args, players),
            Some(CommandKind::Enchant) => match args.split_once(' ') {
                None => Candidates::resources(
                    input,
                    args,
                    players.iter().map(String::as_str).chain(["@s"]),
                ),
                Some((target, name)) if super::give::target_name(target) && !name.contains(' ') => {
                    Candidates::resources(
                        input,
                        name,
                        registry
                            .entries(crate::enchantments::REGISTRY)
                            .unwrap_or_default()
                            .iter()
                            .map(String::as_str),
                    )
                }
                _ => Candidates::default(),
            },
            Some(CommandKind::Difficulty) => {
                Candidates::prefix(input, args, DIFFICULTIES.map(|(name, _)| name))
            }
            Some(CommandKind::Give) => {
                let Ok((_, name)) = super::execute::target_prefix(args, true) else {
                    return suggest_targets(input, args, players);
                };
                if !args.ends_with(' ') && name.is_empty() {
                    suggest_targets(input, args, players)
                } else if name.contains('[') {
                    item_components(input, name, registry)
                } else if !name.contains([' ', '{']) {
                    suggest_items(input, name, registry, &[])
                } else {
                    Candidates::default()
                }
            }
            Some(CommandKind::GameRule) => match args.split_once(' ') {
                None => Candidates::prefix(
                    input,
                    args,
                    Rule::ALL
                        .iter()
                        .flat_map(|rule| [rule.id(), rule.identifier()]),
                ),
                Some((name, value))
                    if Rule::by_id(name).is_some_and(|rule| rule.bounds().is_none()) =>
                {
                    Candidates::prefix(input, value, ["true", "false"])
                }
                _ => Candidates::default(),
            },
            Some(CommandKind::GameMode) if args.contains(' ') => {
                let (mode, target) = args.split_once(' ').unwrap();
                if MODES.iter().any(|(name, _)| *name == mode) {
                    Candidates::resources(
                        input,
                        target,
                        players
                            .iter()
                            .map(String::as_str)
                            .chain(["@a", "@s", "@p", "@r"]),
                    )
                } else {
                    Candidates::default()
                }
            }
            Some(CommandKind::DefaultGameMode | CommandKind::GameMode) => {
                Candidates::prefix(input, args, MODES.iter().map(|&(name, _)| name))
            }
            Some(CommandKind::TimeSet | CommandKind::TimeQuery) => {
                self.suggest_time(input, args, registry)
            }
            Some(CommandKind::Stopwatch) => match args.split_once(' ') {
                None => Candidates::prefix(input, args, STOPWATCH_ACTIONS),
                Some(("query" | "restart" | "remove", name)) if !name.contains(' ') => {
                    Candidates::resources(input, name, ids.into_iter().map(String::as_str))
                }
                _ => Candidates::default(),
            },
            Some(CommandKind::List) => Candidates::prefix(input, args, ["uuids"]),
            Some(CommandKind::BanList) => Candidates::prefix(input, args, ["ips", "players"]),
            Some(CommandKind::Whitelist) if !args.contains(' ') => Candidates::prefix(
                input,
                args,
                ["on", "off", "add", "remove", "list", "reload"],
            ),
            Some(CommandKind::Place) => suggest_place(input, args),
            Some(CommandKind::Particle) => {
                let Ok((name, _, tail)) = super::particle::split(args) else {
                    return Candidates::default();
                };
                if name == args {
                    let ids = registry
                        .entries(crate::protocol::particle::REGISTRY)
                        .unwrap_or_default();
                    return Candidates::resources(input, name, ids.iter().map(String::as_str));
                }
                let Some(tail) = tail.strip_prefix(' ') else {
                    return Candidates::default();
                };
                let fields = tail.split(' ').collect::<Vec<_>>();
                let last = fields.last().copied().unwrap_or_default();
                match fields.len() {
                    1 | 4 => Candidates::prefix(input, last, ["~ ~ ~"]),
                    2 | 5 => Candidates::prefix(input, last, ["~ ~"]),
                    3 | 6 => Candidates::prefix(input, last, ["~"]),
                    9 => Candidates::prefix(input, last, ["force", "normal"]),
                    10 if matches!(fields[8], "force" | "normal") => {
                        Candidates::prefix(input, last, players.iter().map(String::as_str))
                    }
                    _ => Candidates::default(),
                }
            }
            Some(CommandKind::Random) => {
                let named = self.contains(CommandKind::RandomReset);
                match args.split(' ').collect::<Vec<_>>().as_slice() {
                    [p] if named => Candidates::prefix(input, p, ["value", "roll", "reset"]),
                    [p] => Candidates::prefix(input, p, ["value", "roll"]),
                    ["reset", p] if named => Candidates::prefix(input, p, ["*"]),
                    ["reset", _, _, p] | ["reset", _, _, _, p] if named => {
                        Candidates::prefix(input, p, ["false", "true"])
                    }
                    _ => Candidates::default(),
                }
            }
            Some(CommandKind::WorldBorder) => {
                let words: Vec<_> = args.split(' ').collect();
                match words.as_slice() {
                    [prefix] => Candidates::prefix(
                        input,
                        prefix,
                        ["add", "center", "damage", "get", "set", "warning"],
                    ),
                    ["damage", prefix] => Candidates::prefix(input, prefix, ["amount", "buffer"]),
                    ["warning", prefix] => Candidates::prefix(input, prefix, ["distance", "time"]),
                    ["center", x] => Candidates::prefix(input, x, ["~ ~"]),
                    ["center", _, z] => Candidates::prefix(input, z, ["~"]),
                    ["warning", "time", value] | ["set" | "add", _, value] => time_number(value)
                        .map_or_else(Candidates::default, |(_, suffix)| {
                            Candidates::prefix(input, suffix, ["d", "s", "t"])
                        }),
                    _ => Candidates::default(),
                }
            }
            Some(CommandKind::Weather) => match args.split_once(' ') {
                None => Candidates::prefix(input, args, WEATHER.map(|(name, _)| name)),
                Some((name, value)) if WEATHER.iter().any(|&(key, _)| key == name) => {
                    time_number(value).map_or_else(Candidates::default, |(_, unit)| {
                        Candidates::prefix(input, unit, ["d", "s", "t"])
                    })
                }
                _ => Candidates::default(),
            },
            Some(
                kind @ (CommandKind::Teleport
                | CommandKind::SetBlock
                | CommandKind::SetWorldSpawn
                | CommandKind::Summon
                | CommandKind::SpawnPoint),
            ) => {
                if kind == CommandKind::Teleport {
                    return suggest_teleport(input, args, players);
                }
                let args = if kind == CommandKind::SpawnPoint {
                    let Some((target, pos)) = args.split_once(' ') else {
                        return Candidates::resources(
                            input,
                            args,
                            players.iter().map(String::as_str).chain(["@a", "@s"]),
                        );
                    };
                    if !super::spawnpoint::target_name(target) {
                        return Candidates::default();
                    }
                    pos
                } else if kind == CommandKind::Summon {
                    let Some((name, pos)) = args.split_once(' ') else {
                        return Candidates::resources(
                            input,
                            args,
                            registry
                                .entries("minecraft:entity_type")
                                .unwrap_or_default()
                                .iter()
                                .map(String::as_str)
                                .filter(|id| crate::play::can_summon(id)),
                        );
                    };
                    if super::summon_entity(name, registry).is_none() {
                        return Candidates::default();
                    }
                    if pos.starts_with('^') {
                        let Some((x, y)) = pos.trim_end_matches(' ').split_once(' ') else {
                            let x = pos.trim_end_matches(' ');
                            if super::summon::local(&format!("{x} ^ ^")).is_err() {
                                return Candidates::default();
                            }
                            let values = [format!("{x} ^"), format!("{x} ^ ^")];
                            return Candidates::prefix(
                                input,
                                pos,
                                values.iter().map(String::as_str),
                            );
                        };
                        let value = format!("{x} {y} ^");
                        if y.contains(' ') || super::summon::local(&value).is_err() {
                            return Candidates::default();
                        }
                        return Candidates::prefix(input, pos, [value.as_str()]);
                    }
                    pos
                } else {
                    args
                };
                let block = matches!(
                    kind,
                    CommandKind::SetBlock | CommandKind::SpawnPoint | CommandKind::SetWorldSpawn
                );
                if kind == CommandKind::SetBlock
                    && args.splitn(4, ' ').nth(3).is_some()
                    && let Ok((_, state)) = coordinates(args, [0.; 3], true)
                {
                    if let Ok((raw, _, mode)) = block::input(state)
                        && (state.ends_with(' ') || !mode.is_empty())
                        && block::parse(raw, registry).is_ok()
                    {
                        return Candidates::prefix(
                            input,
                            mode,
                            ["replace", "destroy", "keep", "strict"],
                        );
                    }
                    return suggest_block(input, state, registry);
                }
                suggest_position(input, args, block)
            }
            _ => Candidates::default(),
        }
    }

    fn suggest_execute(
        self,
        input: &str,
        mut args: &str,
        registry: &RegistrySnapshot,
        players: &[String],
        dimensions: &[crate::level::BuiltinDimension],
    ) -> Candidates {
        const STEPS: &[&str] = &[
            "run",
            "as",
            "at",
            "in",
            "positioned",
            "rotated",
            "align",
            "anchored",
            "facing",
            "on",
            "summon",
            "if",
            "unless",
        ];
        for _ in 0..64 {
            let Some((step, rest)) = args.split_once(' ') else {
                return Candidates::prefix(input, args, STEPS.iter().copied());
            };
            if step == "run" {
                let rest = rest.strip_prefix("minecraft:").unwrap_or(rest);
                let Some((root, tail)) = rest.split_once(' ') else {
                    return Candidates::prefix(
                        input,
                        rest,
                        super::tree::ROOTS
                            .iter()
                            .copied()
                            .filter(|root| self.root_kind(root).is_some()),
                    );
                };
                if self.root_kind(root) == Some(CommandKind::Execute) {
                    args = tail;
                    continue;
                }
                if self.root_kind(root) == Some(CommandKind::Clone) {
                    return suggest_clone(input, tail, registry, dimensions);
                }
                let mut result = self.complete(
                    rest,
                    registry,
                    &[],
                    &[],
                    &[],
                    ScoreSuggestions {
                        players,
                        ..ScoreSuggestions::default()
                    },
                );
                result.start += input.len() - rest.len();
                return result;
            }
            let mut tail = args;
            if super::execute::context_prefix(&mut tail, registry).is_ok()
                && (!tail.is_empty() || args.ends_with(' '))
            {
                args = tail;
                continue;
            }
            return match step {
                "as" | "at" => suggest_targets(input, rest, players),
                "in" => {
                    Candidates::resources(input, rest, dimensions.iter().map(|level| level.id()))
                }
                "anchored" => Candidates::prefix(input, rest, ["eyes", "feet"]),
                "on" => Candidates::prefix(
                    input,
                    rest,
                    super::execute::RELATIONS.iter().map(|&(name, _)| name),
                ),
                "align" => {
                    Candidates::prefix(input, rest, ["x", "xy", "xyz", "xz", "y", "yz", "z"])
                }
                "positioned" | "rotated" if rest.starts_with("as ") => {
                    suggest_targets(input, &rest[3..], players)
                }
                "positioned" if rest.starts_with("over ") => Candidates::prefix(
                    input,
                    &rest[5..],
                    [
                        "motion_blocking",
                        "motion_blocking_no_leaves",
                        "ocean_floor",
                        "world_surface",
                    ],
                ),
                "positioned" | "facing" if rest.is_empty() => {
                    if step == "positioned" {
                        Candidates::prefix(input, rest, ["as", "over", "~ ~ ~", "^ ^ ^"])
                    } else {
                        Candidates::prefix(input, rest, ["entity", "~ ~ ~", "^ ^ ^"])
                    }
                }
                "positioned" => suggest_position(input, rest, false),
                "rotated" => Candidates::prefix(input, rest, ["as", "~", "~ ~"]),
                "facing" => suggest_facing(input, rest, players),
                "if" | "unless" => match rest.split_once(' ') {
                    None => Candidates::prefix(
                        input,
                        rest,
                        [
                            "biome",
                            "block",
                            "dimension",
                            "entity",
                            "items",
                            "loaded",
                            "predicate",
                            "score",
                        ],
                    ),
                    Some(("entity", target)) => suggest_targets(input, target, players),
                    Some(("dimension", dimension)) => Candidates::resources(
                        input,
                        dimension,
                        dimensions.iter().map(|level| level.id()),
                    ),
                    Some(("block", pos)) => {
                        if let Ok((_, filter)) = super::execute::BlockPosition::parse(pos)
                            && pos.splitn(4, ' ').nth(3).is_some()
                        {
                            suggest_filter(input, filter, registry)
                        } else {
                            suggest_position(input, pos, true)
                        }
                    }
                    Some(("score", score)) => match score.split(' ').collect::<Vec<_>>().as_slice()
                    {
                        [holder] => suggest_targets(input, holder, players),
                        [_, _, op] => {
                            Candidates::prefix(input, op, ["<", "<=", "=", ">=", ">", "matches"])
                        }
                        _ => Candidates::default(),
                    },
                    _ => Candidates::default(),
                },
                _ => Candidates::default(),
            };
        }
        Candidates::default()
    }

    fn suggest_time(self, input: &str, mut args: &str, registry: &RegistrySnapshot) -> Candidates {
        use crate::clocks::{CLOCKS, OVERWORLD, TIMELINES, WorldClocks};

        let clocks = registry.entries(CLOCKS).unwrap_or_default();
        let clock = if let Some(rest) = args.strip_prefix("of ") {
            let Some((clock, tail)) = rest.split_once(' ') else {
                return Candidates::resources(input, rest, clocks.iter().map(String::as_str));
            };
            let clock = super::block::qualified(clock);
            if !clocks.contains(&clock) {
                return Candidates::default();
            }
            args = tail;
            Some(clock)
        } else {
            None
        };
        let effective = clock.as_deref().unwrap_or(OVERWORLD);
        match args.split_once(' ') {
            None => Candidates::prefix(
                input,
                args,
                [
                    ("query", self.contains(CommandKind::TimeQuery)),
                    ("set", self.contains(CommandKind::TimeSet)),
                    ("add", self.contains(CommandKind::TimeSet)),
                    ("pause", self.contains(CommandKind::TimeSet)),
                    ("resume", self.contains(CommandKind::TimeSet)),
                    ("rate", self.contains(CommandKind::TimeSet)),
                    ("of", clock.is_none()),
                ]
                .into_iter()
                .filter_map(|(name, enabled)| enabled.then_some(name)),
            ),
            Some(("query", value)) if self.contains(CommandKind::TimeQuery) => {
                let definitions = WorldClocks::from_registry(registry).ok();
                let valid = |id: &str| {
                    definitions
                        .as_ref()
                        .is_some_and(|clocks| clocks.clock_timeline(effective, id).is_ok())
                };
                if let Some((id, rest)) = value.split_once(' ') {
                    if valid(id) {
                        Candidates::prefix(input, rest, ["repetition"])
                    } else {
                        Candidates::default()
                    }
                } else {
                    let timelines = registry
                        .entries(TIMELINES)
                        .unwrap_or_default()
                        .iter()
                        .map(String::as_str)
                        .filter(|id| valid(id));
                    let mut candidates = Candidates::resources(input, value, timelines);
                    candidates.values.extend(
                        Candidates::prefix(
                            input,
                            value,
                            ["time"]
                                .into_iter()
                                .chain(clock.is_none().then_some("gametime")),
                        )
                        .values,
                    );
                    candidates
                }
            }
            Some((action @ ("set" | "add"), value)) if self.contains(CommandKind::TimeSet) => {
                if let Some((_, unit)) = time_number(value) {
                    Candidates::prefix(input, unit, ["d", "s", "t"])
                } else if action == "set" {
                    let definitions = WorldClocks::from_registry(registry).ok();
                    let markers = definitions
                        .as_ref()
                        .and_then(|clocks| clocks.command_markers(effective).ok());
                    Candidates::resources(input, value, markers.into_iter().flatten())
                } else {
                    Candidates::default()
                }
            }
            _ => Candidates::default(),
        }
    }
}

fn suggest_place(input: &str, args: &str) -> Candidates {
    let Some((branch, args)) = args.split_once(' ') else {
        return Candidates::prefix(input, args, ["feature", "jigsaw", "structure", "template"]);
    };
    let Some((_, mut tail)) = args.split_once(' ') else {
        let Ok(names) = crate::terrain::place::names(branch) else {
            return Candidates::default();
        };
        return Candidates::resources(input, args, names.iter().map(String::as_str));
    };
    if branch == "jigsaw" {
        let Some(pos) = tail.splitn(3, ' ').nth(2) else {
            return Candidates::default();
        };
        tail = pos;
    }
    let Some(options) = tail.splitn(4, ' ').nth(3) else {
        return suggest_position(input, tail, true);
    };
    if branch != "template" {
        return Candidates::default();
    }
    match options.split(' ').collect::<Vec<_>>().as_slice() {
        [prefix] => Candidates::prefix(input, prefix, super::place::ROTATIONS),
        [_, prefix] => Candidates::prefix(input, prefix, super::place::MIRRORS),
        [_, _, _, _, prefix] => Candidates::prefix(input, prefix, ["strict"]),
        _ => Candidates::default(),
    }
}

fn suggest_view(input: &str, mut args: &str, kind: CommandKind, players: &[String]) -> Candidates {
    let entity = |word: &str| {
        Candidates::resources(
            input,
            word,
            players
                .iter()
                .map(String::as_str)
                .chain(["@a", "@e", "@s", "@n", "@p", "@r"]),
        )
    };
    if kind == CommandKind::PostEffect {
        return match args.split_once(' ') {
            None => Candidates::prefix(input, args, ["add", "clear", "list", "remove"]),
            Some(("add" | "clear" | "list" | "remove", word)) if !word.contains(' ') => {
                entity(word)
            }
            _ => Candidates::default(),
        };
    }
    if kind == CommandKind::Waypoint {
        match args.split_once(' ') {
            None => return Candidates::prefix(input, args, ["list", "modify"]),
            Some(("modify", rest)) => args = rest,
            _ => return Candidates::default(),
        }
    }
    if !args.contains(' ') {
        return entity(args);
    }
    if super::data::Selector::read_entities(&mut args, kind == CommandKind::Swing).is_err() {
        return Candidates::default();
    }
    match kind {
        CommandKind::Spectate if !args.contains(' ') => entity(args),
        CommandKind::Ride => match args.split_once(' ') {
            None => Candidates::prefix(input, args, ["mount", "dismount"]),
            Some(("mount", value)) if !value.contains(' ') => entity(value),
            _ => Candidates::default(),
        },
        CommandKind::Waypoint => match args.split_once(' ') {
            None => Candidates::prefix(input, args, ["color", "style"]),
            Some(("color", value)) if !value.contains(' ') => Candidates::resources(
                input,
                value,
                TEAM_COLORS.into_iter().chain(["hex", "reset"]),
            ),
            Some(("color", value)) if value.starts_with("hex ") => {
                Candidates::prefix(input, &value[4..], ["F00", "FF0000"])
            }
            Some(("style", value)) => Candidates::prefix(input, value, ["set", "reset"]),
            _ => Candidates::default(),
        },
        CommandKind::Rotate => match args.split_once(' ') {
            None => Candidates::prefix(input, args, ["facing"]),
            Some(("facing", word)) if !word.contains(' ') => {
                Candidates::prefix(input, word, ["entity"])
            }
            Some(("facing", word)) => {
                let Some(mut tail) = word.strip_prefix("entity ") else {
                    return Candidates::default();
                };
                if !tail.contains(' ') {
                    return entity(tail);
                }
                if super::data::Selector::read(&mut tail).is_ok() {
                    Candidates::prefix(input, tail, ["eyes", "feet"])
                } else {
                    Candidates::default()
                }
            }
            _ => Candidates::default(),
        },
        CommandKind::Swing => match args.split_once(' ') {
            None => Candidates::prefix(input, args, ["mainhand", "offhand"]),
            Some(("mainhand" | "offhand", value)) => match value.split_once(' ') {
                None => Candidates::prefix(input, value, super::view::ANIMATIONS),
                Some((name, duration)) if super::view::ANIMATIONS.contains(&name) => {
                    time_number(duration).map_or_else(Candidates::default, |(_, unit)| {
                        Candidates::prefix(input, unit, ["d", "s", "t"])
                    })
                }
                _ => Candidates::default(),
            },
            _ => Candidates::default(),
        },
        _ => Candidates::default(),
    }
}

fn suggest_regionbar(input: &str, root: &str, args: &str, players: &[String]) -> Candidates {
    use super::regionbar::{PLACEMENTS, TYPES};
    let args = if root == "canvas" {
        match args.split_once(' ') {
            None => return Candidates::prefix(input, args, ["regionbar"]),
            Some(("regionbar", rest)) => rest,
            _ => return Candidates::default(),
        }
    } else {
        args
    };
    // Canvas calls builder.suggest on both words without filtering by
    // prefix. SuggestionsBuilder itself removes the exact current word.
    let Some((kind, rest)) = args.split_once(' ') else {
        return Candidates::at(input, args, TYPES);
    };
    if !team::word(kind) {
        return Candidates::default();
    }
    match rest.split_once(' ') {
        None => Candidates::resources(
            input,
            rest,
            players.iter().map(String::as_str).chain(["@a", "@s"]),
        ),
        Some((target, value)) if super::spawnpoint::target_name(target) && !value.contains(' ') => {
            Candidates::at(input, value, PLACEMENTS)
        }
        _ => Candidates::default(),
    }
}

fn suggest_bossbar<'a>(
    input: &str,
    args: &str,
    ids: impl IntoIterator<Item = &'a String>,
    players: &[String],
) -> Candidates {
    use crate::protocol::boss::{Color, Overlay};
    let Some((action, rest)) = args.split_once(' ') else {
        return Candidates::prefix(input, args, bossbar::ACTIONS);
    };
    if !matches!(action, "remove" | "get" | "set") {
        return Candidates::default();
    }
    let Some((id, rest)) = rest.split_once(' ') else {
        return Candidates::resources(input, rest, ids.into_iter().map(String::as_str));
    };
    if super::stopwatch_id(id).is_none() {
        return Candidates::default();
    }
    match (action, rest.split_once(' ')) {
        ("get", None) => Candidates::prefix(input, rest, bossbar::QUERIES),
        ("set", None) => Candidates::prefix(input, rest, bossbar::OPTIONS),
        ("set", Some(("color", value))) => {
            Candidates::prefix(input, value, Color::ALL.map(Color::name))
        }
        ("set", Some(("style", value))) => {
            Candidates::prefix(input, value, Overlay::ALL.map(Overlay::name))
        }
        ("set", Some(("visible", value))) => Candidates::prefix(input, value, ["true", "false"]),
        ("set", Some(("players", value))) => Candidates::resources(
            input,
            value,
            players.iter().map(String::as_str).chain(["@a", "@s"]),
        ),
        _ => Candidates::default(),
    }
}

fn suggest_effect(
    input: &str,
    args: &str,
    players: &[String],
    registry: &RegistrySnapshot,
) -> Candidates {
    let Some((op, rest)) = args.split_once(' ') else {
        return Candidates::prefix(input, args, ["clear", "give"]);
    };
    if !matches!(op, "clear" | "give") {
        return Candidates::default();
    }
    let Some((target, rest)) = rest.split_once(' ') else {
        return Candidates::resources(
            input,
            rest,
            players.iter().map(String::as_str).chain(["@a", "@s"]),
        );
    };
    if !super::spawnpoint::target_name(target) {
        return Candidates::default();
    }
    let Some((name, rest)) = rest.split_once(' ') else {
        return Candidates::resources(
            input,
            rest,
            registry
                .entries(effect::REGISTRY)
                .unwrap_or_default()
                .iter()
                .map(String::as_str),
        );
    };
    if op != "give" || effect::id(name, registry).is_err() {
        return Candidates::default();
    }
    let Some((duration, rest)) = rest.split_once(' ') else {
        return Candidates::prefix(input, rest, ["infinite"]);
    };
    if effect::seconds(duration).is_ok()
        && let Some((amp, flag)) = rest.split_once(' ')
        && effect::amplifier(amp).is_ok()
    {
        return Candidates::prefix(input, flag, ["true", "false"]);
    }
    Candidates::default()
}

fn item_components(input: &str, raw: &str, registry: &RegistrySnapshot) -> Candidates {
    let Some((item, mut remaining)) = raw.split_once('[') else {
        return Candidates::default();
    };
    if !matches!(clear::predicate(item, registry), Ok(Some(id)) if !id.starts_with('#')) {
        return Candidates::default();
    }
    let mut seen = Vec::new();
    for _ in 0..16 {
        remaining = remaining.trim_start();
        if let Some(raw_key) = remaining.strip_prefix('!') {
            use crate::consumption::custom::removal;
            let end = raw_key.find([',', ']']).unwrap_or(raw_key.len());
            let key = block::qualified(raw_key[..end].trim_end());
            if removal::key(&key).is_none() || seen.contains(&key) {
                let keys = registry
                    .entries("minecraft:data_component_type")
                    .unwrap_or_default()
                    .iter()
                    .filter(|name| removal::key(name).is_some() && !seen.contains(name))
                    .map(String::as_str);
                return Candidates::resources(input, raw_key, keys);
            }
            seen.push(key);
            if end == raw_key.len() {
                return Candidates::at(input, "", [",", "]"]);
            }
            let Some(next) = raw_key[end..].strip_prefix(',') else {
                return Candidates::default();
            };
            remaining = next;
            continue;
        }
        let Some((name, value)) = remaining.split_once('=') else {
            let name = block::qualified(remaining.trim_end());
            if super::give::components::supported(&name) && !seen.contains(&name) {
                return Candidates::at(input, "", ["="]);
            }
            let names = registry
                .entries("minecraft:data_component_type")
                .unwrap_or_default()
                .iter()
                .filter(|name| super::give::components::supported(name) && !seen.contains(name))
                .map(String::as_str);
            let mut candidates = Candidates::resources(input, remaining, names);
            for value in &mut candidates.values {
                value.push('=');
            }
            if remaining.is_empty() {
                candidates.values.push("!".into());
            }
            if remaining.is_empty() && seen.is_empty() {
                candidates.values.push("]".into());
            }
            return candidates;
        };
        let name = block::qualified(name.trim_end());
        if !super::give::components::supported(&name) || seen.contains(&name) {
            return Candidates::default();
        }
        seen.push(name);
        let Ok((_, suffix)) = crate::nbt::snbt::prefix(value) else {
            return Candidates::default();
        };
        let suffix = suffix.trim_start();
        if suffix.is_empty() {
            return Candidates::at(input, "", [",", "]"]);
        }
        let Some(next) = suffix.strip_prefix(',') else {
            return Candidates::default();
        };
        remaining = next;
    }
    Candidates::default()
}

fn suggest_clear(
    input: &str,
    args: &str,
    players: &[String],
    registry: &RegistrySnapshot,
) -> Candidates {
    let Some((target, raw)) = args.split_once(' ') else {
        return Candidates::resources(
            input,
            args,
            players.iter().map(String::as_str).chain(["@s"]),
        );
    };
    if !super::give::target_name(target) {
        return Candidates::default();
    }
    if let Some((base, raw_term)) = raw.split_once('[') {
        if clear::predicate(base, registry).is_err() {
            return Candidates::default();
        }
        let term = raw_term.trim_start();
        if term.is_empty() {
            return Candidates::at(
                input,
                "",
                ["]", "!", "minecraft:count"].into_iter().chain(
                    crate::components::BUILTIN_TYPES.iter().filter(|ty| ty.persistent).map(|ty| ty.id),
                ),
            );
        }
        let key = term.strip_prefix('!').unwrap_or(term).trim_start();
        if key.is_empty() || key.chars().all(|ch| {
            ch.is_ascii_lowercase() || ch.is_ascii_digit() || matches!(ch, '_' | ':' | '/' | '.' | '-')
        }) {
            let full = block::qualified(key);
            if full == "minecraft:count"
                || crate::components::builtin_type(&full).is_some_and(|ty| ty.persistent)
            {
                return Candidates::at(input, "", ["=", "~", ",", "|", "]"]);
            }
            return Candidates::resources(input, key, std::iter::once("minecraft:count").chain(
                crate::components::BUILTIN_TYPES.iter().filter(|ty| ty.persistent).map(|ty| ty.id),
            ));
        }
        return Candidates::default();
    }
    if raw.contains(' ') {
        return Candidates::default();
    }
    if let Some(tag) = raw.strip_prefix('#') {
        let Ok(tags) = registry.selected_tag_ids(|table, _| table == clear::ITEMS) else {
            return Candidates::default();
        };
        if tags.contains_key(&(clear::ITEMS, block::qualified(tag).as_str())) {
            return Candidates::at(input, "", ["["]);
        }
        // Tag lookup starts after '#', so the replacement leaves it intact.
        return Candidates::resources(input, tag, tags.into_keys().map(|(_, key)| key));
    }
    suggest_items(input, raw, registry, &["#", "*"])
}

// Both ItemArgument and ItemPredicateArgument offer '[' when the item
// resolves exactly. Only the predicate grammar also accepts '#' and '*'.
fn suggest_items(
    input: &str,
    raw: &str,
    registry: &RegistrySnapshot,
    extra: &[&str],
) -> Candidates {
    if extra.contains(&raw)
        || registry
            .id(clear::ITEMS, &block::qualified(raw))
            .is_some_and(|id| clear::enabled(registry, id))
    {
        return Candidates::at(input, "", ["["]);
    }
    let names = registry
        .entries(clear::ITEMS)
        .unwrap_or_default()
        .iter()
        .enumerate()
        .filter(|(id, _)| clear::enabled(registry, *id as u32))
        .map(|(_, name)| name.as_str());
    Candidates::resources(input, raw, names.chain(extra.iter().copied()))
}

fn suggest_experience(input: &str, args: &str, players: &[String]) -> Candidates {
    let Some((action, args)) = args.split_once(' ') else {
        return Candidates::prefix(input, args, experience::ACTIONS);
    };
    if !experience::ACTIONS.contains(&action) {
        return Candidates::default();
    }
    let Some((target, args)) = args.split_once(' ') else {
        return Candidates::resources(
            input,
            args,
            players.iter().map(String::as_str).chain(["@s"]),
        );
    };
    if !super::give::target_name(target) {
        return Candidates::default();
    }
    let unit = if action == "query" {
        args
    } else if let Some((amount, unit)) = args.split_once(' ')
        && experience::amount(action, amount).is_some()
    {
        unit
    } else {
        return Candidates::default();
    };
    Candidates::prefix(input, unit, experience::UNITS)
}

fn suggest_scoreboard(
    input: &str,
    args: &str,
    names: ScoreSuggestions<'_>,
    registry: &RegistrySnapshot,
) -> Candidates {
    // ObjectiveArgument suggests all names, even for getWritableObjective.
    let objectives = |part: &str| {
        Candidates::resources(input, part, names.objectives.iter().map(String::as_str))
    };
    let players = |part: &str| {
        Candidates::resources(
            input,
            part,
            names.players.iter().map(String::as_str).chain(["@s"]),
        )
    };
    let fields: Vec<_> = args.splitn(7, ' ').collect();
    match fields.as_slice() {
        [group] => Candidates::prefix(input, group, ["objectives", "players"]),
        ["objectives", action] => Candidates::prefix(input, action, scoreboard::OBJECTIVES),
        ["players", action] => Candidates::prefix(input, action, scoreboard::PLAYERS),
        ["objectives", "add", name, criterion] if team::word(name) => {
            // ObjectiveCriteriaArgument uses suggest(String), not the
            // resource variant. A colon does not start another word.
            let builtins = scoreboard::CRITERIA.iter().map(|(name, _)| name.as_str());
            let stats = registry
                .statistic_criteria()
                .iter()
                .map(String::as_str)
                .filter(|name| *name != *criterion && matches_component(name, criterion))
                .take(MAX_SUGGESTIONS);
            Candidates::at(
                input,
                criterion,
                builtins
                    .filter(|name| matches_component(name, criterion))
                    .chain(stats),
            )
        }
        ["objectives", "setdisplay", part] => {
            let teams = TEAM_COLORS.map(|color| format!("sidebar.team.{color}"));
            Candidates::resources(
                input,
                part,
                ["list", "sidebar", "below_name"]
                    .into_iter()
                    .chain(teams.iter().map(String::as_str)),
            )
        }
        ["objectives", "setdisplay", slot, part] if scoreboard::slot(slot) => objectives(part),
        ["objectives", "remove", part] => objectives(part),
        ["players", action, part] if scoreboard::PLAYERS.contains(action) => players(part),
        ["players", "enable", holder, part] if scoreboard::holder(holder) => {
            Candidates::resources(input, part, names.enable.iter().map(String::as_str))
        }
        [
            "players",
            "get" | "set" | "add" | "remove" | "reset" | "operation",
            holder,
            part,
        ] if scoreboard::holder(holder) => objectives(part),
        ["players", "operation", target, name, tail @ ..]
            if scoreboard::holder(target) && team::word(name) =>
        {
            use scoreboard::ScoreOperation;
            match tail {
                [part] => {
                    Candidates::prefix(input, part, ScoreOperation::ALL.map(ScoreOperation::symbol))
                }
                [symbol, part] if ScoreOperation::parse(symbol).is_some() => players(part),
                [symbol, source, part]
                    if ScoreOperation::parse(symbol).is_some() && scoreboard::holder(source) =>
                {
                    objectives(part)
                }
                _ => Candidates::default(),
            }
        }
        _ => Candidates::default(),
    }
}

fn suggest_team(input: &str, args: &str, teams: &[String], players: &[String]) -> Candidates {
    let Some((action, rest)) = args.split_once(' ') else {
        return Candidates::prefix(input, args, team::ACTIONS);
    };
    let members = |part: &str| {
        Candidates::resources(
            input,
            part,
            players.iter().map(String::as_str).chain(["@s"]),
        )
    };
    if action == "leave" {
        return members(rest);
    }
    let Some((name, extra)) = rest.split_once(' ') else {
        if matches!(action, "list" | "join" | "remove" | "modify") {
            return Candidates::resources(input, rest, teams.iter().map(String::as_str));
        }
        return Candidates::default();
    };
    if !team::word(name) {
        return Candidates::default();
    }
    match action {
        "join" => members(extra),
        "modify" => match extra.split_once(' ') {
            None => Candidates::prefix(input, extra, team::OPTIONS),
            Some(("color", value)) => {
                Candidates::resources(input, value, TEAM_COLORS.into_iter().chain(["reset"]))
            }
            Some(("friendlyFire" | "seeFriendlyInvisibles", value)) => {
                Candidates::prefix(input, value, ["true", "false"])
            }
            Some(("nametagVisibility" | "deathMessageVisibility", value)) => {
                Candidates::prefix(input, value, TEAM_VISIBILITY)
            }
            Some(("collisionRule", value)) => Candidates::prefix(input, value, TEAM_COLLISION),
            _ => Candidates::default(),
        },
        _ => Candidates::default(),
    }
}

fn suggest_advancement(
    input: &str,
    args: &str,
    players: &[String],
    catalog: Option<&crate::advancements::Advancements>,
) -> Candidates {
    let Some((action, rest)) = args.split_once(' ') else {
        return Candidates::prefix(input, args, ["grant", "revoke"]);
    };
    if !matches!(action, "grant" | "revoke") {
        return Candidates::default();
    }
    let Some((target, rest)) = rest.split_once(' ') else {
        return Candidates::resources(
            input,
            rest,
            players.iter().map(String::as_str).chain(["@a", "@s"]),
        );
    };
    if !super::spawnpoint::target_name(target) {
        return Candidates::default();
    }
    let Some((mode, rest)) = rest.split_once(' ') else {
        return Candidates::prefix(input, rest, super::advancement::MODES);
    };
    let Some(catalog) = catalog else {
        return Candidates::default();
    };
    if !matches!(mode, "only" | "from" | "until" | "through") {
        return Candidates::default();
    }
    let Some((name, tail)) = rest.split_once(' ') else {
        return Candidates::resources(input, rest, catalog.definitions().map(|d| d.id.as_str()));
    };
    if mode == "only"
        && let Some(id) = super::stopwatch_id(name)
        && let Some(definition) = catalog.get(&id)
    {
        return Candidates::at(
            input,
            tail,
            definition
                .criteria
                .iter()
                .map(String::as_str)
                .filter(|name| matches_component(name, tail)),
        );
    }
    Candidates::default()
}

fn suggest_sound(
    input: &str,
    args: &str,
    players: &[String],
    registry: &RegistrySnapshot,
    play: bool,
) -> Candidates {
    let sounds = |value: &str| {
        Candidates::resources(
            input,
            value,
            registry
                .entries("minecraft:sound_event")
                .unwrap_or_default()
                .iter()
                .map(String::as_str),
        )
    };
    let names = |value: &str| {
        Candidates::resources(
            input,
            value,
            players.iter().map(String::as_str).chain(["@a", "@s"]),
        )
    };
    let Some((first, rest)) = args.split_once(' ') else {
        return if play { sounds(args) } else { names(args) };
    };
    let valid = if play {
        !first.is_empty() && super::stopwatch_id(first).is_some()
    } else {
        super::spawnpoint::target_name(first)
    };
    if !valid {
        return Candidates::default();
    }
    let Some((channel, rest)) = rest.split_once(' ') else {
        return Candidates::prefix(
            input,
            rest,
            super::sound::SOURCES
                .into_iter()
                .chain((!play).then_some("*")),
        );
    };
    if !super::sound::SOURCES.contains(&channel) && (play || channel != "*") {
        return Candidates::default();
    }
    if !play {
        return sounds(rest);
    }
    let Some((target, pos)) = rest.split_once(' ') else {
        return names(rest);
    };
    if !super::spawnpoint::target_name(target) {
        return Candidates::default();
    }
    suggest_position(input, pos, false)
}

fn suggest_title(input: &str, args: &str, players: &[String]) -> Candidates {
    let Some((target, rest)) = args.split_once(' ') else {
        return Candidates::resources(
            input,
            args,
            players.iter().map(String::as_str).chain(["@a", "@s"]),
        );
    };
    if !super::spawnpoint::target_name(target) {
        return Candidates::default();
    }
    let Some((action, times)) = rest.split_once(' ') else {
        return Candidates::prefix(input, rest, super::title::ACTIONS);
    };
    if action == "times" {
        let mut fields = times.split(' ').peekable();
        for _ in 0..3 {
            let Some(value) = fields.next() else {
                break;
            };
            if fields.peek().is_none()
                && let Some((_, unit)) = time_number(value)
            {
                return Candidates::prefix(input, unit, ["d", "s", "t"]);
            }
            if super::title::ticks(value).is_err() {
                break;
            }
        }
    }
    Candidates::default()
}

fn suggest_recipe<'a>(
    input: &str,
    args: &str,
    players: &[String],
    recipes: impl Iterator<Item = &'a str>,
) -> Candidates {
    let Some((action, rest)) = args.split_once(' ') else {
        return Candidates::prefix(input, args, ["give", "take"]);
    };
    if !matches!(action, "give" | "take") {
        return Candidates::default();
    }
    let Some((target, key)) = rest.split_once(' ') else {
        return Candidates::resources(
            input,
            rest,
            players.iter().map(String::as_str).chain(["@a", "@s"]),
        );
    };
    if !super::spawnpoint::target_name(target) {
        return Candidates::default();
    }
    Candidates::resources(input, key, recipes.chain(["*"]))
}

fn single_entity(
    input: &str,
    prefix: &str,
    players: &[String],
    registry: &RegistrySnapshot,
) -> Candidates {
    if let Some((_, options)) = prefix.split_once('[')
        && prefix.starts_with('@')
        && !options.contains(']')
    {
        let option = options.rsplit(',').next().unwrap_or_default();
        if let Some(id) = option.strip_prefix("type=") {
            return Candidates::resources(
                input,
                id.strip_prefix('!').unwrap_or(id),
                registry
                    .entries("minecraft:entity_type")
                    .unwrap_or_default()
                    .iter()
                    .map(String::as_str)
                    .filter(|id| *id == "minecraft:player" || crate::play::can_summon(id)),
            );
        }
        if let Some(sort) = option.strip_prefix("sort=") {
            return Candidates::prefix(input, sort, ["nearest", "furthest", "arbitrary"]);
        }
        return Candidates::prefix(
            input,
            option,
            [
                "type=",
                "name=",
                "distance=",
                "limit=1",
                "sort=",
                "x=",
                "y=",
                "z=",
            ],
        );
    }
    Candidates::prefix(
        input,
        prefix,
        players
            .iter()
            .map(String::as_str)
            .chain(["@s", "@p", "@n", "@e[limit=1]"]),
    )
}

fn suggest_attributes(
    input: &str,
    args: &str,
    players: &[String],
    registry: &RegistrySnapshot,
    lookup: impl FnOnce(super::data::Selector, crate::attributes::Key) -> Vec<String>,
) -> Candidates {
    use crate::attributes::{Key, OPERATIONS, REGISTRY};
    let mut rest = args;
    let Ok(target) = super::data::Selector::read(&mut rest) else {
        return single_entity(input, args, players, registry);
    };
    if rest.is_empty() && !input.ends_with(' ') {
        return single_entity(input, args, players, registry);
    }
    let Some((attribute, tail)) = rest.split_once(' ') else {
        return Candidates::resources(
            input,
            rest,
            registry
                .entries(REGISTRY)
                .unwrap_or_default()
                .iter()
                .map(String::as_str)
                .filter(|id| Key::parse(id).is_some()),
        );
    };
    let Some(key) = Key::parse(attribute) else {
        return Candidates::default();
    };
    let words = tail.split(' ').collect::<Vec<_>>();
    match words.as_slice() {
        [head] => Candidates::prefix(input, head, ["get", "base", "modifier"]),
        ["base", tail] => Candidates::prefix(input, tail, ["get", "set", "reset"]),
        ["modifier", tail] => Candidates::prefix(input, tail, ["add", "remove", "value"]),
        ["modifier", "value", tail] => Candidates::prefix(input, tail, ["get"]),
        ["modifier", "add", _, _, tail] => Candidates::prefix(input, tail, OPERATIONS),
        ["modifier", "remove", tail] | ["modifier", "value", "get", tail] => {
            Candidates::resources(input, tail, lookup(target, key).iter().map(String::as_str))
        }
        _ => Candidates::default(),
    }
}

fn suggest_loot(
    input: &str,
    args: &str,
    players: &[String],
    registry: &RegistrySnapshot,
) -> Candidates {
    use super::{data::Selector, fill::BlockPosition, item::Slots, loot};
    let Some((dest, mut tail)) = args.split_once(' ') else {
        return Candidates::prefix(input, args, loot::DESTINATIONS);
    };
    let kind = if dest == "replace" {
        let Some((kind, rest)) = tail.split_once(' ') else {
            return Candidates::prefix(input, tail, ["entity", "block"]);
        };
        tail = rest;
        kind
    } else {
        dest
    };
    match kind {
        "entity" | "give" => {
            let before = tail;
            if Selector::read_entities(&mut tail, true).is_err()
                || (tail.is_empty() && !input.ends_with(' '))
            {
                return single_entity(input, before, players, registry);
            }
        }
        "spawn" | "block" | "insert" => {
            let block = kind != "spawn";
            let rest = if block {
                BlockPosition::parse(tail).ok().map(|p| p.1)
            } else {
                super::particle::Point::parse(tail, [0.; 3], true)
                    .ok()
                    .map(|p| p.1)
            };
            match rest {
                Some(rest) if !rest.is_empty() || input.ends_with(' ') => tail = rest.trim_start(),
                _ => return suggest_position(input, tail, block),
            }
        }
        _ => return Candidates::default(),
    }
    if dest == "replace" {
        let Some((slot, rest)) = tail.split_once(' ') else {
            let names = super::item::names()
                .filter(|s| !s.ends_with('*'))
                .collect::<Vec<_>>();
            return Candidates::resources(input, tail, names.iter().map(String::as_str));
        };
        if !Slots::parse(slot).is_ok_and(|s| s.ids.len() == 1) {
            return Candidates::default();
        }
        tail = match rest.split_once(' ') {
            Some((count, rest)) if count.parse::<u32>().is_ok() => rest,
            _ => rest,
        };
    }
    let Some((source, mut tail)) = tail.split_once(' ') else {
        return Candidates::prefix(input, tail, loot::SOURCES);
    };
    match source {
        "kill" => return single_entity(input, tail, players, registry),
        "fish" | "loot" => {
            let Some((_, rest)) = tail.split_once(' ') else {
                let names = loot::tables().collect::<Vec<_>>();
                return Candidates::resources(input, tail, names.iter().map(String::as_str));
            };
            if source == "loot" {
                return Candidates::default();
            }
            tail = rest;
        }
        "mine" => {}
        _ => return Candidates::default(),
    }
    match BlockPosition::parse(tail) {
        Ok((_, tool)) if !tool.is_empty() || input.ends_with(' ') => {
            let tool = tool.trim_start();
            if tool.contains('[') {
                item_components(input, tool, registry)
            } else {
                suggest_items(input, tool, registry, &["mainhand", "offhand"])
            }
        }
        _ => suggest_position(input, tail, true),
    }
}

fn suggest_item_command(
    input: &str,
    args: &str,
    players: &[String],
    registry: &RegistrySnapshot,
) -> Candidates {
    let Some((action, mut rest)) = args.split_once(' ') else {
        return Candidates::prefix(input, args, super::item::ACTIONS);
    };
    if !super::item::ACTIONS.contains(&action) {
        return Candidates::default();
    }
    for source in [false, true] {
        let Some((kind, target)) = rest.split_once(' ') else {
            return Candidates::prefix(input, rest, ["entity", "block"]);
        };
        rest = match kind {
            "block" => match super::fill::BlockPosition::parse(target) {
                Ok((_, tail)) if !tail.is_empty() || input.ends_with(' ') => tail.trim_start(),
                _ => return suggest_position(input, target, true),
            },
            "entity" => {
                let mut suffix = target;
                if super::data::Selector::read_entities(&mut suffix, true).is_err()
                    || (suffix.is_empty() && !input.ends_with(' '))
                {
                    if target.contains('[') {
                        return single_entity(input, target, players, registry);
                    }
                    return Candidates::prefix(
                        input,
                        target,
                        players
                            .iter()
                            .map(String::as_str)
                            .chain(["@s", "@a", "@p", "@e", "@n"]),
                    );
                }
                suffix
            }
            _ => return Candidates::default(),
        };
        let Some((slot, tail)) = rest.split_once(' ') else {
            let names = super::item::names().collect::<Vec<_>>();
            return Candidates::resources(input, rest, names.iter().map(String::as_str));
        };
        if super::item::Slots::parse(slot).is_err() || source || action == "modify" {
            return Candidates::default();
        }
        let Some((mode, tail)) = tail.split_once(' ') else {
            return Candidates::prefix(input, tail, ["from", "with"]);
        };
        match mode {
            "from" => rest = tail,
            "with" if tail.contains('[') => return item_components(input, tail, registry),
            "with" if !tail.contains(' ') => return suggest_items(input, tail, registry, &[]),
            _ => return Candidates::default(),
        }
    }
    Candidates::default()
}

fn suggest_data(
    input: &str,
    args: &str,
    ids: &[String],
    players: &[String],
    registry: &RegistrySnapshot,
) -> Candidates {
    let names = |kind: &str, prefix: &str| match kind {
        "storage" => Candidates::resources(input, prefix, ids.iter().map(String::as_str)),
        "entity" => single_entity(input, prefix, players, registry),
        _ => Candidates::default(),
    };
    let Some((action, rest)) = args.split_once(' ') else {
        return Candidates::prefix(input, args, ["get", "merge", "modify", "remove"]);
    };
    if !matches!(action, "get" | "merge" | "modify" | "remove") {
        return Candidates::default();
    }
    let Some((kind, rest)) = rest.split_once(' ') else {
        return Candidates::prefix(input, rest, ["entity", "block", "storage"]);
    };
    let rest = match kind {
        "block" => match coordinates(rest, [0.; 3], true) {
            Ok((_, tail)) if !tail.is_empty() || input.ends_with(' ') => tail,
            _ => return suggest_position(input, rest, true),
        },
        "entity" | "storage" => match rest.split_once(' ') {
            Some((_, tail)) => tail,
            None => return names(kind, rest),
        },
        _ => return Candidates::default(),
    };
    if action != "modify" {
        return Candidates::default();
    }
    let Some(rest) = super::data::path_tail(rest) else {
        return Candidates::default();
    };
    if rest.is_empty() && !input.ends_with(' ') {
        return Candidates::default();
    }
    let Some((op, rest)) = rest.split_once(' ') else {
        return Candidates::prefix(input, rest, ["insert", "prepend", "append", "set", "merge"]);
    };
    let rest = match op {
        "insert" => match rest.split_once(' ') {
            Some((i, rest)) if i.parse::<i32>().is_ok() => rest,
            _ => return Candidates::default(),
        },
        "prepend" | "append" | "set" | "merge" => rest,
        _ => return Candidates::default(),
    };
    let Some((source, rest)) = rest.split_once(' ') else {
        return Candidates::prefix(input, rest, ["from", "string", "value"]);
    };
    if !matches!(source, "from" | "string") {
        return Candidates::default();
    }
    let Some((kind, rest)) = rest.split_once(' ') else {
        return Candidates::prefix(input, rest, ["entity", "block", "storage"]);
    };
    if kind == "block" {
        return suggest_position(input, rest, true);
    }
    if !rest.contains(' ') {
        return names(kind, rest);
    }
    Candidates::default()
}

fn suggest_filter(input: &str, filter: &str, registry: &RegistrySnapshot) -> Candidates {
    if let Some(tag) = filter.strip_prefix('#') {
        let Ok(tags) = registry.selected_tag_ids(|table, _| table == "minecraft:block") else {
            return Candidates::default();
        };
        if tags.contains_key(&("minecraft:block", block::qualified(tag).as_str())) {
            return Candidates::at(input, "", ["["]);
        }
        return Candidates::resources(input, tag, tags.into_keys().map(|(_, key)| key));
    }
    let mut out = suggest_block(input, filter, registry);
    if filter.is_empty() {
        out.values.push("#".into());
    }
    out
}

fn suggest_clone(
    input: &str,
    mut tail: &str,
    registry: &RegistrySnapshot,
    dimensions: &[crate::level::BuiltinDimension],
) -> Candidates {
    for step in ["from", "", "to"] {
        if !step.is_empty()
            && let Some(rest) = tail.strip_prefix(step).and_then(|x| x.strip_prefix(' '))
        {
            let Some((_, rest)) = rest.split_once(' ') else {
                return Candidates::resources(input, rest, dimensions.iter().map(|id| id.id()));
            };
            tail = rest;
        } else if !step.is_empty() && !tail.contains(' ') && starts_with(step, tail) {
            let mut out = Candidates::prefix(input, tail, [step]);
            if tail.is_empty() {
                out.values
                    .extend(suggest_position(input, tail, true).values);
            }
            return out;
        }
        if tail.splitn(4, ' ').nth(3).is_none() {
            return suggest_position(input, tail, true);
        }
        let Ok((_, rest)) = coordinates(tail, [0.; 3], true) else {
            return Candidates::default();
        };
        tail = rest;
    }
    if let Some(rest) = tail.strip_prefix("strict ") {
        tail = rest;
    } else if !tail.contains(' ') {
        return Candidates::prefix(input, tail, ["strict", "masked", "replace", "filtered"]);
    }
    let Some((mask, rest)) = tail.split_once(' ') else {
        return Candidates::prefix(input, tail, ["masked", "replace", "filtered"]);
    };
    let mode = match mask {
        "masked" | "replace" => rest,
        "filtered" => match super::fill::split_state(rest) {
            Some((_, mode)) => mode,
            None => return suggest_filter(input, rest, registry),
        },
        _ => return Candidates::default(),
    };
    Candidates::prefix(input, mode, ["force", "move", "normal"])
}

fn suggest_targets(input: &str, arg: &str, players: &[String]) -> Candidates {
    Candidates::resources(
        input,
        arg,
        players
            .iter()
            .map(String::as_str)
            .chain(["@a", "@e", "@n", "@p", "@r", "@s"]),
    )
}

fn suggest_facing(input: &str, rest: &str, players: &[String]) -> Candidates {
    if let Some(entity) = rest.strip_prefix("entity ") {
        if let Ok((_, tail)) = super::execute::target_prefix(entity, true)
            && (!tail.is_empty() || entity.ends_with(' '))
        {
            return Candidates::prefix(input, tail, ["eyes", "feet"]);
        }
        return suggest_targets(input, entity, players);
    }
    if rest.is_empty() || "entity".starts_with(rest) {
        Candidates::prefix(input, rest, ["entity", "~ ~ ~", "^ ^ ^"])
    } else {
        suggest_position(input, rest, false)
    }
}

fn suggest_teleport(input: &str, args: &str, players: &[String]) -> Candidates {
    let coordinate = |word: &str| word.starts_with(['~', '^']) || word.parse::<f64>().is_ok();
    let first = args.split(' ').next().unwrap_or("");
    let rest = if coordinate(first) {
        args
    } else if let Ok((_, tail)) = super::execute::target_prefix(args, true)
        && (!tail.is_empty() || args.ends_with(' '))
    {
        tail
    } else {
        let mut result = suggest_targets(input, args, players);
        if args.is_empty() {
            result.values.extend(["~ ~ ~", "^ ^ ^"].map(String::from));
        }
        return result;
    };
    if rest.is_empty() || !coordinate(rest.split(' ').next().unwrap_or("")) {
        let mut result = suggest_targets(input, rest, players);
        if rest.is_empty() {
            result.values.extend(["~ ~ ~", "^ ^ ^"].map(String::from));
        }
        return result;
    }
    if rest.splitn(4, ' ').nth(3).is_none() {
        return suggest_position(input, rest, false);
    }
    let tail = rest
        .splitn(4, ' ')
        .nth(3)
        .unwrap_or("")
        .trim_start_matches(' ');
    if let Some(facing) = tail.strip_prefix("facing ") {
        suggest_facing(input, facing, players)
    } else {
        Candidates::prefix(input, tail, ["facing", "~", "~ ~"])
    }
}

fn suggest_position(input: &str, args: &str, block: bool) -> Candidates {
    let fields = args.trim_end_matches(' ').split(' ').collect::<Vec<_>>();
    let values = if args.is_empty() {
        vec!["~".to_owned(), "~ ~".into(), "~ ~ ~".into()]
    } else if let [x] = fields.as_slice() {
        vec![format!("{x} ~"), format!("{x} ~ ~")]
    } else if let [x, y] = fields.as_slice() {
        vec![format!("{x} {y} ~")]
    } else {
        return Candidates::default();
    };
    if coordinates(values.last().unwrap(), [0.; 3], block).is_err() {
        return Candidates::default();
    }
    Candidates::prefix(input, args, values.iter().map(String::as_str))
}

fn suggest_block(input: &str, state: &str, registry: &RegistrySnapshot) -> Candidates {
    let (name, properties) = state
        .split_once('[')
        .map_or((state, None), |(name, props)| (name, Some(props)));
    let name = block::qualified(name);
    let Some(default) = registry
        .default_block_state(&name)
        .and_then(|id| registry.block_state(id))
    else {
        return Candidates::resources(
            input,
            state,
            registry
                .entries("minecraft:block")
                .unwrap_or_default()
                .iter()
                .map(String::as_str),
        );
    };
    let Some(properties) = properties else {
        return if default.properties.is_empty() {
            Candidates::default()
        } else {
            Candidates::at(input, "", ["["])
        };
    };
    if properties.contains(']') {
        return Candidates::default();
    }
    let (before, last) = properties.rsplit_once(',').unwrap_or(("", properties));
    let used = before
        .split(',')
        .filter_map(|part| part.split_once('=').map(|(k, _)| block::unquote(k)))
        .collect::<Vec<_>>();
    let last = last.trim_start();
    let mut keys = default
        .pairs()
        .map(|(key, _)| key)
        .filter(|key| !used.contains(key));
    let Some((key, remaining)) = last.split_once('=') else {
        if default
            .pairs()
            .any(|(key, _)| !used.contains(&key) && key == block::unquote(last))
        {
            return Candidates::at(input, "", ["="]);
        }
        let mut result = Candidates {
            start: input.len() - last.len(),
            ..Candidates::default()
        };
        if last.is_empty() && !properties.contains(',') {
            result.values.push("]".into());
        }
        let prefix = last.to_ascii_lowercase();
        result.values.extend(
            keys.filter(|key| key.starts_with(&prefix))
                .map(|key| format!("{key}=")),
        );
        return result;
    };
    let key = block::unquote(key);
    if !keys.any(|known| known == key) {
        return Candidates::default();
    }
    let remaining = remaining.trim_start();
    if block::parse(&format!("{state}]"), registry).is_ok() {
        if used.len() + 1 < default.properties.len() {
            Candidates::at(input, "", [",", "]"])
        } else {
            Candidates::at(input, "", ["]"])
        }
    } else {
        let values = registry
            .block_states()
            .iter()
            .filter(|s| s.name == name)
            .filter_map(|s| s.pairs().find_map(|(k, v)| (k == key).then_some(v)));
        Candidates::at(input, remaining, values)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn utf16_ranges_and_signed_request_id() {
        let input = "/🌎 a";
        let suggestions = Candidates::prefix(input, "a", ["abc", "a", "abc", "ab", "z"]);
        assert_eq!(
            suggestions.packet(-1, input),
            b"\xff\xff\xff\xff\x0f\x04\x01\x02\x02ab\0\x03abc\0"
        );
        assert_eq!(Candidates::default().packet(2, input), [2, 0, 0, 0]);
    }
}
