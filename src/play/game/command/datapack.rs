//! Canvas exposes only the immutable selection. RegistryDump loads the
//! built-in server data alone, irrespective of a save's historic pack list.
use super::team::{Arg, Reply, string, translated, translation};
use crate::nbt::{Compound, Tag};

pub(in crate::play) fn list() -> Reply {
    // PackLocationInfo.createChatLink and PackSource.BUILT_IN
    let mut description = Compound::new();
    description.insert("text", string(""));
    description.insert(
        "extra",
        Tag::List(vec![
            Tag::Compound(translation("dataPack.vanilla.name", vec![])),
            string("\n"),
            Tag::Compound(translation("dataPack.vanilla.description", vec![])),
        ]),
    );
    let mut hover = Compound::new();
    hover.insert("action", string("show_text"));
    hover.insert("value", Tag::Compound(description));
    let mut label = translation(
        "pack.nameAndSource",
        vec![
            string("vanilla"),
            Tag::Compound(translation("pack.source.builtin", vec![])),
        ],
    );
    label.insert("color", string("gray"));
    let mut link = translation("chat.square_brackets", vec![Tag::Compound(label)]);
    link.insert("color", string("green"));
    link.insert("insertion", string("vanilla"));
    link.insert("hover_event", Tag::Compound(hover));
    translated(
        "commands.datapack.list.enabled.success",
        "There are %s data pack(s) enabled: %s",
        [
            Arg(Tag::Int(1), "1".into()),
            Arg(Tag::Compound(link), "[vanilla (built-in)]".into()),
        ],
    )
}
