use super::{
    ClickEvent, Component, ComponentContents, HoverEvent, Style, TextColor, TextEnvironment,
    TranslationArg,
};

pub struct ComponentUtils;

impl ComponentUtils {
    pub fn merge_styles(component: Component, inherited: &Style) -> Component {
        let merged = component.style.apply_to(inherited);
        Component {
            style: merged,
            ..component
        }
    }

    pub fn default_separator() -> Component {
        Component::literal(", ").with_color(TextColor::named("gray").unwrap())
    }

    pub fn format_list<T>(
        values: impl IntoIterator<Item = T>,
        separator: Option<&Component>,
        mut formatter: impl FnMut(T) -> Component,
    ) -> Component {
        let mut values = values.into_iter();
        let Some(first) = values.next() else {
            return Component::empty();
        };
        let first = formatter(first);
        let Some(second) = values.next() else {
            return first;
        };
        let default;
        let separator = match separator {
            Some(separator) => separator,
            None => {
                default = Self::default_separator();
                &default
            }
        };
        let mut result = Component::empty();
        result
            .append(first)
            .append(separator.clone())
            .append(formatter(second));
        for value in values {
            result.append(separator.clone()).append(formatter(value));
        }
        result
    }

    pub fn format_and_sort_list<T: Ord>(
        values: impl IntoIterator<Item = T>,
        formatter: impl FnMut(T) -> Component,
    ) -> Component {
        let mut sorted: Vec<_> = values.into_iter().collect();
        sorted.sort();
        Self::format_list(sorted, None, formatter)
    }

    pub fn format_strings<'a>(values: impl IntoIterator<Item = &'a str>) -> Component {
        let mut sorted: Vec<_> = values.into_iter().collect();
        sorted.sort_by(|a, b| a.encode_utf16().cmp(b.encode_utf16()));
        Self::format_list(sorted, None, |text| {
            Component::literal(text).with_color(TextColor::named("green").unwrap())
        })
    }

    pub fn wrap_in_square_brackets(inner: Component) -> Component {
        Component::translatable("chat.square_brackets", vec![inner.into()])
    }

    pub fn is_translation_resolvable(
        component: Option<&Component>,
        env: &TextEnvironment<'_>,
    ) -> bool {
        match component.map(|value| &value.contents) {
            Some(ComponentContents::Translatable(value)) => {
                value.fallback.is_some()
                    || env.language.and_then(|lookup| lookup(&value.key)).is_some()
            }
            _ => true,
        }
    }

    pub fn copy_on_click_text(text: &str) -> Component {
        Self::wrap_in_square_brackets(Component::literal(text).with_style(Style {
            color: TextColor::named("green"),
            click_event: Some(ClickEvent::CopyToClipboard(text.into())),
            hover_event: Some(Box::new(HoverEvent::ShowText(Component::translatable(
                "chat.copy.click",
                vec![],
            )))),
            insertion: Some(text.into()),
            ..Style::EMPTY
        }))
    }

    pub fn is_valid_selector(component: &Component) -> bool {
        match &component.contents {
            ComponentContents::Nbt(_) | ComponentContents::Selector(_) => false,
            ComponentContents::Translatable(translation) => {
                translation.args.iter().all(|arg| match arg {
                    TranslationArg::Component(inner) => Self::is_valid_selector(inner),
                    _ => true,
                })
            }
            _ => true,
        }
    }
}

pub struct CommonComponents;

macro_rules! common_translations {
    ($($name:ident => $key:literal),* $(,)?) => {
        $(pub fn $name() -> Component { Component::translatable($key, vec![]) })*
    };
}

impl CommonComponents {
    common_translations! {
        option_on => "options.on", option_off => "options.off", gui_done => "gui.done",
        gui_cancel => "gui.cancel", gui_yes => "gui.yes", gui_remove => "gui.remove",
        gui_no => "gui.no", gui_ok => "gui.ok", gui_proceed => "gui.proceed",
        gui_continue => "gui.continue", gui_back => "gui.back", gui_to_title => "gui.toTitle",
        gui_acknowledge => "gui.acknowledge", gui_open_in_browser => "chat.link.open",
        gui_copy_to_clipboard => "chat.copy", gui_copy_link_to_clipboard => "gui.copy_link_to_clipboard",
        gui_disconnect => "menu.disconnect", gui_return_to_menu => "menu.returnToMenu",
        transfer_connect_failed => "connect.failed.transfer", connect_failed => "connect.failed",
    }

    pub fn empty() -> Component {
        Component::empty()
    }
    pub fn new_line() -> Component {
        Component::literal("\n")
    }
    pub fn narration_separator() -> Component {
        Component::literal(". ")
    }
    pub fn ellipsis() -> Component {
        Component::literal("...")
    }
    pub fn space() -> Component {
        Component::literal(" ")
    }

    pub fn days(value: i64) -> Component {
        Component::translatable("gui.days", vec![value.into()])
    }
    pub fn hours(value: i64) -> Component {
        Component::translatable("gui.hours", vec![value.into()])
    }
    pub fn minutes(value: i64) -> Component {
        Component::translatable("gui.minutes", vec![value.into()])
    }

    pub fn option_status(enabled: bool) -> Component {
        if enabled {
            Self::option_on()
        } else {
            Self::option_off()
        }
    }

    pub fn disconnect_button_label(local: bool) -> Component {
        if local {
            Self::gui_return_to_menu()
        } else {
            Self::gui_disconnect()
        }
    }

    pub fn composed_option_status(name: Component, enabled: bool) -> Component {
        Component::translatable(
            if enabled {
                "options.on.composed"
            } else {
                "options.off.composed"
            },
            vec![name.into()],
        )
    }

    pub fn option_name_value(name: Component, value: Component) -> Component {
        Component::translatable("options.generic_value", vec![name.into(), value.into()])
    }

    pub fn join_for_narration(components: impl IntoIterator<Item = Component>) -> Component {
        let mut result = Component::empty();
        for component in components {
            if !result.siblings.is_empty() {
                result.append(Self::narration_separator());
            }
            result.append(component);
        }
        result
    }

    pub fn join_lines(components: impl IntoIterator<Item = Component>) -> Component {
        ComponentUtils::format_list(components, Some(&Self::new_line()), |component| component)
    }
}
