//! What the server tells everybody, or whom it concerns, in the words of the user's data
//! (0x300C) [F OpenVSRO, e404152d5]: a toast and a line of the system messages, where the
//! original's client tells things of its own (id 35), not among the server's notices.

use bevy::prelude::*;

use packets::agent::ingame::NoticeUpdate;

use crate::plugins::error_text::Refusal;
use crate::plugins::hud::system_message::model::SystemMessageLog;
use crate::plugins::hud::toast::{ShowToast, ToastKind};
use crate::plugins::textdata::{ClientUiStrings, Tables};

/// The unique monsters that have sentences of their own: the key of the name,
/// and what the keys of the sentences end with [F OpenVSRO, e404152d5].
const OWN_SENTENCES: [(&str, &str); 5] = [
    ("SN_MOB_CH_TIGERWOMAN", "TIGER_GIRL"),
    ("SN_MOB_KK_ISYUTARU", "IYUTARU"),
    ("SN_MOB_OA_URUCHI", "URRUCHI"),
    ("SN_MOB_TK_BONELORD", "BONELORD"),
    ("SN_MOB_RM_TAHOMET", "TAHOMET"),
];

/// The killer's name when the server does not know it [F OpenVSRO, e404152d5].
const UNKNOWN_KILLER: &str = "???";

/// The places of a [`NoticeUpdate::TextAt`]. Everything else goes to both.
const TOAST: u8 = 1;
const LINE: u8 = 2;

/// Apply 0x300C. A code alone is told as a [`Refusal`]. A notice without a text is logged and
/// ignored.
pub fn on_notice_update(
    mut reader: MessageReader<NoticeUpdate>,
    tables: Res<Tables>,
    mut log: ResMut<SystemMessageLog>,
    mut toasts: MessageWriter<ShowToast>,
    mut refusals: MessageWriter<Refusal>,
) {
    for notice in reader.read() {
        let place = match notice {
            NoticeUpdate::Raw { code, tail } if tail.is_empty() => {
                refusals.write(Refusal::Notice(*code));
                continue;
            }
            NoticeUpdate::TextAt { place, .. } => Some(*place),
            NoticeUpdate::WorldChosen { .. } => Some(LINE),
            _ => None,
        };
        let Some(text) = text_of(&tables, notice) else {
            debug!("notice: nothing to say for {notice:?}");
            continue;
        };
        if place != Some(LINE) {
            toasts.write(ShowToast::new(ToastKind::Warning, text.clone()));
        }
        if place != Some(TOAST) {
            log.tell(text);
        }
    }
}

/// What `notice` says, if it says anything and the user's data has the text.
fn text_of(tables: &Tables, notice: &NoticeUpdate) -> Option<String> {
    let strings = &tables.ui_strings;
    let in_minutes = |key: &str, minutes: &u8| {
        let text = strings.get(key)?;
        Some(text.replacen("%d", &minutes.to_string(), 1))
    };
    match notice {
        NoticeUpdate::UniqueAppeared { ref_id } => Some(unique(tables, *ref_id, None)),
        NoticeUpdate::UniqueKilled { ref_id, player } => {
            Some(unique(tables, *ref_id, Some(player)))
        }
        NoticeUpdate::RocRages { minutes } => {
            let key = match minutes {
                0 => "UIIT_MSG_QUEST_ROC_BERSERKER_START",
                0xFF => "UIIT_MSG_QUEST_ROC_BERSERKER_AGAIN",
                _ => "UIIT_MSG_QUEST_ROC_BERSERKER",
            };
            in_minutes(key, minutes)
        }
        NoticeUpdate::RocLeaves { minutes } => in_minutes("UIIT_MSG_QUEST_ROC_BYEBYE", minutes),
        NoticeUpdate::WorldEnds { minutes } => {
            in_minutes("UIIT_MSG_EGYPT_DUNGEON_DESTROY_ALARM", minutes)
        }
        NoticeUpdate::ShrineSoon { shrine, minutes } => {
            let text = in_minutes("UIIT_MSG_EGYPT_SHRINE_ENTRANCE_ALARM", minutes)?;
            Some(text.replacen("%s", &shrine_name(tables, *shrine)?, 1))
        }
        NoticeUpdate::ShrineOpens { shrine, side, .. } => {
            // The second shrine is for the side with the better reputation.
            let (key, side) = match (shrine, side) {
                (1, 0) => ("UIIT_MSG_EGYPT_SHRINE_ENTRANCE_UNION_ALARM_04", 3),
                _ => ("UIIT_MSG_EGYPT_SHRINE_ENTRANCE_UNION_ALARM_01", *side),
            };
            let text = strings
                .get(key)?
                .replacen("%s", &side_name(strings, side)?, 1);
            Some(text.replacen("%s", &shrine_name(tables, *shrine)?, 1))
        }
        NoticeUpdate::WorldChosen { world } => {
            let tomb = tables.text_names.name(tomb_name(*world)?)?;
            let text = strings.get("UIIT_MSG_EGYPT_TOMB_ENTRANCE_CONDITION_ERROR_04")?;
            Some(text.replacen("%s", tomb, 1))
        }
        NoticeUpdate::Text { key } | NoticeUpdate::TextAt { key, .. } => {
            let text = strings.get(key).or_else(|| tables.text_names.name(key));
            text.map(str::to_string)
        }
        NoticeUpdate::ShrineSide { .. } | NoticeUpdate::Raw { .. } => None,
    }
}

/// The key of the name of a tomb of the Pharaohs, by its number in `gameworlddata.txt`. The
/// original has no name for another world here.
fn tomb_name(world: u16) -> Option<&'static str> {
    match world {
        57 => Some("SN_ZONE_21836_10"),
        58 => Some("SN_ZONE_21836_11"),
        59 => Some("SN_ZONE_21836_12"),
        _ => None,
    }
}

/// The names of the halls of a shrine, as the original joins them for the `[%s]` around them.
fn shrine_name(tables: &Tables, shrine: u8) -> Option<String> {
    let halls: &[&str] = match shrine {
        0 => &["SN_ZONE_21837_2", "SN_ZONE_21836_2"],
        1 => &["SN_ZONE_21836_4"],
        2 => &["SN_ZONE_21835_3", "SN_ZONE_21835_5"],
        _ => return None,
    };
    let names = halls.iter().map(|hall| tables.text_names.name(hall));
    Some(names.collect::<Option<Vec<_>>>()?.join("]/["))
}

/// Whom a shrine is open for ([`NoticeUpdate`]).
pub(in crate::plugins::hud) fn side_name(strings: &ClientUiStrings, side: u8) -> Option<String> {
    let keys: &[&str] = match side {
        0 => &["UIIT_STT_EGYPT_SHRINE_ENTRANCE_UNION_EMPTY"],
        1 => &["UIIT_PAG_COMPANY_MERCHANT", "UIIT_PAG_COMPANY_HENTER"],
        2 => &["UIIT_PAG_COMPANY_THIEF"],
        3 => &["UIIT_STT_EGYPT_SHRINE_ENTRANCE_UNION_ALL"],
        _ => return None,
    };
    let names = keys.iter().map(|key| strings.get(key));
    Some(names.collect::<Option<Vec<_>>>()?.join(" / "))
}

/// That the unique monster `ref_id` came up, or that `killer` killed it. One whose row is
/// missing goes by its number.
fn unique(tables: &Tables, ref_id: u32, killer: Option<&str>) -> String {
    let row = tables.character_data.get(&(ref_id as i32));
    let key = row.and_then(|row| row.name_key()).unwrap_or_default();
    let name = tables.text_names.name(key).map(str::to_string);
    let name = name.unwrap_or_else(|| ref_id.to_string());
    unique_line(&tables.ui_strings, key, &name, killer)
}

/// What the original says of a unique monster (textuisystem L1073-1089): that
/// it came up, or that `killer` killed it. `key` is the one of its `name`.
fn unique_line(
    ui_strings: &ClientUiStrings,
    key: &str,
    name: &str,
    killer: Option<&str>,
) -> String {
    let (what, fallback) = match killer {
        None => ("APPEAR", "[%s] has appeared."),
        Some(UNKNOWN_KILLER) => ("DEAD", "[%s] has disappeared."),
        Some(_) => ("ANYONE_DEAD", "[%s] has killed [%s]."),
    };
    let own = OWN_SENTENCES.iter().find(|(of, _)| *of == key);
    let own = own.and_then(|(_, end)| ui_strings.get(&format!("UIIT_MSG_{what}_{end}")));
    let any = format!("UIIT_MSG_{what}_UNIC");
    let text = own.unwrap_or_else(|| ui_strings.get_or(&any, fallback));
    let killer = killer.filter(|killer| *killer != UNKNOWN_KILLER);
    let named = killer.into_iter().chain([name]);
    named.fold(text.to_string(), |text, name| text.replacen("%s", name, 1))
}

#[cfg(test)]
mod tests {
    use bytes::Bytes;

    use super::*;
    use crate::assets::textdata::names::TextdataNames;
    use crate::plugins::error_text::refusals_told;
    use crate::plugins::textdata::ClientTextNames;

    /// The Tiger Girl and Demon Shaitan have sentences of their own, except that
    /// there is none for a Shaitan of whom nobody knows the killer.
    #[test]
    fn a_unique_monster_is_told_of_in_the_words_of_the_original() {
        let texts = ClientUiStrings::from_rows(&[
            (
                "UIIT_MSG_APPEAR_TIGER_GIRL",
                "Tiger Girl is on Tiger Mountain.",
            ),
            (
                "UIIT_MSG_ANYONE_DEAD_TIGER_GIRL",
                "[%s] defeated Tiger Girl on Tiger Mountain.",
            ),
            (
                "UIIT_MSG_DEAD_TIGER_GIRL",
                "Tiger Girl has left Tiger Mountain.",
            ),
        ]);
        let tiger = ("SN_MOB_CH_TIGERWOMAN", "Tiger Girl");
        let shaitan = ("SN_MOB_RM_TAHOMET", "Demon Shaitan");
        let ivy = ("SN_MOB_AM_IVY", "Captain Ivy");
        for ((key, name), killer, line) in [
            (tiger, None, "Tiger Girl is on Tiger Mountain."),
            (
                tiger,
                Some("Hero"),
                "[Hero] defeated Tiger Girl on Tiger Mountain.",
            ),
            (tiger, Some("???"), "Tiger Girl has left Tiger Mountain."),
            (shaitan, Some("???"), "[Demon Shaitan] has disappeared."),
            (ivy, None, "[Captain Ivy] has appeared."),
            (ivy, Some("Hero"), "[Hero] has killed [Captain Ivy]."),
        ] {
            assert_eq!(unique_line(&texts, key, name, killer), line);
        }
    }

    /// Of the two captured notices, the first is of a monster that is in no table here, and the
    /// data here has no text for the second. The third is a code alone. The fourth and fifth say
    /// themselves where they go, and the last, that the leader chose a tomb, is no toast.
    #[test]
    fn a_notice_goes_where_the_original_shows_it() {
        let mut app = App::new();
        let tomb = [("SN_ZONE_21836_10".to_string(), "tomb".to_string())];
        app.insert_resource(Tables {
            ui_strings: ClientUiStrings::from_rows(&[
                ("A", "above"),
                ("B", "below"),
                ("UIIT_MSG_EGYPT_TOMB_ENTRANCE_CONDITION_ERROR_04", "to %s"),
            ]),
            text_names: ClientTextNames::from_table(TextdataNames(tomb.into())),
            ..default()
        })
        .init_resource::<SystemMessageLog>()
        .add_message::<NoticeUpdate>()
        .add_message::<ShowToast>()
        .add_message::<Refusal>()
        .add_systems(Update, on_notice_update);
        let bodies: [&[u8]; 6] = [
            &[0x05, 0x0C, 0x43, 0x95, 0, 0],
            &[0x18, 0x0C, 2, 3],
            &[0x01, 0x0C],
            &[0x1C, 0x0C, 1, 1, 0, b'A'],
            &[0x1C, 0x0C, 2, 1, 0, b'B'],
            &[0x1B, 0x0C, 57, 0],
        ];
        for body in bodies {
            let notice = NoticeUpdate::try_from(Bytes::from_static(body)).unwrap();
            app.world_mut().write_message(notice);
        }
        app.update();

        let log = app.world().resource::<SystemMessageLog>();
        let lines: Vec<_> = log.iter().map(|line| line.text.as_str()).collect();
        assert_eq!(lines, ["[38211] has appeared.", "below", "to tomb"]);
        let mut toasts = app.world_mut().resource_mut::<Messages<ShowToast>>();
        let shown: Vec<_> = toasts.drain().map(|toast| toast.text).collect();
        assert_eq!(shown, ["[38211] has appeared.", "above"]);
        assert_eq!(refusals_told(&mut app), [Refusal::Notice(0x0C01)]);
    }

    /// Whoever reads them sees the shrines and the sides as the original names them. The minutes
    /// of the Roc have two values that are none.
    #[test]
    fn a_notice_is_told_in_the_words_of_the_original() {
        let halls = [
            ("SN_ZONE_21837_2", "A"),
            ("SN_ZONE_21836_2", "B"),
            ("SN_ZONE_21836_4", "C"),
        ];
        let halls = halls.map(|(key, name)| (key.to_string(), name.to_string()));
        let tables = Tables {
            ui_strings: ClientUiStrings::from_rows(&[
                ("UIIT_MSG_QUEST_ROC_BERSERKER", "In [%d] Mins"),
                ("UIIT_MSG_QUEST_ROC_BERSERKER_START", "Started"),
                ("UIIT_MSG_QUEST_ROC_BERSERKER_AGAIN", "Advanced"),
                ("UIIT_MSG_EGYPT_SHRINE_ENTRANCE_ALARM", "[%s]: %d left"),
                ("UIIT_MSG_EGYPT_SHRINE_ENTRANCE_UNION_ALARM_01", "%s: [%s]"),
                (
                    "UIIT_MSG_EGYPT_SHRINE_ENTRANCE_UNION_ALARM_04",
                    "%s not: [%s]",
                ),
                ("UIIT_STT_EGYPT_SHRINE_ENTRANCE_UNION_ALL", "All"),
                ("UIIT_PAG_COMPANY_MERCHANT", "Traders"),
                ("UIIT_PAG_COMPANY_HENTER", "Hunters"),
            ]),
            text_names: ClientTextNames::from_table(TextdataNames(halls.into())),
            ..default()
        };
        let opens = |shrine, side| NoticeUpdate::ShrineOpens {
            shrine,
            side,
            times: None,
        };
        let soon = NoticeUpdate::ShrineSoon {
            shrine: 0,
            minutes: 5,
        };
        let key = "SN_ZONE_21836_4".to_string();
        for (notice, text) in [
            (NoticeUpdate::RocRages { minutes: 5 }, Some("In [5] Mins")),
            (NoticeUpdate::RocRages { minutes: 0 }, Some("Started")),
            (NoticeUpdate::RocRages { minutes: 0xFF }, Some("Advanced")),
            (soon, Some("[A]/[B]: 5 left")),
            (opens(0, 1), Some("Traders / Hunters: [A]/[B]")),
            (opens(1, 0), Some("All not: [C]")),
            (NoticeUpdate::Text { key }, Some("C")),
            (NoticeUpdate::WorldEnds { minutes: 5 }, None),
        ] {
            assert_eq!(text_of(&tables, &notice).as_deref(), text, "{notice:?}");
        }
    }
}
