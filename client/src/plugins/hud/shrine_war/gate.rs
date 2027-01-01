//! What the gates of Egypt tell whoever selects them `[F OpenVSRO, e404152d5]`.
//!
//! Idea: a gate puts numbers in front of its options when the player selects it, and they are kept
//! in [`GateUsers`]. The window of the NPC reads them from there when it draws its lines, as it
//! does for the safe trades of a trader. The gates of the desert tell how the players are split
//! between the two sides, the gate of Seth how many are in its temple. The gate to the Pharaoh's
//! tombs tells how many of them are open to the player, who cannot choose the others.

use bevy::prelude::*;
use packets::agent::ingame::{DesertGateUsers, SelectEntityResponse, SethGateUsers};

use crate::plugins::hud::npc_dialog::model::DialogPage;
use crate::plugins::hud::system_message::model::format_template;
use crate::plugins::net::entities::{CharacterRef, NetworkEntities};
use crate::plugins::textdata::{ClientUiStrings, Tables};

/// The gate of the traders and hunters, and the gate of the thieves.
pub(super) const DESERT_GATES: [&str; 2] = [
    "STORE_DESERT_MERCHANT_HUNTER_GATE",
    "STORE_DESERT_THIEF_GATE",
];
pub(super) const SETH_GATE: &str = "INS_TEMPLE_SETH_TELEPORT";
pub(super) const TOMB_GATE: &str = "STORE_TOMB_GATE_IN";

/// From how many players on the desert gates tell how they are split `[F OpenVSRO, e404152d5]`.
const SPLIT_FROM: u32 = 30;

const MERCHANTS: (&str, &str) = ("UIIT_PAG_COMPANY_MERCHANT", "Trader Guild");
const HUNTERS: (&str, &str) = ("UIIT_PAG_COMPANY_HENTER", "Hunter Guild");
const THIEVES: (&str, &str) = ("UIIT_PAG_COMPANY_THIEF", "Thief Guild");
const INSIDE: (&str, &str) = (
    "UIIT_STT_EGYPT_SHRINE_SETH_ENTRANCE_NUMBER",
    "[number of people inside] %d / %d",
);

/// What the gates told last. A gate that has not told anything has told zeros.
#[derive(Resource, Default, Clone, Copy, Debug, PartialEq, Eq)]
pub struct GateUsers {
    desert: DesertGateUsers,
    seth: SethGateUsers,
    /// How many of the tombs are open to the player.
    tombs: u8,
}

impl GateUsers {
    /// The words above the lines of the gate with this code name, if it has any: the desert gates
    /// and the gate of Seth above their first page.
    pub(in crate::plugins::hud) fn notes(
        &self,
        code_name: Option<&str>,
        page: &DialogPage,
        strings: &ClientUiStrings,
    ) -> Option<String> {
        match (code_name?, page) {
            (code_name, DialogPage::Options) if DESERT_GATES.contains(&code_name) => {
                split(self.desert, strings)
            }
            (SETH_GATE, DialogPage::Options) => inside(self.seth, strings),
            _ => None,
        }
    }

    /// Whether the player can choose the way `way`, from 0 on, of the gate with this code name.
    /// The tombs open one after the other, and any other gate has all its ways open.
    pub(in crate::plugins::hud) fn is_open(&self, code_name: Option<&str>, way: usize) -> bool {
        code_name != Some(TOMB_GATE) || way < usize::from(self.tombs)
    }

    /// The player chose a way. What the gates told of others is gone, and the tombs stay open.
    pub(in crate::plugins::hud) fn way_chosen(&mut self) {
        let tombs = self.tombs;
        *self = Self {
            tombs,
            ..Self::default()
        };
    }
}

/// How many bytes of its numbers the gate with this code name has before its services.
pub(in crate::plugins::hud) fn told_ahead(code_name: Option<&str>) -> usize {
    match code_name {
        Some(code_name) if DESERT_GATES.contains(&code_name) => 4,
        Some(SETH_GATE) => 2,
        Some(TOMB_GATE) => 1,
        _ => 0,
    }
}

/// How the players are split between the two sides, in percent, once there are enough of them to
/// say it. The share of the traders and hunters is rounded down, as the original does.
fn split(users: DesertGateUsers, strings: &ClientUiStrings) -> Option<String> {
    let total = u32::from(users.hunter_side) + u32::from(users.thief_side);
    if total < SPLIT_FROM {
        return None;
    }
    let hunters = (f32::from(users.hunter_side) / total as f32 * 100.0) as u32;
    let thieves = 100 - hunters;
    let word = |(key, english): (&str, &'static str)| strings.get_or(key, english);
    let (merchants, hunter, thief) = (word(MERCHANTS), word(HUNTERS), word(THIEVES));
    Some(format!(
        "{merchants} / {hunter} {hunters}%\n{thief} {thieves}%"
    ))
}

/// How many are in the temple, and how many may be. A gate that has told nothing has no room.
fn inside(users: SethGateUsers, strings: &ClientUiStrings) -> Option<String> {
    if users.room == 0 {
        return None;
    }
    let (key, english) = INSIDE;
    let numbers = [users.inside, users.room].map(|number| number.to_string());
    let numbers = numbers.each_ref().map(|number| &number[..]);
    Some(format_template(strings.get_or(key, english), &numbers))
}

/// 0xB045: the numbers that stand in front of the options of the gates that have them.
pub(super) fn on_gate_answer(
    mut answers: MessageReader<SelectEntityResponse>,
    entities: Res<NetworkEntities>,
    refs: Query<&CharacterRef>,
    tables: Res<Tables>,
    mut gates: ResMut<GateUsers>,
) {
    for answer in answers.read() {
        let owner = entities
            .get(answer.unique_id)
            .and_then(|gate| refs.get(gate).ok());
        let code_name = owner.and_then(|owner| tables.teleport.owner_codename(owner.0 as i32));
        let mut told = *gates;
        match code_name {
            Some(code_name) if DESERT_GATES.contains(&code_name) => {
                told.desert = answer.desert_gate_users().unwrap_or(told.desert);
            }
            Some(SETH_GATE) => told.seth = answer.seth_gate_users().unwrap_or(told.seth),
            Some(TOMB_GATE) => told.tombs = answer.open_tombs().unwrap_or(told.tombs),
            _ => {}
        }
        gates.set_if_neq(told);
    }
}
