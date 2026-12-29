//! The boxes about the crest of a guild or of its union, and the picture for one, which the master
//! puts into the folder of the game `[F OpenVSRO, e404152d5: CIFMessageBox, CGInterface]`.

use std::path::Path;

use bevy::prelude::*;
use bevy::ui_widgets::Activate;

use packets::agent::guild_crest::CrestPicture;

use super::guild_scroll::GuildScroll;
use crate::assets::crb;
use crate::assets::resinfo::interface_text::Value;
use crate::plugins::assets::sro::pk2_dir;
use crate::plugins::error_text::Shown;
use crate::plugins::hud::message_box::{change, place, MessageBoxes};
use crate::plugins::hud::system_message::alarm::CONFIRMATION;
use crate::plugins::net::guild::GuildRoster;
use crate::plugins::net::news::Row;
use crate::scenes::SceneState;

/// A key of the player's texts, with its English.
type Words = (&'static str, &'static str);

/// What sets the crest of a guild and that of a union apart.
pub struct Owner {
    file: &'static str,
    register: [&'static str; 4],
    registered: &'static str,
    pub delete: Words,
    pub deleted: Row,
    nothing_to_delete: Words,
}

const GUILD: Owner = Owner {
    file: "guildmark.bmp",
    register: [
        "UIIT_MSG_GUILD_USER_CREST",
        "UIIT_MSG_GUILD_USER_CREST_FILE",
        "UIIT_MSG_GUILD_USER_CREST_FOLDER",
        "UIIT_MSG_GUILD_CREST_REGISTER",
    ],
    registered: "UIIT_MSG_GUILD_CREST_REGISTER_COMPLETE",
    delete: ("UIIT_MSG_GUILD_CREST_DELETE", "Delete guild emblem?"),
    deleted: Row(
        Shown::Confirmation,
        "UIIT_MSG_GUILD_CREST_DELETE_COMPLETE",
        "Guild emblem has been deleted.",
    ),
    nothing_to_delete: (
        "UIIT_MSG_GUILD_DELETE_ERROR",
        "No guild emblem to be deleted.",
    ),
};
const UNION: Owner = Owner {
    file: "unionmark.bmp",
    register: [
        "UIIT_MSG_UNION_USER_CREST",
        "UIIT_MSG_UNION_USER_CREST_FOLDER",
        "UIIT_CTL_UNION_CREST_REGISTER",
        "UIIT_MSG_UNION_CREST_REGISTER",
    ],
    registered: "UIIT_MSG_UNION_CREST_REGISTER_COMPLETE",
    delete: ("UIIT_MSG_UNION_CREST_DELETE", "Delete union emblem?"),
    deleted: Row(
        Shown::Confirmation,
        "UIIT_MSG_UNION_CREST_DELETE_COMPLETE",
        "Union emblem has been deleted.",
    ),
    nothing_to_delete: (
        "UIIT_MSG_UNION_DELETE_ERROR",
        "No union emblem to be deleted.",
    ),
};

const HAS_ONE: Words = (
    "UIIT_MSG_CREST_REGISTER_OVERLAP",
    "Emblem is already registered. Please delete the existing emblem and register a new one.",
);
const NO_FILE: Words = (
    "UIIT_MSG_CREST_REGISTER_FAIL",
    "There is no file. Please check the install path and file name.",
);
const WRONG_FORMAT: Words = (
    "UIIT_MSG_CREST_REGISTER_ERROR",
    "The file does not follow the format. Please check the size and format.",
);

/// What one of the four scrolls does to a crest.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct CrestChange {
    pub of_union: bool,
    pub deletes: bool,
}

impl CrestChange {
    pub fn owner(self) -> &'static Owner {
        if self.of_union {
            &UNION
        } else {
            &GUILD
        }
    }

    /// The picture that goes out with the scroll, if one does, or why the scroll is not used.
    pub fn picture(self, roster: &GuildRoster) -> Result<Option<Box<CrestPicture>>, Words> {
        let revision = if self.of_union {
            roster.union.as_ref().map(|union| union.crest)
        } else {
            roster.data.as_ref().map(|guild| guild.crest)
        };
        let has_one = revision.is_some_and(|revision| revision != 0);
        match (self.deletes, has_one) {
            (true, true) => Ok(None),
            (true, false) => Err(self.owner().nothing_to_delete),
            (false, true) => Err(HAS_ONE),
            (false, false) => read(&pk2_dir().join(self.owner().file)).map(Some),
        }
    }
}

fn read(file: &Path) -> Result<Box<CrestPicture>, Words> {
    let drawn = std::fs::read(file).map_err(|_| NO_FILE)?;
    crb::from_bitmap(&drawn).map(Box::new).ok_or(WRONG_FORMAT)
}

const SECTION: &str = "MsgBoxINIF";
const SIZE: (f32, f32) = (460.0, 210.0);

// Its controls, by their `ID`.
const LINES: [i32; 5] = [1, 2, 3, 4, 8];
const YES: i32 = 200;
const NO: i32 = 201;
const CONFIRM: i32 = 202;

/// The box about registering a crest that is to be opened: with the scroll that a yes uses, or
/// without one when the crest is registered.
#[derive(Resource, Default)]
pub struct CrestBox(pub Option<(CrestChange, Option<GuildScroll>)>);

#[derive(Component)]
pub struct CrestBoxRoot;

/// On a button of the box: the scroll that it uses.
#[derive(Component)]
struct Uses(Option<GuildScroll>);

pub fn draw_crest_box(
    mut wanted: ResMut<CrestBox>,
    drawn: Query<(), With<CrestBoxRoot>>,
    mut boxes: MessageBoxes,
) {
    let Some((crest, scroll)) = wanted.0.filter(|_| drawn.is_empty()) else {
        return;
    };
    let needed = [1, 2, 3, 4, 8, YES, NO, CONFIRM];
    let Some(mut controls) = boxes.controls(SECTION, &needed) else {
        return;
    };
    let owner = crest.owner();
    let (lines, buttons) = match scroll {
        Some(_) => {
            let [a, b, c, ask] = owner.register;
            let lines = vec![(51, a), (68, b), (85, c), (122, ask)];
            (lines, [YES, NO])
        }
        None => {
            let lines = vec![
                (55, owner.registered),
                (90, "UIIT_MSG_CREST_REGISTER_INFORMATION_01"),
                (107, "UIIT_MSG_CREST_REGISTER_INFORMATION_02"),
                (124, "UIIT_MSG_CREST_REGISTER_INFORMATION_03"),
                (141, "UIIT_MSG_CREST_REGISTER_INFORMATION_04"),
            ];
            (lines, [CONFIRM; 2])
        }
    };
    for (id, (y, key)) in LINES.into_iter().zip(lines) {
        place(&mut controls, id, [50, y, 359, 15]);
        change(&mut controls, id, "Text", Value::Str(key.into()));
    }
    for (id, x) in [(YES, 152), (NO, 232), (CONFIRM, 192)] {
        place(&mut controls, id, [x, 159, 76, 24]);
    }

    let gone_with = DespawnOnExit(SceneState::GameWorld);
    let root = (CrestBoxRoot, gone_with, Name::from("Crest"));
    let Some(on) = boxes.open(root, SIZE, CONFIRMATION) else {
        return;
    };
    let shown = |id| LINES.contains(&id) || buttons.contains(&id);
    let drawn = boxes.draw(&on, 0.0, &controls, shown);
    let [yes, no] = buttons.map(|id| drawn.by_id[&id]);
    let mut answers = |button, uses| {
        let mut button = boxes.button(button, "ifcommon/com_button");
        button.insert(uses).observe(on_answer);
    };
    answers(no, Uses(None));
    if scroll.is_some() {
        answers(yes, Uses(scroll));
    }
    boxes.answers(&on, yes, no);
    wanted.0 = None;
}

fn on_answer(
    pressed: On<Activate>,
    answers: Query<&Uses>,
    drawn: Query<Entity, With<CrestBoxRoot>>,
    mut agreed: MessageWriter<GuildScroll>,
    mut commands: Commands,
) {
    if let Ok(Uses(scroll)) = answers.get(pressed.entity) {
        agreed.write_batch(*scroll);
    }
    for root in &drawn {
        commands.entity(root).despawn();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_file_that_is_no_crest_is_told() {
        let folder = Path::new(env!("CARGO_MANIFEST_DIR"));
        assert_eq!(read(&folder.join(GUILD.file)), Err(NO_FILE));
        assert_eq!(read(&folder.join("Cargo.toml")), Err(WRONG_FORMAT));
    }
}
