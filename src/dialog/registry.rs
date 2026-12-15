//! Dialog registry IDs, dispatch registrations, and vanilla built-in entries.

use crate::chat::{CommonComponents, Component};

use super::{
    ActionButton, CommonButtonData, CommonDialogData, Dialog, DialogHolderSet, DialogListDialog,
    ServerLinksDialog,
};

pub const DIALOG_REGISTRY: &str = "minecraft:dialog";
pub const DIALOG_TYPE_REGISTRY: &str = "minecraft:dialog_type";
pub const DIALOG_ACTION_TYPE_REGISTRY: &str = "minecraft:dialog_action_type";
pub const DIALOG_BODY_TYPE_REGISTRY: &str = "minecraft:dialog_body_type";
pub const INPUT_CONTROL_TYPE_REGISTRY: &str = "minecraft:input_control_type";

pub struct DialogTypes;

impl DialogTypes {
    pub const REGISTRY: &str = DIALOG_TYPE_REGISTRY;
    pub const IDS: [&str; 5] = [
        "minecraft:notice",
        "minecraft:server_links",
        "minecraft:dialog_list",
        "minecraft:multi_action",
        "minecraft:confirmation",
    ];
}

pub struct Dialogs;

impl Dialogs {
    pub const REGISTRY: &str = DIALOG_REGISTRY;
    pub const SERVER_LINKS: &str = "minecraft:server_links";
    pub const CUSTOM_OPTIONS: &str = "minecraft:custom_options";
    pub const QUICK_ACTIONS: &str = "minecraft:quick_actions";
    pub const PAUSE_SCREEN_ADDITIONS_TAG: &str = "minecraft:pause_screen_additions";
    pub const QUICK_ACTIONS_TAG: &str = "minecraft:quick_actions";
    pub const BIG_BUTTON_WIDTH: i32 = 310;

    pub fn bootstrap() -> [(&'static str, Dialog); 3] {
        fn common(title: &str, external_title: &str) -> CommonDialogData {
            CommonDialogData {
                external_title: Some(Component::translatable(external_title, vec![])),
                ..CommonDialogData::new(Component::translatable(title, vec![]))
            }
        }

        fn back() -> Option<ActionButton> {
            Some(ActionButton {
                button: CommonButtonData::new(CommonComponents::gui_back(), 200),
                action: None,
            })
        }

        let dialog_list = |title, external_title, tag: &str| {
            Dialog::DialogList(DialogListDialog {
                common: common(title, external_title),
                dialogs: DialogHolderSet::Tag(tag.to_owned()),
                exit_action: back(),
                columns: 1,
                button_width: Self::BIG_BUTTON_WIDTH,
            })
        };

        [
            (
                Self::SERVER_LINKS,
                Dialog::ServerLinks(ServerLinksDialog {
                    common: common("menu.server_links.title", "menu.server_links"),
                    exit_action: back(),
                    columns: 1,
                    button_width: Self::BIG_BUTTON_WIDTH,
                }),
            ),
            (
                Self::CUSTOM_OPTIONS,
                dialog_list(
                    "menu.custom_options.title",
                    "menu.custom_options",
                    Self::PAUSE_SCREEN_ADDITIONS_TAG,
                ),
            ),
            (
                Self::QUICK_ACTIONS,
                dialog_list(
                    "menu.quick_actions.title",
                    "menu.quick_actions",
                    Self::QUICK_ACTIONS_TAG,
                ),
            ),
        ]
    }
}
