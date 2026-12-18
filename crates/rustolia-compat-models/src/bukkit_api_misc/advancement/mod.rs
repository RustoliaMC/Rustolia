//! `org.bukkit.advancement` advancement contracts.
//!
//! Advancements are registry objects: criteria, a requirement structure and an
//! optional display. [`AdvancementProgress`] tracks which criteria a player has
//! met; the advancement graph and requirement semantics are faithful, while the
//! world/player handle is opaque.

/// `AdvancementDisplayType`: the kind of advancement shown in the tree.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum AdvancementDisplayType {
    /// The green "task" frame.
    Task,
    /// The purple "challenge" frame.
    Challenge,
    /// The green "goal" frame.
    Goal,
}

/// `AdvancementDisplay`: the visual metadata for an advancement.
///
/// Paper deprecated the stored `x`/`y` location (accessing it throws), so only
/// the remaining display fields are modelled.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct AdvancementDisplay {
    title: String,
    description: String,
    icon: String,
    show_toast: bool,
    announce_chat: bool,
    hidden: bool,
    display_type: AdvancementDisplayType,
}

impl AdvancementDisplay {
    /// Build a display record.
    pub fn new(
        title: &str,
        description: &str,
        icon: &str,
        show_toast: bool,
        announce_chat: bool,
        hidden: bool,
        display_type: AdvancementDisplayType,
    ) -> Self {
        AdvancementDisplay {
            title: title.to_string(),
            description: description.to_string(),
            icon: icon.to_string(),
            show_toast,
            announce_chat,
            hidden,
            display_type,
        }
    }

    pub fn title(&self) -> &str {
        &self.title
    }

    pub fn description(&self) -> &str {
        &self.description
    }

    pub fn icon(&self) -> &str {
        &self.icon
    }

    pub fn should_show_toast(&self) -> bool {
        self.show_toast
    }

    pub fn should_announce_chat(&self) -> bool {
        self.announce_chat
    }

    pub fn is_hidden(&self) -> bool {
        self.hidden
    }

    pub fn display_type(&self) -> AdvancementDisplayType {
        self.display_type
    }
}

/// `AdvancementRequirement`: one requirement row (an `AND` of criteria).
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct AdvancementRequirement {
    required_criteria: Vec<String>,
    strict: bool,
}

impl AdvancementRequirement {
    /// Build a requirement from its criteria and strictness.
    pub fn new(required_criteria: Vec<String>, strict: bool) -> Self {
        AdvancementRequirement {
            required_criteria,
            strict,
        }
    }

    pub fn required_criteria(&self) -> &[String] {
        &self.required_criteria
    }

    pub fn is_strict(&self) -> bool {
        self.strict
    }
}

/// `AdvancementRequirements`: the requirement structure (an `OR` of rows).
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct AdvancementRequirements {
    requirements: Vec<AdvancementRequirement>,
}

impl AdvancementRequirements {
    /// Build the requirement set.
    pub fn new(requirements: Vec<AdvancementRequirement>) -> Self {
        AdvancementRequirements { requirements }
    }

    pub fn requirements(&self) -> &[AdvancementRequirement] {
        &self.requirements
    }
}

/// An advancement (`org.bukkit.advancement.Advancement`). The parent/child graph
/// is referenced by key rather than by handle.
#[derive(Clone, Debug)]
pub struct Advancement {
    key: String,
    criteria: Vec<String>,
    requirements: AdvancementRequirements,
    display: Option<AdvancementDisplay>,
    parent: Option<String>,
    children: Vec<String>,
}

impl Advancement {
    /// Construct an advancement with its criteria and requirement structure.
    pub fn new(
        key: &str,
        criteria: Vec<String>,
        requirements: AdvancementRequirements,
        display: Option<AdvancementDisplay>,
    ) -> Self {
        Advancement {
            key: key.to_string(),
            criteria,
            requirements,
            display,
            parent: None,
            children: Vec::new(),
        }
    }

    pub fn key(&self) -> &str {
        &self.key
    }

    pub fn criteria(&self) -> &[String] {
        &self.criteria
    }

    pub fn requirements(&self) -> &AdvancementRequirements {
        &self.requirements
    }

    pub fn display(&self) -> Option<&AdvancementDisplay> {
        self.display.as_ref()
    }

    pub fn parent(&self) -> Option<&str> {
        self.parent.as_deref()
    }

    pub fn set_parent(&mut self, parent: Option<String>) {
        self.parent = parent;
    }

    pub fn children(&self) -> &[String] {
        &self.children
    }

    pub fn add_child(&mut self, child: &str) {
        self.children.push(child.to_string());
    }
}

/// `AdvancementProgress`: per-player criteria progress for one advancement.
#[derive(Clone, Debug)]
pub struct AdvancementProgress {
    advancement_key: String,
    awarded: Vec<(String, i64)>,
    remaining: Vec<String>,
}

impl AdvancementProgress {
    /// Build progress for an advancement given its not-yet-awarded criteria.
    pub fn new(advancement_key: &str, remaining: Vec<String>) -> Self {
        AdvancementProgress {
            advancement_key: advancement_key.to_string(),
            awarded: Vec::new(),
            remaining,
        }
    }

    pub fn advancement_key(&self) -> &str {
        &self.advancement_key
    }

    /// `isDone`: every criterion has been awarded.
    pub fn is_done(&self) -> bool {
        self.remaining.is_empty()
    }

    /// `awardCriteria`: move `criteria` to awarded; returns whether it changed.
    pub fn award_criteria(&mut self, criteria: &str, awarded_at: i64) -> bool {
        let before = self.remaining.len();
        self.remaining.retain(|c| c != criteria);
        if self.remaining.len() == before {
            return false;
        }
        self.awarded.push((criteria.to_string(), awarded_at));
        true
    }

    /// `revokeCriteria`: move `criteria` back to remaining; returns whether it
    /// changed.
    pub fn revoke_criteria(&mut self, criteria: &str) -> bool {
        let before = self.awarded.len();
        self.awarded.retain(|(c, _)| c != criteria);
        if self.awarded.len() == before {
            return false;
        }
        if !self.remaining.iter().any(|c| c == criteria) {
            self.remaining.push(criteria.to_string());
        }
        true
    }

    /// `getDateAwarded`: when `criteria` was awarded, if it was.
    pub fn date_awarded(&self, criteria: &str) -> Option<i64> {
        self.awarded
            .iter()
            .find(|(c, _)| c == criteria)
            .map(|(_, time)| *time)
    }

    pub fn remaining_criteria(&self) -> &[String] {
        &self.remaining
    }

    pub fn awarded_criteria(&self) -> Vec<String> {
        self.awarded.iter().map(|(c, _)| c.clone()).collect()
    }
}
