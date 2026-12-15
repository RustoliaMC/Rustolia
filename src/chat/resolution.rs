mod path;
mod tag_text;

use super::contents::{ComponentContents, DataSource, NbtContents, ObjectInfo, TranslationArg};
use super::{CommonComponents, Component, ComponentSerialization, ComponentUtils, HoverEvent};
use crate::nbt::Compound;
use std::io;

pub(super) use path::{key as quoted_path_key, validate_nbt_path};

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ResolvedEntity {
    pub scoreboard_name: String,
    pub display_name: Component,
}

/// Access to the command source's world, permission context, and scoreboard.
pub trait ResolutionSource {
    fn select(&self, selector: &str) -> io::Result<Vec<ResolvedEntity>>;
    fn score(&self, name: &str, objective: &str) -> Option<Component>;
    fn block_data(&self, coordinates: &str) -> io::Result<Option<Compound>>;
    fn entity_data(&self, selector: &str) -> io::Result<Vec<Compound>>;
    fn storage_data(&self, id: &str) -> Compound;

    fn component_from_nbt(&self, tag: &crate::nbt::Tag) -> Result<Component, super::CodecError> {
        ComponentSerialization::from_nbt(tag)
    }

    fn scoreboard_entity(&self) -> Option<&str> {
        None
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum LimitBehavior {
    DiscardRemaining,
    #[default]
    StopProcessingAndCopyRemaining,
}

pub struct ResolutionContext<'a> {
    pub source: Option<&'a dyn ResolutionSource>,
    pub default_scoreboard_entity: Option<&'a str>,
    pub object_validator: &'a dyn Fn(&ObjectInfo) -> bool,
    pub depth_limit: usize,
    pub depth_limit_behavior: LimitBehavior,
    pub resolved_component_limit: usize,
    pub resolved_component_count: usize,
}

impl Default for ResolutionContext<'_> {
    fn default() -> Self {
        Self {
            source: None,
            default_scoreboard_entity: None,
            object_validator: &|_| true,
            depth_limit: 100,
            depth_limit_behavior: LimitBehavior::StopProcessingAndCopyRemaining,
            resolved_component_limit: 65_536,
            resolved_component_count: 0,
        }
    }
}

impl<'a> ResolutionContext<'a> {
    pub fn create(source: &'a dyn ResolutionSource) -> Self {
        Self {
            source: Some(source),
            default_scoreboard_entity: source.scoreboard_entity(),
            ..Self::default()
        }
    }

    pub fn resolve(&mut self, component: &Component) -> io::Result<Component> {
        self.resolve_at(component, 0)
    }

    fn resolve_at(&mut self, component: &Component, depth: usize) -> io::Result<Component> {
        if depth > self.depth_limit {
            return Ok(match self.depth_limit_behavior {
                LimitBehavior::DiscardRemaining => CommonComponents::ellipsis(),
                LimitBehavior::StopProcessingAndCopyRemaining => component.clone(),
            });
        }
        let mut result = self.resolve_contents(component, depth + 1)?;
        for sibling in &component.siblings {
            result.append(self.resolve_at(sibling, depth + 1)?);
        }
        let mut style = component.style.clone();
        if let Some(HoverEvent::ShowText(component)) = style.hover_event.as_deref() {
            let resolved = self.resolve_at(component, depth + 1)?;
            style.hover_event = Some(Box::new(HoverEvent::ShowText(resolved)));
        }
        Ok(result.with_style(style))
    }

    fn separator(
        &mut self,
        separator: Option<&Component>,
        depth: usize,
    ) -> io::Result<Option<Component>> {
        separator
            .filter(|component| ComponentUtils::is_valid_selector(component))
            .map(|component| self.resolve_at(component, depth))
            .transpose()
    }

    fn resolve_contents(&mut self, component: &Component, depth: usize) -> io::Result<Component> {
        Ok(match &component.contents {
            ComponentContents::Translatable(text) => {
                let mut args = text.args.clone();
                for arg in &mut args {
                    if let TranslationArg::Component(component) = arg {
                        *component = self.resolve_at(component, depth)?;
                    }
                }
                Component::translatable_with_fallback(&text.key, text.fallback.clone(), args)
            }
            ComponentContents::Selector(selector) => {
                let Some(source) = self.source else {
                    return Ok(Component::empty());
                };
                let separator = self.separator(selector.separator.as_deref(), depth)?;
                let entities = source.select(&selector.selector)?;
                ComponentUtils::format_list(entities, separator.as_ref(), |entity| {
                    entity.display_name
                })
            }
            ComponentContents::Score(score) => {
                let Some(source) = self.source else {
                    return Ok(Component::empty());
                };
                let name = if super::serialization::validate_selector(&score.name).is_ok() {
                    let mut entities = source.select(&score.name)?.into_iter();
                    let name = entities.next().map(|entity| entity.scoreboard_name);
                    if entities.next().is_some() {
                        return Err(io::Error::new(
                            io::ErrorKind::InvalidInput,
                            "expected a single score holder",
                        ));
                    }
                    name
                } else {
                    None
                };
                let name = name.as_deref().unwrap_or(&score.name);
                let name = if name == "*" {
                    self.default_scoreboard_entity.unwrap_or(name)
                } else {
                    name
                };
                source
                    .score(name, &score.objective)
                    .unwrap_or_else(Component::empty)
            }
            ComponentContents::Nbt(nbt) => return self.resolve_nbt(nbt, depth),
            ComponentContents::Object(object) => {
                let fallback = self.separator(object.fallback.as_deref(), depth)?;
                if (self.object_validator)(&object.info) {
                    Component::object(object.info.clone(), fallback)
                } else {
                    fallback.unwrap_or_else(|| Component::literal(object.info.default_fallback()))
                }
            }
            _ => component.plain_copy(),
        })
    }

    fn resolve_nbt(&mut self, nbt: &NbtContents, depth: usize) -> io::Result<Component> {
        let Some(source) = self.source else {
            return Ok(Component::empty());
        };
        if self.resolved_component_count > self.resolved_component_limit {
            return Ok(Component::empty());
        }
        self.resolved_component_count += 1;
        let data = match &nbt.source {
            DataSource::Entity(selector) => source.entity_data(&selector.0)?,
            DataSource::Block(block) => source.block_data(&block.0)?.into_iter().collect(),
            DataSource::Storage(storage) => vec![source.storage_data(&storage.0)],
        };
        let separator = self
            .separator(nbt.separator.as_deref(), depth)?
            .unwrap_or_else(|| Component::literal(", "));
        let path = path::NbtPath::parse(&nbt.path).map_err(io::Error::other)?;
        let mut result: Option<Component> = None;
        for compound in data {
            path.visit(compound, |tag| {
                let component = if nbt.interpret {
                    source
                        .component_from_nbt(tag)
                        .ok()
                        .and_then(|value| self.resolve_at(&value, depth).ok())
                } else {
                    Some(tag_text::render(tag, nbt.plain))
                };
                if let Some(component) = component {
                    if let Some(result) = &mut result {
                        result.append(separator.clone()).append(component);
                    } else {
                        result = Some(component);
                    }
                }
            });
        }
        Ok(result.unwrap_or_else(Component::empty))
    }
}
