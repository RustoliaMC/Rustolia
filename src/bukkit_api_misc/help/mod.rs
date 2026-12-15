//! `org.bukkit.help` command-help contracts.

/// A help topic (`org.bukkit.help.HelpTopic`). The `canSee` visibility predicate
/// is delegated to implementors since it consults the command sender's
/// permissions.
#[derive(Clone, Debug)]
pub struct HelpTopic {
    name: String,
    short_text: String,
    full_text: String,
    amended_permission: Option<String>,
}

impl HelpTopic {
    /// A topic with the given name and text bodies.
    pub fn new(name: &str, short_text: &str, full_text: &str) -> Self {
        HelpTopic {
            name: name.to_string(),
            short_text: short_text.to_string(),
            full_text: full_text.to_string(),
            amended_permission: None,
        }
    }

    pub fn name(&self) -> &str {
        &self.name
    }

    pub fn short_text(&self) -> &str {
        &self.short_text
    }

    pub fn full_text(&self) -> &str {
        &self.full_text
    }

    pub fn amended_permission(&self) -> Option<&str> {
        self.amended_permission.as_deref()
    }

    /// `amendCanSee`: override the permission used for visibility.
    pub fn amend_can_see(&mut self, amended_permission: Option<String>) {
        self.amended_permission = amended_permission;
    }

    /// `amendTopic`: substitute `<text>` occurrences in both bodies.
    pub fn amend_topic(&mut self, amended_short: Option<&str>, amended_full: Option<&str>) {
        self.short_text = apply_amendment(&self.short_text, amended_short);
        self.full_text = apply_amendment(&self.full_text, amended_full);
    }
}

/// `HelpTopic.applyAmendment`: replace `<text>` with `base_text`.
pub fn apply_amendment(base_text: &str, amendment: Option<&str>) -> String {
    match amendment {
        None => base_text.to_string(),
        Some(text) => text.replace("<text>", base_text),
    }
}

/// `IndexHelpTopic`: a help topic that lists other topics visible to a sender.
#[derive(Clone, Debug)]
pub struct IndexHelpTopic {
    name: String,
    short_text: String,
    permission: Option<String>,
    preamble: String,
    all_topics: Vec<HelpTopic>,
}

impl IndexHelpTopic {
    /// Build an index topic over `topics`.
    pub fn new(
        name: &str,
        short_text: Option<&str>,
        permission: Option<&str>,
        topics: Vec<HelpTopic>,
        preamble: Option<&str>,
    ) -> Self {
        IndexHelpTopic {
            name: name.to_string(),
            short_text: short_text.unwrap_or("").to_string(),
            permission: permission.map(str::to_string),
            preamble: preamble.unwrap_or("").to_string(),
            all_topics: topics,
        }
    }

    pub fn name(&self) -> &str {
        &self.name
    }

    pub fn short_text(&self) -> &str {
        &self.short_text
    }

    pub fn preamble(&self) -> &str {
        &self.preamble
    }

    pub fn permission(&self) -> Option<&str> {
        self.permission.as_deref()
    }

    /// `amendCanSee`: set the index permission.
    pub fn amend_can_see(&mut self, amended_permission: Option<String>) {
        self.permission = amended_permission;
    }

    pub fn all_topics(&self) -> &[HelpTopic] {
        &self.all_topics
    }

    /// `canSee`: console sees everything; otherwise the index permission must
    /// pass (when set) and at least one nested topic must be visible.
    ///
    /// `has_permission` tests the sender against a permission node and
    /// `can_see_topic` tests a nested topic's visibility for the sender.
    pub fn can_see<P, F>(&self, is_console: bool, has_permission: P, can_see_topic: F) -> bool
    where
        P: Fn(&str) -> bool,
        F: Fn(&HelpTopic) -> bool,
    {
        if is_console {
            return true;
        }
        if let Some(permission) = &self.permission {
            if !has_permission(permission) {
                return false;
            }
        }
        self.all_topics.iter().any(|topic| can_see_topic(topic))
    }
}

/// `GenericCommandHelpTopic`: a help topic describing one command. The command
/// metadata (label, description, usage, aliases) is supplied as plain strings.
#[derive(Clone, Debug)]
pub struct GenericCommandHelpTopic {
    name: String,
    short_text: String,
    full_text: String,
}

impl GenericCommandHelpTopic {
    /// Build a topic for a command from its label, description, usage and
    /// aliases, reproducing the text assembly in the Java constructor.
    pub fn new(label: &str, description: &str, usage: &str, aliases: &[String]) -> Self {
        let name = if label.starts_with('/') {
            label.to_string()
        } else {
            format!("/{label}")
        };
        let short_text = match description.find('\n') {
            Some(i) if i > 1 => description[..i - 1].to_string(),
            _ => description.to_string(),
        };
        let mut full = String::new();
        full.push_str("Description: ");
        full.push_str(description);
        full.push('\n');
        full.push_str("Usage: ");
        full.push_str(&usage.replace("<command>", &name[1..]));
        if !aliases.is_empty() {
            full.push_str("\nAliases: ");
            full.push_str(&aliases.join(", "));
        }
        GenericCommandHelpTopic {
            name,
            short_text,
            full_text: full,
        }
    }

    pub fn name(&self) -> &str {
        &self.name
    }

    pub fn short_text(&self) -> &str {
        &self.short_text
    }

    pub fn full_text(&self) -> &str {
        &self.full_text
    }
}

/// `HelpTopicComparator.TopicNameComparator`: sorts topic names, pushing
/// slash-prefixed names last and otherwise comparing case-insensitively.
pub fn compare_topic_names(lhs: &str, rhs: &str) -> std::cmp::Ordering {
    let lhs_slash = lhs.starts_with('/');
    let rhs_slash = rhs.starts_with('/');
    match (lhs_slash, rhs_slash) {
        (true, false) => std::cmp::Ordering::Greater,
        (false, true) => std::cmp::Ordering::Less,
        _ => lowercase_cmp(lhs, rhs),
    }
}

fn lowercase_cmp(lhs: &str, rhs: &str) -> std::cmp::Ordering {
    lhs.to_lowercase().cmp(&rhs.to_lowercase())
}

/// `HelpMap`: the registry of help topics. Topic storage is modelled concretely;
/// factory registration is host-supplied.
#[derive(Clone, Debug, Default)]
pub struct HelpMap {
    topics: Vec<HelpTopic>,
    ignored_plugins: Vec<String>,
}

impl HelpMap {
    pub fn new() -> Self {
        Self::default()
    }

    /// `getHelpTopic`: find a topic by name.
    pub fn get_help_topic(&self, name: &str) -> Option<&HelpTopic> {
        self.topics.iter().find(|topic| topic.name() == name)
    }

    pub fn get_help_topics(&self) -> &[HelpTopic] {
        &self.topics
    }

    /// `addTopic`: add a topic.
    pub fn add_topic(&mut self, topic: HelpTopic) {
        self.topics.push(topic);
    }

    /// `clear`: remove all topics.
    pub fn clear(&mut self) {
        self.topics.clear();
    }

    /// The plugin names excluded from help generation (`getIgnoredPlugins`).
    pub fn ignored_plugins(&self) -> &[String] {
        &self.ignored_plugins
    }

    /// Mark a plugin as ignored by help generation.
    pub fn add_ignored_plugin(&mut self, plugin: &str) {
        self.ignored_plugins.push(plugin.to_string());
    }
}
