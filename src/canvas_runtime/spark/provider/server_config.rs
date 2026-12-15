use super::super::super::configuration::{YamlMapping, YamlValue};
use std::collections::BTreeMap;
use std::io;
use std::path::{Path, PathBuf};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ConfigParser {
    Properties,
    Yaml,
    CanvasSplit,
    PaperSplit,
}

pub struct ConfigWorld {
    pub name: String,
    pub folder: PathBuf,
}

#[derive(Clone, Debug, PartialEq)]
pub enum ServerConfigValue {
    File(YamlMapping),
    Split(BTreeMap<String, YamlMapping>),
}

pub struct FoliaServerConfigProvider {
    files: Vec<(String, ConfigParser)>,
    hidden: Vec<String>,
}

impl Default for FoliaServerConfigProvider {
    fn default() -> Self {
        Self::new([], [])
    }
}

impl FoliaServerConfigProvider {
    pub fn new(
        extra: impl IntoIterator<Item = String>,
        hidden: impl IntoIterator<Item = String>,
    ) -> Self {
        let files = [
            ("server.properties", ConfigParser::Properties),
            ("bukkit.yml", ConfigParser::Yaml),
            ("spigot.yml", ConfigParser::Yaml),
            ("paper.yml", ConfigParser::Yaml),
            ("canvas/", ConfigParser::CanvasSplit),
            ("paper/", ConfigParser::PaperSplit),
            ("purpur.yml", ConfigParser::Yaml),
            ("pufferfish.yml", ConfigParser::Yaml),
        ]
        .into_iter()
        .map(|(file, parser)| (file.into(), parser))
        .chain(extra.into_iter().map(|file| (file, ConfigParser::Yaml)))
        .collect();
        let hidden = [
            "database",
            "settings.bungeecord-addresses",
            "settings.velocity-support.secret",
            "proxies.velocity.secret",
            "server-ip",
            "motd",
            "resource-pack",
            "rcon<dot>password",
            "rcon<dot>ip",
            "level-seed",
            "world-settings.*.feature-seeds",
            "world-settings.*.seed-*",
            "feature-seeds",
            "seed-*",
        ]
        .into_iter()
        .map(str::to_owned)
        .chain(hidden)
        .collect();
        Self { files, hidden }
    }

    pub fn files(&self) -> &[(String, ConfigParser)] {
        &self.files
    }

    pub fn poll(
        &self,
        root: &Path,
        worlds: &[ConfigWorld],
        mut parse: impl FnMut(&Path, ConfigParser) -> io::Result<Option<YamlMapping>>,
    ) -> io::Result<BTreeMap<String, ServerConfigValue>> {
        let mut output = BTreeMap::new();
        for (name, parser) in &self.files {
            let config = root.join("config");
            let mut nested = BTreeMap::new();
            match parser {
                ConfigParser::Yaml | ConfigParser::Properties => {
                    if let Some(mut mapping) = parse(&root.join(name), *parser)? {
                        self.filter(&mut mapping);
                        output.insert(name.clone(), ServerConfigValue::File(mapping));
                    }
                    continue;
                }
                ConfigParser::CanvasSplit | ConfigParser::PaperSplit => {
                    if !config.exists() {
                        continue;
                    }
                    let (global_name, defaults, world_file) =
                        if *parser == ConfigParser::CanvasSplit {
                            ("canvas-server.yml", "canvas-worlds.yml", "canvas-patch.yml")
                        } else {
                            (
                                "paper-global.yml",
                                "paper-world-defaults.yml",
                                "paper-world.yml",
                            )
                        };
                    let global_key = if *parser == ConfigParser::CanvasSplit {
                        "canvas-server.yml"
                    } else {
                        "global.yml"
                    };
                    let paths = [
                        (global_key.to_owned(), config.join(global_name)),
                        ("world-defaults.yml".into(), config.join(defaults)),
                    ]
                    .into_iter()
                    .chain(worlds.iter().map(|world| {
                        (
                            format!("{}.yml", world.name),
                            root.join(&world.folder).join(world_file),
                        )
                    }));
                    for (key, path) in paths {
                        if let Some(mut mapping) = parse(&path, ConfigParser::Yaml)? {
                            self.filter(&mut mapping);
                            nested.insert(key, mapping);
                        }
                    }
                }
            }
            output.insert(name.clone(), ServerConfigValue::Split(nested));
        }
        Ok(output)
    }

    pub fn filter(&self, mapping: &mut YamlMapping) {
        for path in &self.hidden {
            let pattern: Vec<_> = path
                .trim_end_matches('.')
                .split('.')
                .map(|part| part.replace("<dot>", "."))
                .collect();
            exclude(mapping, &pattern);
        }
    }
}

fn exclude(mapping: &mut YamlMapping, path: &[String]) {
    let Some((pattern, rest)) = path.split_first() else {
        return;
    };
    mapping.0.retain_mut(|entry| {
        let matches = match pattern.strip_suffix('*') {
            Some(prefix) => entry.key.starts_with(prefix),
            None => entry.key == *pattern,
        };
        if matches {
            if rest.is_empty() {
                return false;
            }
            if let YamlValue::Mapping(nested) = &mut entry.value {
                exclude(nested, rest);
            }
        }
        true
    });
}

#[cfg(test)]
mod tests {
    use super::super::super::super::configuration::YamlEntry;
    use super::*;

    #[test]
    fn spark_redacts_dotted_secrets_and_world_seed_prefixes() {
        let entry = |name| YamlEntry::new(name, YamlValue::String("value".into()));
        let world = YamlMapping(vec![
            entry("seed-diamonds"),
            entry("seed"),
            entry("feature-seeds"),
        ]);
        let mut settings = YamlMapping(vec![
            entry("rcon.password"),
            entry("unrelated"),
            YamlEntry::new(
                "world-settings",
                YamlValue::Mapping(YamlMapping(vec![
                    YamlEntry::new("world", YamlValue::Mapping(world.clone())),
                    YamlEntry::new("nether", YamlValue::Mapping(world)),
                ])),
            ),
        ]);
        FoliaServerConfigProvider::default().filter(&mut settings);
        let output = settings.to_yaml();
        assert!(!output.contains("password"));
        assert!(!output.contains("seed-diamonds"));
        assert!(!output.contains("feature-seeds"));
        assert_eq!(output.matches("seed:").count(), 2);
        assert!(output.starts_with("unrelated:"));
    }
}
