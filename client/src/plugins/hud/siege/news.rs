//! What the war for the fortresses says to the player in words: its plan, a seal that has fallen,
//! a structure that is destroyed, and an application for it. The original shows each as a line of
//! the system window and a notice over the world, the seal and the application as a notice alone
//! [F OpenVSRO, e404152d5].

use bevy::prelude::*;
use packets::agent::siege::{LastName, SiegeUpdate};
use packets::agent::siege_request::{SiegeDone, SiegeResponse};

use crate::assets::textdata::characterdata::{CharacterDataRow, StructureKind};
use crate::plugins::error_text::Shown;
use crate::plugins::net::news::{News, NewsTeller, Row};
use crate::plugins::net::siege::FortressWar;
use crate::plugins::textdata::Tables;

/// The bit of a structure's state that says it is destroyed.
const DESTROYED: u16 = 1;

const BEFORE_BEGIN: Row = Row(
    Shown::Both,
    "UIIT_MSG_FORT_WAR_BEFOREBEGIN",
    "It is [%d] minutes before start of the fortress war.",
);
const BEGAN: Row = Row(
    Shown::Both,
    "UIIT_MSG_FORT_WAR_BEGIN",
    "The fortress war has just started.",
);
const BEFORE_END: Row = Row(
    Shown::Both,
    "UIIT_MSG_FORT_WAR_BEFOREEND",
    "It is [%d] minutes before end of the fortress war.",
);
const ENDED: Row = Row(
    Shown::Both,
    "UIIT_MSG_FORT_WAR_END",
    "The fortress war has just ended.",
);
const SEAL_BROKEN: Row = Row(
    Shown::Notice,
    "UIIT_MSG_FORT_STRUCTURE_STATUS_CANCEL",
    "All of the seals protecting Fortress Heart is now being removed. You can attack Fortress Heart in a minute.",
);
const STRUCTURE_DESTROYED: Row = Row(
    Shown::Both,
    "UIIT_MSG_FORT_STRUCTURE_STATUS_DESTROY",
    "[%s] is destroyed.",
);
const REMOVED: Row = Row(
    Shown::Both,
    "UIIT_MSG_FORT_STRUCTURE_DELETE_COMPLETE",
    "[%s] is removed.",
);
const CAMP_DESTROYED: Row = Row(
    Shown::Both,
    "UIIT_MSG_FORT_CAMP_STATUS_DESTROY",
    "[%s] of Guild [%s] is destroyed.",
);

/// The texts of an application that was made or taken back, to attack and to defend. The
/// original tells the first for both sides when one is made, and as a notice alone
/// [F OpenVSRO, e404152d5]. Deviation (ADR 0009): the defence has a text of its own in the
/// player's data and says what the guild did, and the line stays in the window after the notice
/// has gone.
const APPLIED: [Row; 2] = [
    Row(
        Shown::Both,
        "UIIT_MSG_FORT_OFFICIAL_WARAPPLY_COMPLETE",
        "[%s] Your application for occupation is completed.",
    ),
    Row(
        Shown::Both,
        "UIIT_MSG_FORT_OFFICIAL_UNIONAPPLY_COMPLETE",
        "[%s] Your application for defending is completed.",
    ),
];
const WITHDRAWN: [Row; 2] = [
    Row(
        Shown::Both,
        "UIIT_MSG_FORT_OFFICIAL_WARAPPLY_CANCEL",
        "[%s] The application for occupation is cancelled.",
    ),
    Row(
        Shown::Both,
        "UIIT_MSG_FORT_OFFICIAL_UNIONAPPLY_CANCEL",
        "[%s] The application for defending is cancelled.",
    ),
];

pub(super) fn tell_war_news(
    mut reader: MessageReader<SiegeUpdate>,
    war: Res<FortressWar>,
    tables: Res<Tables>,
    mut news: NewsTeller,
) {
    for update in reader.read() {
        if let Some(told) = news_of(update, &war, &tables) {
            news.tell(told);
        }
    }
}

/// The barricade that the player took down is told to it alone.
pub(super) fn tell_removals(
    mut answers: MessageReader<SiegeResponse>,
    tables: Res<Tables>,
    mut news: NewsTeller,
) {
    for answer in answers.read() {
        if let SiegeResponse::Done(SiegeDone::BarricadeRemoved { place }) = answer {
            if let Some(told) = removal_news(&tables, *place) {
                news.tell(told);
            }
        }
    }
}

fn removal_news(tables: &Tables, place: u32) -> Option<News> {
    let mut places = tables.fortress_places.of_kind(StructureKind::Barricade);
    let shows = &places.find(|known| known.id == place)?.shows;
    let (_, name) = structure(tables, tables.character_index.id(shows)?)?;
    Some(News(REMOVED, vec![name.to_owned()]))
}

/// The row of a structure, and its name.
fn structure(tables: &Tables, ref_id: i32) -> Option<(&CharacterDataRow, &str)> {
    let row = tables.character_data.get(&ref_id)?;
    let name = row.name_key().and_then(|key| tables.text_names.name(key));
    Some((row, name.unwrap_or(row.code_name().as_str())))
}

/// What the player is told of an announcement, if anything. A gate that opens or shuts is seen,
/// not told [F OpenVSRO, e404152d5].
fn news_of(update: &SiegeUpdate, war: &FortressWar, tables: &Tables) -> Option<News> {
    let said = |row, minutes: u32| Some(News(row, vec![minutes.to_string()]));
    match update {
        SiegeUpdate::WarInThirtyMinutes => said(BEFORE_BEGIN, 30),
        SiegeUpdate::WarBegins => Some(News(BEGAN, Vec::new())),
        SiegeUpdate::WarEndsInThirtyMinutes => said(BEFORE_END, 30),
        SiegeUpdate::WarEndsInTwentyMinutes => said(BEFORE_END, 20),
        SiegeUpdate::WarEndsInTenMinutes => said(BEFORE_END, 10),
        SiegeUpdate::WarEndsInOneMinute => said(BEFORE_END, 1),
        SiegeUpdate::WarEnds => Some(News(ENDED, Vec::new())),
        SiegeUpdate::SealBroken { .. } => Some(News(SEAL_BROKEN, Vec::new())),
        SiegeUpdate::Applied { fortress_id, side } => {
            Some(application_news(tables, *fortress_id, *side, APPLIED))
        }
        SiegeUpdate::Withdrawn { fortress_id, side } => {
            Some(application_news(tables, *fortress_id, *side, WITHDRAWN))
        }
        SiegeUpdate::StructureChanged {
            fortress_id,
            place,
            state,
            guild,
            ..
        } => {
            let ref_id = war.structure_at(*fortress_id, *place)?;
            structure_news(tables, ref_id, *state, guild)
        }
        _ => None,
    }
}

/// An application, by the name of its fortress and the row of its side: 0 attacks the fortress
/// and 1 defends it.
fn application_news(tables: &Tables, fortress_id: u32, side: u8, rows: [Row; 2]) -> News {
    let name = super::fortress_name(tables, fortress_id).unwrap_or_default();
    News(rows[usize::from(side != 0)], vec![name.to_owned()])
}

/// A structure that is destroyed. A command post is told by its state 0, and with the name of its
/// guild, as the original's client does [F OpenVSRO, e404152d5].
fn structure_news(tables: &Tables, ref_id: u32, state: u16, guild: &LastName) -> Option<News> {
    let (row, name) = structure(tables, i32::try_from(ref_id).ok()?)?;
    let name = name.to_owned();
    let is_camp = row.structure_kind() == Some(StructureKind::CommandPost);
    if is_camp && state == 0 {
        let guild = guild.0.clone().unwrap_or_default();
        return Some(News(CAMP_DESTROYED, vec![guild, name]));
    }
    (state & DESTROYED != 0).then(|| News(STRUCTURE_DESTROYED, vec![name]))
}

#[cfg(test)]
mod tests {
    use sro_textdata::names::TextdataNames;
    use sro_textdata::Table;

    use super::*;
    use crate::assets::textdata::characterdata::CharacterData;
    use crate::assets::textdata::siegeplaces::{BuildPlace, FortressPlaces};
    use crate::assets::textdata::test_row;
    use crate::plugins::hud::system_message::model::SystemMessageLog;
    use crate::plugins::hud::toast::ShowToast;
    use crate::plugins::textdata::{ClientCharacterData, ClientCharacterIndex, ClientTextNames};

    const GATE: u32 = 70;
    const POST: u32 = 71;

    /// A gate and a command post, by the four type ids in the columns 9 to 12 of `characterdata`.
    fn tables() -> Tables {
        let row = |id: u32, code: &str, kind: &str| -> CharacterDataRow {
            let mut fields = vec![String::from("0"); 105];
            fields[1] = id.to_string();
            fields[2] = code.to_owned();
            for (column, tid) in ["1", "2", "5", kind].into_iter().enumerate() {
                fields[9 + column] = tid.to_owned();
            }
            test_row(fields)
        };
        let rows = [
            (GATE as i32, row(GATE, "GATE_ONE", "3")),
            (POST as i32, row(POST, "POST_ONE", "5")),
        ];
        Tables {
            character_data: ClientCharacterData::from_table(CharacterData(rows.into())),
            ..default()
        }
    }

    fn changed(place: u32, state: u16, guild: Option<&str>) -> SiegeUpdate {
        SiegeUpdate::StructureChanged {
            fortress_id: 1,
            uid: 9,
            place,
            state,
            guild: LastName(guild.map(str::to_owned)),
        }
    }

    /// The war tells the minutes of its plan: 30 before it begins, and 30, 20, 10 and 1 before
    /// it ends.
    #[test]
    fn the_notices_of_the_plan_carry_their_minutes() {
        let told = |update| news_of(&update, &FortressWar::default(), &Tables::default());
        let minutes = |row, minutes: &str| Some(News(row, vec![minutes.to_owned()]));
        assert_eq!(
            told(SiegeUpdate::WarInThirtyMinutes),
            minutes(BEFORE_BEGIN, "30")
        );
        assert_eq!(
            told(SiegeUpdate::WarEndsInThirtyMinutes),
            minutes(BEFORE_END, "30")
        );
        assert_eq!(
            told(SiegeUpdate::WarEndsInTwentyMinutes),
            minutes(BEFORE_END, "20")
        );
        assert_eq!(
            told(SiegeUpdate::WarEndsInTenMinutes),
            minutes(BEFORE_END, "10")
        );
        assert_eq!(
            told(SiegeUpdate::WarEndsInOneMinute),
            minutes(BEFORE_END, "1")
        );
    }

    /// A destroyed gate is told by its name. A gate that opens or shuts is not told, nor is a
    /// place that no list has named. A command post that is gone names its guild.
    #[test]
    fn a_structure_that_is_destroyed_is_told_by_its_name() {
        let war = FortressWar::default()
            .with_structure(1, 3, GATE)
            .with_structure(1, 4, POST);
        let tables = tables();
        let told = |update| news_of(&update, &war, &tables);
        let gate = News(STRUCTURE_DESTROYED, vec!["GATE_ONE".to_owned()]);
        assert_eq!(told(changed(3, DESTROYED, None)), Some(gate));
        assert_eq!(told(changed(3, 2, None)), None, "a gate opens");
        assert_eq!(told(changed(3, 0, None)), None, "a gate shuts");
        assert_eq!(told(changed(5, DESTROYED, None)), None);
        let guild_and_post = vec!["Reds".to_owned(), "POST_ONE".to_owned()];
        let post = News(CAMP_DESTROYED, guild_and_post);
        assert_eq!(told(changed(4, 0, Some("Reds"))), Some(post));
    }

    /// A barricade that was taken down is told by the name of what stood on its place.
    #[test]
    fn a_barricade_that_was_taken_down_is_told_by_its_name() {
        let place = BuildPlace {
            id: 42,
            fortress_id: 1,
            kind: StructureKind::Barricade,
            shows: "GATE_ONE".to_owned(),
            region: 0x4548,
            at: [0.0; 3],
        };
        let index = [("GATE_ONE".to_owned(), GATE as i32)];
        let tables = Tables {
            fortress_places: FortressPlaces::default().with(place),
            character_index: ClientCharacterIndex::from_pairs(index),
            ..tables()
        };
        let removed = News(REMOVED, vec!["GATE_ONE".to_owned()]);
        assert_eq!(removal_news(&tables, 42), Some(removed));
        assert_eq!(removal_news(&tables, 43), None);
    }

    /// An application is told by the name of its fortress, in the words of its side.
    #[test]
    fn an_application_is_told_by_its_fortress_and_in_the_words_of_its_side() {
        let row = "1\t1\tFORTRESS_JANGAN\t????\tSN_FORTRESS_JANGAN\tGATE_CH\t0\t300\t30\t25\t63\t1000000\tetc\\fort_jangan.ddj\tNPC_CH_FORTRESS_OFFICIAL\t";
        let names = [(
            "SN_FORTRESS_JANGAN".to_owned(),
            "Jangan Fortress".to_owned(),
        )];
        let tables = Tables {
            fortresses: Table::parse(row).expect("a row of siegefortress.txt"),
            text_names: ClientTextNames::from_table(TextdataNames(names.into())),
            ..default()
        };
        let told = |update| news_of(&update, &FortressWar::default(), &tables);
        let fortress = || vec!["Jangan Fortress".to_owned()];
        let applied = |side| SiegeUpdate::Applied {
            fortress_id: 1,
            side,
        };
        let withdrawn = |side| SiegeUpdate::Withdrawn {
            fortress_id: 1,
            side,
        };
        assert_eq!(told(applied(0)), Some(News(APPLIED[0], fortress())));
        assert_eq!(told(applied(1)), Some(News(APPLIED[1], fortress())));
        assert_eq!(told(withdrawn(0)), Some(News(WITHDRAWN[0], fortress())));
        assert_eq!(told(withdrawn(1)), Some(News(WITHDRAWN[1], fortress())));
    }

    /// The seal is a notice alone, a structure that is destroyed a line of the window too.
    #[test]
    fn the_seal_is_a_notice_and_a_destroyed_structure_a_line_too() {
        let mut app = App::new();
        app.add_message::<SiegeUpdate>()
            .add_message::<ShowToast>()
            .init_resource::<SystemMessageLog>()
            .insert_resource(FortressWar::default().with_structure(1, 3, GATE))
            .insert_resource(tables())
            .add_systems(Update, tell_war_news);
        let notices = |app: &mut App| {
            let mut toasts = app.world_mut().resource_mut::<Messages<ShowToast>>();
            toasts.drain().count()
        };

        app.world_mut()
            .write_message(SiegeUpdate::SealBroken { fortress_id: 1 });
        app.update();
        assert_eq!(notices(&mut app), 1);
        assert!(app.world().resource::<SystemMessageLog>().is_empty());

        app.world_mut().write_message(changed(3, DESTROYED, None));
        app.update();
        assert_eq!(notices(&mut app), 1);
        assert_eq!(app.world().resource::<SystemMessageLog>().len(), 1);
    }
}
