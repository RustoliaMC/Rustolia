use super::{NetworkError, PacketReader, PacketWriter, Result};
use crate::{
    chat::{
        ClickEvent, Component, ComponentContents, ComponentSerialization, HoverEvent,
        TranslationArg, contents::ObjectInfo,
    },
    nbt::{self, Tag},
};
use std::{io, thread};

const INLINE_DEPTH: usize = 32;
const COMPONENT_STACK_BYTES: usize = 16 * 1024 * 1024;

pub(super) fn read(input: &mut PacketReader<'_>) -> Result<Component> {
    let tag = input.read_nbt(nbt::Limits {
        max_bytes: u64::MAX,
        max_tags: usize::MAX,
        ..nbt::Limits::default()
    })?;
    with_component_stack(deep_nbt(&tag), || ComponentSerialization::from_nbt(&tag))
}

pub(super) fn write(output: &mut PacketWriter<'_>, component: &Component) -> Result<()> {
    let tag = with_component_stack(deep_component(component), || {
        ComponentSerialization::to_nbt(component)
    })?;
    output.write_nbt(&tag)
}

fn with_component_stack<T: Send>(
    deep: bool,
    convert: impl FnOnce() -> std::result::Result<T, crate::chat::CodecError> + Send,
) -> Result<T> {
    // The shared component codec recurses deeper than the default network
    // thread stack can support. Preserve the NBT depth limit on a scoped stack.
    let result = if deep {
        thread::scope(|scope| {
            thread::Builder::new()
                .stack_size(COMPONENT_STACK_BYTES)
                .spawn_scoped(scope, convert)?
                .join()
                .map_err(|_| NetworkError::Invalid("component codec thread panicked"))
        })?
    } else {
        convert()
    };
    result.map_err(|error| io::Error::other(error).into())
}

fn deep_nbt(tag: &Tag) -> bool {
    fn reaches(tag: &Tag, levels: usize) -> bool {
        if levels == 0 {
            return true;
        }
        match tag {
            Tag::List(children) => children.iter().any(|tag| reaches(tag, levels - 1)),
            Tag::Compound(children) => children.iter().any(|(_, tag)| reaches(tag, levels - 1)),
            _ => false,
        }
    }
    reaches(tag, INLINE_DEPTH)
}

fn deep_component(component: &Component) -> bool {
    fn reaches(component: &Component, levels: usize) -> bool {
        if levels == 0 {
            return true;
        }
        let deep_child = |child: &Component| reaches(child, levels - 1);
        if component.siblings.iter().any(deep_child) {
            return true;
        }
        let deep_contents = match &component.contents {
            ComponentContents::Translatable(text) => text
                .args
                .iter()
                .any(|arg| matches!(arg, TranslationArg::Component(child) if deep_child(child))),
            ComponentContents::Selector(text) => text.separator.as_deref().is_some_and(deep_child),
            ComponentContents::Nbt(text) => text.separator.as_deref().is_some_and(deep_child),
            ComponentContents::Object(object) => {
                object.fallback.as_deref().is_some_and(deep_child)
                    || matches!(&object.info, ObjectInfo::Player(player)
                        if player.player.iter().any(|(_, tag)| deep_nbt(tag)))
            }
            _ => false,
        };
        let deep_hover = match component.style.hover_event.as_deref() {
            Some(HoverEvent::ShowText(child)) => deep_child(child),
            Some(HoverEvent::ShowEntity(entity)) => entity.name.as_ref().is_some_and(deep_child),
            Some(HoverEvent::ShowItem(item)) => {
                item.components.iter().any(|(_, tag)| deep_nbt(tag))
            }
            None => false,
        };
        let deep_click = match &component.style.click_event {
            Some(ClickEvent::ShowDialog(tag)) => deep_nbt(tag),
            Some(ClickEvent::Custom { payload, .. }) => payload.as_ref().is_some_and(deep_nbt),
            _ => false,
        };
        deep_contents || deep_hover || deep_click
    }
    reaches(component, INLINE_DEPTH)
}
