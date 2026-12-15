use super::contents::{
    ComponentContents, KeybindContents, NbtContents, ObjectContents, ObjectInfo, PlainTextContents,
    ScoreContents, SelectorContents, TranslatableContents, TranslationArg, TranslationPart,
};
use super::{FormattedText, KeybindResolver, Style, TextColor};
use std::{error::Error, fmt, ops::ControlFlow};

pub type MutableComponent = Component;
type LanguageLookup<'a> = dyn Fn(&str) -> Option<String> + 'a;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Component {
    pub contents: ComponentContents,
    pub siblings: Vec<Component>,
    pub style: Style,
}

#[derive(Clone, Copy, Default)]
pub struct TextEnvironment<'a> {
    pub language: Option<&'a LanguageLookup<'a>>,
    pub keybinds: Option<&'a dyn KeybindResolver>,
}

type Visitor<'a> = dyn FnMut(Option<&Style>, &str) -> ControlFlow<()> + 'a;

impl Component {
    pub fn create(contents: ComponentContents) -> Self {
        Self {
            contents,
            siblings: Vec::new(),
            style: Style::EMPTY,
        }
    }

    pub fn literal(text: impl Into<String>) -> Self {
        Self::create(ComponentContents::Plain(PlainTextContents::new(text)))
    }

    pub fn empty() -> Self {
        Self::literal("")
    }

    pub fn null_to_empty(text: Option<&str>) -> Self {
        Self::literal(text.unwrap_or(""))
    }

    pub fn translatable(key: impl Into<String>, args: Vec<TranslationArg>) -> Self {
        Self::translatable_with_fallback(key, None, args)
    }

    pub fn translatable_with_fallback(
        key: impl Into<String>,
        fallback: Option<String>,
        args: Vec<TranslationArg>,
    ) -> Self {
        Self::create(ComponentContents::Translatable(TranslatableContents {
            key: key.into(),
            fallback,
            args,
        }))
    }

    pub fn keybind(name: impl Into<String>) -> Self {
        Self::create(ComponentContents::Keybind(KeybindContents::new(name)))
    }

    pub fn score(name: impl Into<String>, objective: impl Into<String>) -> Self {
        Self::create(ComponentContents::Score(ScoreContents {
            name: name.into(),
            objective: objective.into(),
        }))
    }

    pub fn selector(selector: impl Into<String>, separator: Option<Self>) -> Self {
        Self::create(ComponentContents::Selector(SelectorContents {
            selector: selector.into(),
            separator: separator.map(Box::new),
        }))
    }

    pub fn nbt(contents: NbtContents) -> Self {
        Self::create(ComponentContents::Nbt(contents))
    }

    pub fn object(info: ObjectInfo, fallback: Option<Self>) -> Self {
        Self::create(ComponentContents::Object(ObjectContents {
            info,
            fallback: fallback.map(Box::new),
        }))
    }

    pub fn append(&mut self, child: Self) -> &mut Self {
        self.siblings.push(child);
        self
    }

    pub fn append_text(&mut self, text: &str) -> &mut Self {
        if !text.is_empty() {
            self.append(Self::literal(text));
        }
        self
    }

    pub fn set_style(&mut self, style: Style) -> &mut Self {
        self.style = style;
        self
    }

    pub fn with_style(mut self, patch: Style) -> Self {
        self.style = patch.apply_to(&self.style);
        self
    }

    pub fn with_color(mut self, color: TextColor) -> Self {
        self.style.color = Some(color);
        self
    }

    pub fn without_shadow(mut self) -> Self {
        self.style.shadow_color = Some(0);
        self
    }

    pub fn plain_copy(&self) -> Self {
        Self::create(self.contents.clone())
    }

    pub fn try_collapse_to_string(&self) -> Option<&str> {
        match &self.contents {
            ComponentContents::Plain(text) if self.siblings.is_empty() && self.style.is_empty() => {
                Some(text.text())
            }
            _ => None,
        }
    }

    pub fn iter(&self) -> impl Iterator<Item = &Self> {
        let mut stack = vec![self];
        std::iter::from_fn(move || {
            let next = stack.pop()?;
            stack.extend(next.siblings.iter().rev());
            Some(next)
        })
    }

    pub fn get_string(&self) -> String {
        self.get_string_with(&TextEnvironment::default())
    }

    pub fn get_string_with(&self, env: &TextEnvironment<'_>) -> String {
        self.formatted().get_string_with(env)
    }

    pub fn get_utf16_limited(&self, limit: usize, env: &TextEnvironment<'_>) -> Vec<u16> {
        let mut result = Vec::new();
        let _ = self.visit(env, &mut |text| {
            result.extend(text.encode_utf16().take(limit - result.len()));
            if result.len() == limit {
                ControlFlow::Break(())
            } else {
                ControlFlow::Continue(())
            }
        });
        result
    }

    pub fn formatted(&self) -> FormattedText<'_> {
        FormattedText::Component(self)
    }

    pub fn visit<B>(
        &self,
        env: &TextEnvironment<'_>,
        visitor: &mut dyn FnMut(&str) -> ControlFlow<B>,
    ) -> ControlFlow<B> {
        self.visit_styled_or_plain(env, None, &mut |_, text| visitor(text))
    }

    pub fn visit_styled<B>(
        &self,
        env: &TextEnvironment<'_>,
        parent: &Style,
        visitor: &mut dyn FnMut(&Style, &str) -> ControlFlow<B>,
    ) -> ControlFlow<B> {
        self.visit_styled_or_plain(env, Some(parent), &mut |style, text| {
            visitor(style.unwrap_or(&Style::EMPTY), text)
        })
    }

    pub fn to_flat_list(&self, root: &Style, env: &TextEnvironment<'_>) -> Vec<Self> {
        let mut list = Vec::new();
        let _ = self.visit_styled(env, root, &mut |style, text| {
            if !text.is_empty() {
                list.push(Self::literal(text).with_style(style.clone()));
            }
            ControlFlow::<()>::Continue(())
        });
        list
    }

    pub fn contains(&self, other: &Self, env: &TextEnvironment<'_>) -> bool {
        if self == other {
            return true;
        }
        let inner = other.to_flat_list(&self.style, env);
        inner.is_empty()
            || self
                .to_flat_list(&Style::EMPTY, env)
                .windows(inner.len())
                .any(|part| part == inner)
    }

    fn visit_styled_or_plain<B>(
        &self,
        env: &TextEnvironment<'_>,
        parent: Option<&Style>,
        visitor: &mut dyn FnMut(Option<&Style>, &str) -> ControlFlow<B>,
    ) -> ControlFlow<B> {
        let mut result = ControlFlow::Continue(());
        let _ = self.visit_inner(env, parent, &mut |style, text| {
            result = visitor(style, text);
            if result.is_break() {
                ControlFlow::Break(())
            } else {
                ControlFlow::Continue(())
            }
        });
        result
    }

    fn visit_inner(
        &self,
        env: &TextEnvironment<'_>,
        parent: Option<&Style>,
        visitor: &mut Visitor<'_>,
    ) -> ControlFlow<()> {
        let style = parent.map(|p| self.style.apply_to(p));
        let style = style.as_ref();
        match &self.contents {
            ComponentContents::Plain(text) if !text.text().is_empty() => {
                visitor(style, text.text())?
            }
            ComponentContents::Selector(selector) => visitor(style, &selector.selector)?,
            ComponentContents::Keybind(key) => match env.keybinds {
                Some(resolver) => key.value(resolver).visit_inner(env, style, visitor)?,
                None => visitor(style, &key.name)?,
            },
            ComponentContents::Object(object) => {
                if let Some(style) = style {
                    let marked = Style {
                        font: Some(object.info.font_description()),
                        ..style.clone()
                    };
                    visitor(Some(&marked), "\u{fffc}")?;
                } else if let Some(fallback) = &object.fallback {
                    fallback.visit_inner(env, None, visitor)?;
                } else {
                    visitor(None, &object.info.default_fallback())?;
                }
            }
            ComponentContents::Translatable(translation) => {
                let localized = env.language.and_then(|lookup| lookup(&translation.key));
                let template = localized
                    .as_deref()
                    .or(translation.fallback.as_deref())
                    .unwrap_or(&translation.key);
                let parts = translation
                    .decompose(template)
                    .unwrap_or_else(|_| vec![TranslationPart::Text(template)]);
                // Each plain translatable visit has its own Canvas segment limit.
                if style.is_none() {
                    let mut seen = 0;
                    let result = Self::visit_parts(parts, env, style, &mut |style, text| {
                        seen += 1;
                        if seen <= 33 {
                            visitor(style, text)
                        } else {
                            ControlFlow::Break(())
                        }
                    });
                    if seen > 33 {
                        visitor(None, "...")?;
                    } else {
                        result?;
                    }
                } else {
                    Self::visit_parts(parts, env, style, visitor)?;
                }
            }
            _ => {}
        }
        for sibling in &self.siblings {
            sibling.visit_inner(env, style, visitor)?;
        }
        ControlFlow::Continue(())
    }

    fn visit_parts(
        parts: Vec<TranslationPart<'_>>,
        env: &TextEnvironment<'_>,
        style: Option<&Style>,
        visitor: &mut Visitor<'_>,
    ) -> ControlFlow<()> {
        for part in parts {
            match part {
                TranslationPart::Text(text) => visitor(style, text)?,
                TranslationPart::Arg(TranslationArg::String(text)) => visitor(style, text)?,
                TranslationPart::Arg(TranslationArg::Utf16(text)) => {
                    visitor(style, &text.to_string_lossy())?
                }
                TranslationPart::Arg(TranslationArg::Component(component)) => {
                    component.visit_inner(env, style, visitor)?
                }
                TranslationPart::Arg(TranslationArg::Boolean(value)) => {
                    visitor(style, if *value { "true" } else { "false" })?
                }
                TranslationPart::Arg(TranslationArg::Number(value)) => {
                    visitor(style, &value.to_string())?
                }
                TranslationPart::Arg(TranslationArg::NbtNumber(value)) => {
                    visitor(style, &super::serialization::numeric_text(value))?
                }
                TranslationPart::Arg(TranslationArg::Null) => visitor(style, "null")?,
            }
        }
        ControlFlow::Continue(())
    }
}

#[derive(Debug)]
pub struct ThrowingComponent {
    pub component: Component,
    cause: Option<Box<dyn Error + Send + Sync>>,
}

impl ThrowingComponent {
    pub fn new(component: Component) -> Self {
        Self {
            component,
            cause: None,
        }
    }

    pub fn with_cause(component: Component, cause: impl Error + Send + Sync + 'static) -> Self {
        Self {
            component,
            cause: Some(Box::new(cause)),
        }
    }
}

impl fmt::Display for ThrowingComponent {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.component.get_string())
    }
}
impl Error for ThrowingComponent {
    fn source(&self) -> Option<&(dyn Error + 'static)> {
        self.cause.as_deref().map(|cause| cause as _)
    }
}
