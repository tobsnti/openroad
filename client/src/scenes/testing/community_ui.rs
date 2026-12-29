//! Idea: an offline preview of the community window with its letters. Run with
//! `SCENE=ui_testing UI_ONLY=community`. Letters come from the network alone, so
//! three of them, one opened, are seeded here. `UI_ONLY=guild_letter` shows a
//! letter to the guild instead, next to the list of its members.
//!
//! In the game an opened letter stands in the middle of the screen and darkens
//! the list behind it. Here the two stand side by side in full light, so that
//! one picture shows both. That takes a window 1374 wide at the HUD's own scale.

use bevy::prelude::*;

use packets::agent::guild::{GuildData, GuildMember, GUILD_CLASS_MEMBER};
use packets::agent::ingame::ServerTime;
use packets::agent::letter::LetterEntry;

use crate::plugins::hud::community::letter_guild::{GuildLetter, GuildLetterTick};
use crate::plugins::hud::community::letter_sub::LetterSubRoot;
use crate::plugins::hud::community::mailbox::{Letters, PickedLetter};
use crate::plugins::hud::community::model::{
    CommunityPage, CommunityState, LetterGroup, LetterSubWindow, Receivers,
};
use crate::plugins::hud::community::ui::{spawn_community_window, CommunityWindowRoot};
use crate::plugins::net::guild::GuildRoster;
use crate::scenes::SceneState;

pub enum CommunityUiPreviewPlugin {
    Letters,
    GuildLetter,
}

impl Plugin for CommunityUiPreviewPlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(
            OnEnter(SceneState::UiTesting),
            (seed_mock_letters, spawn_community_window, move_window_left).chain(),
        )
        .add_systems(
            Update,
            move_letter_right.run_if(in_state(SceneState::UiTesting)),
        );
        if let Self::GuildLetter = self {
            app.add_systems(
                OnEnter(SceneState::UiTesting),
                seed_mock_guild.after(seed_mock_letters),
            )
            .add_systems(
                Update,
                tick_two_members.run_if(in_state(SceneState::UiTesting)),
            );
        }
    }
}

/// In the server's order, oldest first. The second is the opened one, and the
/// last has not been read.
fn seed_mock_letters(
    mut letters: ResMut<Letters>,
    mut picked: ResMut<PickedLetter>,
    mut state: ResMut<CommunityState>,
) {
    letters.list = vec![
        letter("Yuwen", (24, 9, 5), true),
        letter("Solveig", (24, 19, 40), true),
        letter("Baekho", (25, 8, 12), false),
    ];
    picked.0 = Some(1);
    state.open = true;
    state.page = CommunityPage::Letter;
    state.letter_sub = LetterSubWindow::Read {
        sender: "Solveig".into(),
        text: "The caravan to Hotan leaves at nine. Bring the silk, the two spare \
               horses and enough potions for the whole way through Karakoram.\n\n\
               Tarik keeps a place for you."
            .into(),
    };
}

/// A letter of December 2026.
fn letter(sender: &str, (day, hour, minute): (u32, u32, u32), is_read: bool) -> LetterEntry {
    let packed = 26 | (12 << 6) | (day << 10) | (hour << 15) | (minute << 20);
    LetterEntry {
        sender: sender.into(),
        char_model: 1907,
        sent: ServerTime { packed },
        is_read,
    }
}

/// Three members and a letter to two of them.
fn seed_mock_guild(mut roster: ResMut<GuildRoster>, mut state: ResMut<CommunityState>) {
    let member = |(member_id, name): (u32, &str)| GuildMember {
        member_id,
        name: name.into(),
        class: GUILD_CLASS_MEMBER,
        level: 40,
        guild_points: 0,
        permissions: 0,
        contribution: 0,
        war_kills: 0,
        war_deaths: 0,
        nickname: String::new(),
        model_id: 1907,
        fortress_position: 0,
        is_offline: false,
    };
    let members = [(1, "Yuwen"), (2, "Solveig"), (3, "Baekho")].map(member);
    roster.data = Some(GuildData {
        guild_id: 1,
        name: "Roadmen".into(),
        level: 3,
        guild_points: 0,
        notice: String::new(),
        message: String::new(),
        crest: 0,
        mercenary_attr: 0,
        member_count: 3,
        members: members.into(),
        elections: vec![],
    });
    state.letter_sub = LetterSubWindow::Write {
        to: Receivers::Many(LetterGroup::Guild, vec!["Solveig".into(), "Baekho".into()]),
        text: "The caravan to Hotan leaves at nine.".into(),
    };
}

/// Goes on until the list is drawn, for which its two files have to load.
fn tick_two_members(
    drawn: Query<(), With<GuildLetterTick>>,
    mut guild_letter: ResMut<GuildLetter>,
) {
    if drawn.is_empty() {
        guild_letter.0 = Some((LetterGroup::Guild, [2, 3].into()));
    }
}

fn move_window_left(mut windows: Query<&mut Node, With<CommunityWindowRoot>>) {
    for mut node in &mut windows {
        node.right = Val::Auto;
        node.left = Val::ZERO;
    }
}

fn move_letter_right(mut letters: Query<(&mut Node, &mut BackgroundColor), Added<LetterSubRoot>>) {
    for (mut node, mut scrim) in &mut letters {
        node.justify_content = JustifyContent::FlexEnd;
        scrim.0 = Color::NONE;
    }
}
