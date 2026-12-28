//! The hints for new players. What happens to the player may come with a topic of the help book
//! (`eventguidedata.txt`): the first step, a new level, an NPC, an item. The server keeps which
//! ones a character has had. The client asks it for one (0x70EA), and with the answer (0xB0EA) the
//! hint shows: a mark at the edge of the screen leads to the topic, or the book opens by itself
//! where the player has chosen that [F OpenVSRO, e404152d5].

use std::ops::RangeInclusive;

use bevy::ecs::system::SystemParam;
use bevy::prelude::*;
use bevy::ui_widgets::Activate;
use packets::agent::guide::{GameGuideFlagRequest, GameGuideFlagResponse};
use packets::agent::ingame::{MovementResponse, ReceiveExperience, SelectEntityResponse};
use packets::agent::job::JobJoinResponse;
use packets::agent::quest::{QuestJournalUpdate, QUEST_UPDATE_ADD};
use packets::agent::stall::StallTalkResponse;

use crate::net::out::NetOut;
use crate::plugins::hud::action::ActionOrder;
use crate::plugins::hud::edge_marks::{mark, EdgeMarks};
use crate::plugins::hud::game_guide::GameGuideWindowState;
use crate::plugins::hud::party::model::PartyWindowState;
use crate::plugins::hud::player_mini_info::PlayerVitals;
use crate::plugins::hud::underbar::model::{on_experience_gain, PlayerProgress};
use crate::plugins::net::character_info::CharacterInfo;
use crate::plugins::net::entities::{CharacterRef, EntityAilments, NetworkEntities};
use crate::plugins::net::inventory::{Inventory, BAG_FIRST_SLOT};
use crate::plugins::options_game::toggle_on;
use crate::plugins::player::Player;
use crate::plugins::settings::options::GameOptions;
use crate::plugins::textdata::Tables;
use crate::scenes::SceneState;

/// The category of the help book that holds the hints, and the first of them.
pub const CATEGORY: u32 = 50000;
const FIRST: u32 = CATEGORY + 1;

/// `OpenTheGuideCheckbox` of the options.
const OPENS_THE_BOOK: u16 = 2025;

const ART: [&str; 2] = [
    "media://icon/etc/eventguide_1.ddj",
    "media://icon/etc/eventguide_2.ddj",
];

/// The towns, by the low and the high byte of a region [F OpenVSRO, e404152d5].
const TOWNS: [(RangeInclusive<u8>, RangeInclusive<u8>); 5] = [
    (0xA7..=0xA9, 0x61..=0x62),
    (0x4D..=0x50, 0x67..=0x6B),
    (0x6B..=0x6C, 0x6A..=0x6B),
    (0x86..=0x88, 0x5B..=0x5E),
    (0x98..=0x99, 0x66..=0x67),
];

/// What a hint comes with [V PK2, eventguidedata.txt].
#[derive(Clone, Copy)]
enum Kind {
    Level = 1,
    Quest = 2,
    Npc = 3,
    Item = 4,
    Job = 5,
    State = 6,
    Action = 7,
    Window = 8,
    Other = 9,
}

/// The hints that the player has had: bit n is the topic `FIRST + n`.
#[derive(Resource, Default)]
pub struct SeenHints(u64);

impl SeenHints {
    pub fn has(&self, topic: u32) -> bool {
        self.0 & flag(topic) != 0
    }
}

/// Those that the server has yet to answer for.
#[derive(Resource, Default)]
struct AskedHints(u64);

fn flag(topic: u32) -> u64 {
    1 << (topic - FIRST)
}

/// The mark that leads to the topic of the last hint.
#[derive(Component)]
struct HintMark(u32);

#[derive(SystemParam)]
struct Hints<'w> {
    seen: ResMut<'w, SeenHints>,
    asked: ResMut<'w, AskedHints>,
    tables: Res<'w, Tables>,
    out: NetOut<'w>,
}

impl Hints<'_> {
    /// Ask for the hint that comes with `which`, if there is one that the player may have. A topic
    /// without a page in the book is none.
    fn ask(&mut self, kind: Kind, which: &str) -> bool {
        let Some(row) = self.tables.hints.of(kind as u8, which) else {
            return false;
        };
        let mut pages = self.tables.game_guide.nodes().iter();
        let page = pages.any(|page| page.enabled && page.id == row.topic);
        let flags = flag(row.topic);
        let had = self.seen.has(row.topic) && !row.again;
        if !page || had || self.asked.0 & flags != 0 {
            return false;
        }
        self.asked.0 |= flags;
        self.out.send(GameGuideFlagRequest { flags });
        true
    }
}
