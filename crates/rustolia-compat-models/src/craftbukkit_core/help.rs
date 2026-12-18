use super::util::CraftChatMessage;
use std::cell::OnceCell;
use std::collections::{BTreeMap, BTreeSet};

pub trait HelpSender {
    fn is_console(&self) -> bool;
    fn has_permission(&self, permission: &str) -> bool;
    fn is_player(&self) -> bool {
        false
    }
}

#[derive(Clone, Debug)]
pub struct CustomHelpTopic {
    pub permission: String,
}

#[derive(Clone, Debug)]
pub struct CommandAliasHelpTopic {
    pub alias_for: String,
}

#[derive(Clone, Debug)]
pub struct CustomIndexHelpTopic {
    pub preamble: String,
    topics: Vec<String>,
    resolved: OnceCell<Vec<String>>,
}

impl CustomIndexHelpTopic {
    pub fn new(preamble: String, topics: Vec<String>) -> Self {
        Self {
            preamble,
            topics,
            resolved: OnceCell::new(),
        }
    }

    fn resolve(&self, map: &SimpleHelpMap) -> &[String] {
        self.resolved.get_or_init(|| {
            self.topics
                .iter()
                .filter(|name| map.topic(name).is_some())
                .cloned()
                .collect()
        })
    }
}

#[derive(Clone, Debug)]
pub struct MultipleCommandAliasHelpTopic {
    pub commands: Vec<HelpCommand>,
}

pub struct MultipleCommandAliasHelpTopicFactory;

impl MultipleCommandAliasHelpTopicFactory {
    pub fn create(label: &str, commands: Vec<HelpCommand>) -> HelpTopic {
        let short_text = commands
            .iter()
            .map(|command| command_name(&command.label))
            .collect::<Vec<_>>()
            .join("§6 > §f");
        HelpTopic {
            name: command_name(label),
            full_text: format!("§6Alias for: §f{short_text}"),
            short_text,
            amended_permission: None,
            kind: TopicKind::Multiple(MultipleCommandAliasHelpTopic { commands }),
        }
    }
}

#[derive(Clone, Debug)]
pub enum TopicKind {
    General(CustomHelpTopic),
    Alias(CommandAliasHelpTopic),
    Index(CustomIndexHelpTopic),
    Multiple(MultipleCommandAliasHelpTopic),
    Command { permission: String },
    MasterIndex,
    Aliases,
}

#[derive(Clone, Debug)]
pub struct HelpTopic {
    pub name: String,
    pub short_text: String,
    pub full_text: String,
    pub kind: TopicKind,
    pub amended_permission: Option<String>,
}

fn command_name(name: &str) -> String {
    if name.starts_with('/') {
        name.into()
    } else {
        format!("/{name}")
    }
}

/// Mirrors the Bukkit comparator: case-insensitive, with leading slashes last.
fn topic_key(name: &str) -> (bool, String) {
    let folded = name
        .chars()
        .map(|ch| {
            let mut upper = ch.to_uppercase();
            let first = upper.next().unwrap_or(ch);
            let ch = if upper.next().is_none() { first } else { ch };
            ch.to_lowercase().next().unwrap_or(ch)
        })
        .collect();
    (name.starts_with('/'), folded)
}

impl HelpTopic {
    pub fn general(
        name: impl Into<String>,
        short_text: impl Into<String>,
        full_text: &str,
        permission: impl Into<String>,
    ) -> Self {
        let short_text = short_text.into();
        Self {
            name: name.into(),
            full_text: format!("{short_text}\n{full_text}"),
            short_text,
            kind: TopicKind::General(CustomHelpTopic {
                permission: permission.into(),
            }),
            amended_permission: None,
        }
    }

    pub fn alias(alias: &str, target: &str) -> Option<Self> {
        let name = command_name(alias);
        let alias_for = command_name(target);
        if name == alias_for {
            return None;
        }
        Some(Self {
            name,
            short_text: format!("§eAlias for §f{alias_for}"),
            full_text: String::new(),
            kind: TopicKind::Alias(CommandAliasHelpTopic { alias_for }),
            amended_permission: None,
        })
    }

    pub fn index(
        name: String,
        short_text: String,
        permission: Option<String>,
        index: CustomIndexHelpTopic,
    ) -> Self {
        Self {
            name,
            short_text,
            full_text: String::new(),
            kind: TopicKind::Index(index),
            amended_permission: permission,
        }
    }

    fn visible(
        &self,
        map: &SimpleHelpMap,
        sender: &impl HelpSender,
        seen: &mut BTreeSet<(bool, String)>,
    ) -> bool {
        if let TopicKind::General(topic) = &self.kind {
            return sender.is_console()
                || topic.permission.is_empty()
                || sender.has_permission(&topic.permission);
        }
        if let Some(topics) = self.index_topics(map) {
            if sender.is_console() {
                return true;
            }
            if self
                .amended_permission
                .as_deref()
                .is_some_and(|permission| !sender.has_permission(permission))
            {
                return false;
            }
            let key = topic_key(&self.name);
            if !seen.insert(key.clone()) {
                return false;
            }
            let visible = topics
                .into_iter()
                .any(|topic| topic.visible(map, sender, seen));
            seen.remove(&key);
            return visible;
        }
        if let Some(permission) = &self.amended_permission {
            return sender.has_permission(permission);
        }
        match &self.kind {
            TopicKind::Alias(alias) => {
                let key = topic_key(&self.name);
                if !seen.insert(key.clone()) {
                    return false;
                }
                let visible = map
                    .topic(&alias.alias_for)
                    .is_some_and(|topic| topic.visible(map, sender, seen));
                seen.remove(&key);
                visible
            }
            TopicKind::Multiple(alias) => {
                sender.is_console() || alias.commands.iter().all(|command| command.allowed(sender))
            }
            TopicKind::Command { permission } => {
                permission.is_empty()
                    || permission
                        .split(';')
                        .any(|node| sender.has_permission(node))
            }
            _ => true,
        }
    }

    fn index_topics<'a>(&'a self, map: &'a SimpleHelpMap) -> Option<Vec<&'a HelpTopic>> {
        let topics = match &self.kind {
            TopicKind::Index(index) => index
                .resolve(map)
                .iter()
                .filter_map(|name| map.topic(name))
                .collect(),
            TopicKind::MasterIndex => map
                .topics()
                .filter(|topic| {
                    !matches!(topic.kind, TopicKind::Alias(_))
                        && (map.include_commands || !topic.name.starts_with('/'))
                })
                .collect(),
            TopicKind::Aliases => map
                .topics()
                .filter(|topic| matches!(topic.kind, TopicKind::Alias(_)))
                .collect(),
            _ => return None,
        };
        Some(topics)
    }

    pub fn can_see(&self, map: &SimpleHelpMap, sender: &impl HelpSender) -> bool {
        self.visible(map, sender, &mut BTreeSet::new())
    }

    pub fn render(&self, map: &SimpleHelpMap, sender: &impl HelpSender) -> String {
        self.render_with_history(map, sender, &mut BTreeSet::new())
    }

    fn render_with_history(
        &self,
        map: &SimpleHelpMap,
        sender: &impl HelpSender,
        seen: &mut BTreeSet<(bool, String)>,
    ) -> String {
        if let Some(topics) = self.index_topics(map) {
            let preamble = match &self.kind {
                TopicKind::Index(index) => index.preamble.as_str(),
                TopicKind::MasterIndex => "Use /help [n] to get page n of help.",
                _ => "",
            };
            return index_text(preamble, topics.into_iter(), map, sender);
        }
        match &self.kind {
            TopicKind::Alias(alias) => {
                let mut text = self.short_text.clone();
                if seen.insert(topic_key(&self.name))
                    && let Some(target) = map.topic(&alias.alias_for)
                {
                    text.push('\n');
                    text.push_str(&target.render_with_history(map, sender, seen));
                }
                text
            }
            _ => self.full_text.clone(),
        }
    }
}

fn index_text<'a>(
    preamble: &str,
    topics: impl Iterator<Item = &'a HelpTopic>,
    map: &SimpleHelpMap,
    sender: &impl HelpSender,
) -> String {
    let mut text = String::new();
    text.push_str("§7");
    text.push_str(preamble);
    text.push('\n');
    for topic in topics.filter(|topic| topic.can_see(map, sender)) {
        let line = format!("§6{}: §f{}", topic.name, topic.short_text).replace('\n', ". ");
        if sender.is_player() && line.encode_utf16().count() > 55 {
            let mut length = 0;
            text.extend(line.chars().take_while(|ch| {
                length += ch.len_utf16();
                length <= 52
            }));
            text.push_str("...");
        } else {
            text.push_str(&line);
        }
        text.push('\n');
    }
    text
}

#[derive(Clone, Debug, Default)]
pub struct HelpCommand {
    pub label: String,
    pub description: String,
    pub usage: String,
    pub permission: String,
    pub aliases: Vec<String>,
    pub plugin: Option<String>,
    pub kind: String,
    pub executor_kind: Option<String>,
    pub commands: Option<Vec<HelpCommand>>,
}

impl HelpCommand {
    fn allowed(&self, sender: &impl HelpSender) -> bool {
        self.permission.is_empty()
            || self
                .permission
                .split(';')
                .any(|node| sender.has_permission(node))
    }

    fn topic(&self) -> HelpTopic {
        if let Some(commands) = &self.commands {
            return MultipleCommandAliasHelpTopicFactory::create(&self.label, commands.clone());
        }
        let name = command_name(&self.label);
        let full_text = format!(
            "§6Description: §f{}\n§6Usage: §f{}",
            self.description,
            self.usage.replace("<command>", &self.label)
        );
        HelpTopic {
            name,
            short_text: self.description.clone(),
            full_text,
            amended_permission: None,
            kind: TopicKind::Command {
                permission: self.permission.clone(),
            },
        }
    }
}

#[derive(Clone, Debug, Default)]
pub struct HelpTopicAmendment {
    pub topic_name: String,
    pub short_text: Option<String>,
    pub full_text: Option<String>,
    pub permission: Option<String>,
}

type TopicFactory = Box<dyn Fn(&HelpCommand) -> Option<HelpTopic>>;

pub struct SimpleHelpMap {
    topics: BTreeMap<(bool, String), HelpTopic>,
    default: HelpTopic,
    factories: BTreeMap<String, TopicFactory>,
    ignored: BTreeSet<String>,
    include_commands: bool,
    amendments: Vec<HelpTopicAmendment>,
}

impl Default for SimpleHelpMap {
    fn default() -> Self {
        Self {
            topics: BTreeMap::new(),
            default: HelpTopic {
                name: "Index".into(),
                short_text: String::new(),
                full_text: String::new(),
                amended_permission: None,
                kind: TopicKind::MasterIndex,
            },
            factories: BTreeMap::new(),
            ignored: BTreeSet::new(),
            include_commands: true,
            amendments: Vec::new(),
        }
    }
}

impl SimpleHelpMap {
    pub fn topic(&self, name: &str) -> Option<&HelpTopic> {
        if name.is_empty() {
            Some(&self.default)
        } else {
            self.topics.get(&topic_key(name))
        }
    }
    pub fn topics(&self) -> impl Iterator<Item = &HelpTopic> {
        self.topics.values()
    }
    pub fn prefix<'a>(&'a self, prefix: &str) -> impl Iterator<Item = &'a HelpTopic> {
        let (_, key) = topic_key(prefix);
        self.topics
            .iter()
            .filter_map(move |((_, name), topic)| name.starts_with(&key).then_some(topic))
    }
    pub fn add_topic(&mut self, topic: HelpTopic) -> bool {
        use std::collections::btree_map::Entry;
        if let Entry::Vacant(slot) = self.topics.entry(topic_key(&topic.name)) {
            slot.insert(topic);
            return true;
        }
        false
    }
    pub fn clear(&mut self) {
        self.topics.clear();
    }
    pub fn ignored_plugins(&self) -> &BTreeSet<String> {
        &self.ignored
    }
    pub fn register_factory(
        &mut self,
        kind: &str,
        factory: impl Fn(&HelpCommand) -> Option<HelpTopic> + 'static,
    ) {
        self.factories.insert(kind.into(), Box::new(factory));
    }
    pub fn initialize_general_topics(&mut self, config: HelpYamlReader) {
        self.ignored = config.ignored_plugins;
        self.include_commands = config.include_commands;
        self.amendments = config.amendments;
        for topic in config.general {
            self.add_topic(topic);
        }
        for topic in config.indexes {
            if topic.name == "Default" {
                self.default = topic;
            } else {
                self.add_topic(topic);
            }
        }
    }

    pub fn initialize_commands(
        &mut self,
        commands: &[HelpCommand],
        alias_owners: &BTreeMap<String, String>,
    ) {
        if self.ignored.contains("All") {
            return;
        }
        let ignored = self.ignored.clone();
        let active = || {
            commands.iter().filter(|cmd| {
                cmd.plugin
                    .as_ref()
                    .is_none_or(|plugin| !ignored.contains(plugin))
            })
        };
        for command in active() {
            let factory = self.factories.get(&command.kind).or_else(|| {
                command
                    .executor_kind
                    .as_ref()
                    .and_then(|kind| self.factories.get(kind))
            });
            let topic = if let Some(factory) = factory {
                factory(command)
            } else {
                Some(command.topic())
            };
            if let Some(topic) = topic {
                self.add_topic(topic);
            }
        }
        for command in active() {
            for alias in &command.aliases {
                if alias_owners.get(alias) == Some(&command.label)
                    && let Some(topic) = HelpTopic::alias(alias, &command.label)
                {
                    self.add_topic(topic);
                }
            }
        }
        if self
            .topics()
            .any(|topic| matches!(topic.kind, TopicKind::Alias(_)))
        {
            self.add_topic(HelpTopic {
                name: "Aliases".into(),
                short_text: "Lists command aliases".into(),
                full_text: String::new(),
                amended_permission: None,
                kind: TopicKind::Aliases,
            });
        }
        let mut indexes = BTreeMap::<&str, BTreeSet<(bool, String)>>::new();
        for command in commands {
            if let Some(plugin) = &command.plugin
                && let Some(topic) = self.topic(&command_name(&command.label))
            {
                indexes
                    .entry(plugin)
                    .or_default()
                    .insert(topic_key(&topic.name));
            }
        }
        for (plugin, keys) in indexes {
            let topics = keys
                .iter()
                .filter_map(|key| self.topics.get(key))
                .map(|topic| topic.name.clone())
                .collect();
            self.add_topic(HelpTopic::index(
                plugin.into(),
                format!("All commands for {plugin}"),
                None,
                CustomIndexHelpTopic::new(
                    format!("Below is a list of all {plugin} commands:"),
                    topics,
                ),
            ));
        }
        for change in &self.amendments {
            if let Some(topic) = self.topics.get_mut(&topic_key(&change.topic_name)) {
                if let Some(short) = &change.short_text {
                    topic.short_text = short.replace("<text>", &topic.short_text);
                }
                if let Some(full) = &change.full_text {
                    topic.full_text = full.replace("<text>", &topic.full_text);
                }
                if change.permission.is_some() {
                    topic.amended_permission.clone_from(&change.permission);
                }
            }
        }
    }
}

#[derive(Clone, Debug)]
pub struct HelpYamlReader {
    pub general: Vec<HelpTopic>,
    pub indexes: Vec<HelpTopic>,
    pub amendments: Vec<HelpTopicAmendment>,
    pub ignored_plugins: BTreeSet<String>,
    pub include_commands: bool,
}

impl Default for HelpYamlReader {
    fn default() -> Self {
        Self {
            general: vec![],
            indexes: vec![],
            amendments: vec![],
            ignored_plugins: BTreeSet::new(),
            include_commands: true,
        }
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct HelpYamlError {
    pub line: usize,
}

#[derive(Default)]
struct TopicConfig {
    fields: BTreeMap<String, String>,
    commands: Vec<String>,
}

fn scalar(raw: &str, line: usize) -> Result<String, HelpYamlError> {
    let raw = raw.trim();
    if let Some(text) = raw.strip_prefix('\'') {
        return text
            .strip_suffix('\'')
            .map(|text| text.replace("''", "'"))
            .ok_or(HelpYamlError { line });
    }
    if let Some(text) = raw.strip_prefix('"') {
        let text = text.strip_suffix('"').ok_or(HelpYamlError { line })?;
        let mut result = String::new();
        let mut chars = text.chars();
        while let Some(ch) = chars.next() {
            result.push(if ch == '\\' {
                match chars.next() {
                    Some('n') => '\n',
                    Some('r') => '\r',
                    Some('t') => '\t',
                    Some(ch @ ('"' | '\\' | '/')) => ch,
                    _ => return Err(HelpYamlError { line }),
                }
            } else {
                ch
            });
        }
        return Ok(result);
    }
    Ok(raw
        .split_once(" #")
        .map_or(raw, |(value, _)| value)
        .trim_end()
        .into())
}

fn split_mapping(text: &str) -> Option<(&str, &str)> {
    let mut quote = None;
    let mut escaped = false;
    for (index, ch) in text.char_indices() {
        if escaped {
            escaped = false;
            continue;
        }
        match (quote, ch) {
            (Some('"'), '\\') => escaped = true,
            (Some(open), close) if open == close => quote = None,
            (None, q @ ('\'' | '"')) => quote = Some(q),
            (None, ':')
                if text[index + 1..]
                    .chars()
                    .next()
                    .is_none_or(char::is_whitespace) =>
            {
                return Some((&text[..index], &text[index + 1..]));
            }
            _ => {}
        }
    }
    None
}

fn flow_list(raw: &str, line: usize) -> Result<Vec<String>, HelpYamlError> {
    let list = raw
        .trim()
        .strip_prefix('[')
        .and_then(|value| value.strip_suffix(']'))
        .ok_or(HelpYamlError { line })?;
    let mut values = Vec::new();
    let mut quote = None;
    let mut start = 0;
    let mut escaped = false;
    for (i, ch) in list.char_indices() {
        if escaped {
            escaped = false;
            continue;
        }
        match (quote, ch) {
            (Some('"'), '\\') => escaped = true,
            (Some(open), close) if open == close => quote = None,
            (None, q @ ('\'' | '"')) => quote = Some(q),
            (None, ',') => {
                values.push(scalar(&list[start..i], line)?);
                start = i + 1;
            }
            _ => {}
        }
    }
    if !list[start..].trim().is_empty() {
        values.push(scalar(&list[start..], line)?);
    }
    Ok(values)
}

impl HelpYamlReader {
    /// Reads the mapping, scalar, and string-list forms used by help.yml.
    pub fn parse(input: &str) -> Result<Self, HelpYamlError> {
        let mut output = Self::default();
        let mut sections = BTreeMap::<String, BTreeMap<String, TopicConfig>>::new();
        let mut section = String::new();
        let mut topic = String::new();
        let mut topic_indent = 0;
        let mut list_indent = None;
        let mut rows = input.lines().enumerate().peekable();
        while let Some((index, raw)) = rows.next() {
            let line = index + 1;
            let text = raw.trim();
            if text.is_empty() || text.starts_with('#') || matches!(text, "---" | "...") {
                continue;
            }
            let indent = raw.len() - raw.trim_start_matches(' ').len();
            if raw[indent..].starts_with('\t') {
                return Err(HelpYamlError { line });
            }
            if let Some(item) = text.strip_prefix("- ") {
                if section == "ignore-plugins" {
                    output.ignored_plugins.insert(scalar(item, line)?);
                } else if list_indent.is_some_and(|depth| indent >= depth) {
                    sections
                        .entry(section.clone())
                        .or_default()
                        .entry(topic.clone())
                        .or_default()
                        .commands
                        .push(scalar(item, line)?);
                } else {
                    return Err(HelpYamlError { line });
                }
                continue;
            }
            let (key, raw_value) = split_mapping(text).ok_or(HelpYamlError { line })?;
            let key = scalar(key, line)?;
            let raw_value = raw_value.trim();
            let mut value = scalar(raw_value, line)?;
            if indent == 0 {
                section = key;
                topic.clear();
                list_indent = None;
                match section.as_str() {
                    "command-topics-in-master-index" => {
                        output.include_commands = !value.eq_ignore_ascii_case("false")
                    }
                    "ignore-plugins" if !value.is_empty() => {
                        output.ignored_plugins.extend(flow_list(&value, line)?)
                    }
                    _ => {}
                }
                continue;
            }
            if !matches!(
                section.as_str(),
                "general-topics" | "index-topics" | "amended-topics"
            ) {
                continue;
            }
            if topic.is_empty() || indent <= topic_indent {
                topic = key;
                topic_indent = indent;
                list_indent = None;
                sections
                    .entry(section.clone())
                    .or_default()
                    .entry(topic.clone())
                    .or_default();
                continue;
            }
            let config = sections
                .entry(section.clone())
                .or_default()
                .entry(topic.clone())
                .or_default();
            if key == "commands" {
                list_indent = Some(indent);
                if !value.is_empty() {
                    config.commands = flow_list(raw_value, line)?;
                }
                continue;
            }
            list_indent = None;
            if matches!(value.as_str(), "|" | "|-" | "|+" | ">" | ">-" | ">+") {
                let folded = value.starts_with('>');
                let strip = value.ends_with('-');
                let mut lines = Vec::new();
                let mut base = None;
                while let Some(&(_, following)) = rows.peek() {
                    let depth = following.len() - following.trim_start_matches(' ').len();
                    if !following.trim().is_empty() && depth <= indent {
                        break;
                    }
                    if following.trim().is_empty() {
                        lines.push(String::new());
                    } else {
                        let base = *base.get_or_insert(depth);
                        lines.push(following[base.min(depth)..].into());
                    }
                    rows.next();
                }
                value = lines.join(if folded { " " } else { "\n" });
                if !strip && !lines.is_empty() && !value.ends_with('\n') {
                    value.push('\n');
                }
            }
            config.fields.insert(key, value);
        }
        for (section, topics) in sections {
            for (name, topic) in topics {
                let text = |key| {
                    CraftChatMessage::translate_alternate(
                        topic.fields.get(key).map_or("", String::as_str),
                        '&',
                    )
                };
                let permission = topic.fields.get("permission").cloned().unwrap_or_default();
                match section.as_str() {
                    "general-topics" => output.general.push(HelpTopic::general(
                        name,
                        text("shortText"),
                        &text("fullText"),
                        permission,
                    )),
                    "index-topics" => output.indexes.push(HelpTopic::index(
                        name,
                        text("shortText"),
                        Some(permission),
                        CustomIndexHelpTopic::new(text("preamble"), topic.commands),
                    )),
                    "amended-topics" => output.amendments.push(HelpTopicAmendment {
                        topic_name: name,
                        short_text: Some(text("shortText")),
                        full_text: Some(text("fullText")),
                        permission: Some(permission),
                    }),
                    _ => {}
                }
            }
        }
        Ok(output)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    struct Sender;
    impl HelpSender for Sender {
        fn is_console(&self) -> bool {
            false
        }
        fn has_permission(&self, _: &str) -> bool {
            false
        }
    }

    #[test]
    fn exact_case_insensitive_matching_and_command_ordering() {
        let mut map = SimpleHelpMap::default();
        for name in ["/z", "Zebra", "/a", "alpha", "Alpine"] {
            assert!(map.add_topic(HelpTopic::general(name, "", "", "")));
        }
        assert!(!map.add_topic(HelpTopic::general("ALPHA", "other", "", "")));
        assert_eq!(map.topic("alpha").unwrap().short_text, "");
        assert!(map.topic("alp").is_none());
        assert_eq!(map.topic("").unwrap().name, "Index");
        assert_eq!(
            map.topics()
                .map(|topic| topic.name.as_str())
                .collect::<Vec<_>>(),
            ["alpha", "Alpine", "Zebra", "/a", "/z"]
        );
        assert_eq!(map.prefix("ALP").count(), 2);
    }

    #[test]
    fn config_and_alias_permissions() {
        let config = HelpYamlReader::parse("command-topics-in-master-index: false\ngeneral-topics:\n  Rules:\n    shortText: '&aRead'\n    fullText: |-\n      Be kind.\nindex-topics:\n  Default:\n    commands: [Rules, /secret]\nignore-plugins:\n- Hidden\n").unwrap();
        assert!(config.ignored_plugins.contains("Hidden"));
        let mut map = SimpleHelpMap::default();
        map.initialize_general_topics(config);
        map.initialize_commands(
            &[HelpCommand {
                label: "secret".into(),
                aliases: vec!["s".into()],
                permission: "private".into(),
                ..HelpCommand::default()
            }],
            &BTreeMap::from([("s".into(), "secret".into())]),
        );
        assert!(!map.topic("/s").unwrap().can_see(&map, &Sender));
        assert!(
            map.topic("")
                .unwrap()
                .render(&map, &Sender)
                .contains("§aRead")
        );
        assert!(
            !map.topic("")
                .unwrap()
                .render(&map, &Sender)
                .contains("/secret")
        );
    }
}
