//! What the war for the fortresses says to the player in words: its plan, a seal that has fallen,
//! a structure that is destroyed, an application for it, a rank in it, and the cave of the
//! fortress that opens or closes. The original shows each as a line of the system window and a
//! notice over the world, the seal and the application as a notice alone, and the taxes of a
//! fortress as a line alone [F OpenVSRO, e404152d5].

use bevy::prelude::*;
use packets::agent::siege::{LastName, SiegeRank, SiegeUpdate};
use packets::agent::siege_request::{SiegeDone, SiegeResponse};

use crate::assets::textdata::characterdata::{CharacterDataRow, StructureKind};
use crate::plugins::error_text::Shown;
use crate::plugins::hud::gold_amount::format_thousands;
use crate::plugins::net::character_info::CharacterInfo;
use crate::plugins::net::news::{News, NewsTeller, Row};
use crate::plugins::net::siege::{FortressTax, FortressWar};
use crate::plugins::player::Player;
use crate::plugins::textdata::Tables;

/// The bit of a structure's state that says it is destroyed.
const DESTROYED: u16 = 1;

const BEFORE_BEGIN: Row = Row(
    Shown::Both,
    "UIIT_MSG_FORT_WAR_BEFOREBEGIN",
    "The fortress war starts in [%d] minutes.",
);
const BEGAN: Row = Row(
    Shown::Both,
    "UIIT_MSG_FORT_WAR_BEGIN",
    "The fortress war begins now.",
);
const BEFORE_END: Row = Row(
    Shown::Both,
    "UIIT_MSG_FORT_WAR_BEFOREEND",
    "The fortress war ends in [%d] minutes.",
);
const ENDED: Row = Row(
    Shown::Both,
    "UIIT_MSG_FORT_WAR_END",
    "The fortress war is over.",
);
const SEAL_BROKEN: Row = Row(
    Shown::Notice,
    "UIIT_MSG_FORT_STRUCTURE_STATUS_CANCEL",
    "The seals on the fortress heart are opening. You can attack it in a minute.",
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
const RATE_SET: Row = Row(
    Shown::Line,
    "UIIT_MSG_FORT_MANAGER_TAXCHANGE_COMPLETE",
    "[%s] now takes [%d]%% tax.",
);
const BLESSED: Row = Row(
    Shown::Line,
    "UIIT_MSG_FORTRESS_BUFF",
    "The fortress has blessed you.",
);
const GREETING_SET: Row = Row(
    Shown::Line,
    "UIIT_MSG_GUILD_INTRODUCE_CHANGE",
    "The guild's text is saved.",
);
const TAXES_TAKEN: Row = Row(
    Shown::Line,
    "UIIT_MSG_FORT_MANAGER_TAXLEVY_COMPLETE",
    "You collected [%s] gold in taxes.",
);
const CAMP_DESTROYED: Row = Row(
    Shown::Both,
    "UIIT_MSG_FORT_CAMP_STATUS_DESTROY",
    "[%s] of the guild [%s] was destroyed.",
);
const BUILT: Row = Row(
    Shown::Both,
    "UIIT_MSG_FORT_BATTLEAIDE_CONSTRUCTION_COMPLETE",
    "[%s] Construction is complete.",
);
const BUILT_UP: Row = Row(
    Shown::Both,
    "UIIT_MSG_FORT_BATTLEAIDE_UPGRADE_COMPLETE",
    "[%s] Upgrade is complete.",
);
const REPAIRED: Row = Row(
    Shown::Both,
    "UIIT_MSG_FORT_BATTLEAIDE_REPAIR_COMPLETE",
    "[%s] Repair is complete.",
);

/// The original tells this one too if there was no room for the item. Its own line for that is in
/// the user's data, and tells the player what became of it.
const REWARDED: Row = Row(
    Shown::Both,
    "UIIT_STT_FORT_REWARD_MESSAGE_MASTER",
    "You got the reward item.",
);
const REWARD_LOST: Row = Row(
    Shown::Both,
    "UIIT_STT_FORT_REWARD_MESSAGE_MASTER_ERR",
    "Your bag is full, so you did not get the reward item.",
);

const CAVE_OPENED: Row = Row(
    Shown::Both,
    "UIIT_MSG_FORTRESS_DUNGEON_CREATE_COMPLATE_MSG",
    "The fortress dungeon is open.",
);
const CAVE_CLOSED: Row = Row(
    Shown::Both,
    "UIIT_MSG_FORTRESS_DUNGEON_CLOSE_COMPLATE_MSG",
    "The fortress dungeon is gone.",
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
        "[%s] You are signed up to attack.",
    ),
    Row(
        Shown::Both,
        "UIIT_MSG_FORT_OFFICIAL_UNIONAPPLY_COMPLETE",
        "[%s] You are signed up to defend.",
    ),
];
const WITHDRAWN: [Row; 2] = [
    Row(
        Shown::Both,
        "UIIT_MSG_FORT_OFFICIAL_WARAPPLY_CANCEL",
        "[%s] You are no longer signed up to attack.",
    ),
    Row(
        Shown::Both,
        "UIIT_MSG_FORT_OFFICIAL_UNIONAPPLY_CANCEL",
        "[%s] You are no longer signed up to defend.",
    ),
];

const RANK_GAINED: Row = Row(
    Shown::Both,
    "UIIT_MSG_FORT_BATTLERANK_GRANT",
    "[%s] acquired position [%s].",
);

pub(super) fn tell_war_news(
    mut reader: MessageReader<SiegeUpdate>,
    players: Query<&CharacterInfo, With<Player>>,
    (war, tables): (Res<FortressWar>, Res<Tables>),
    mut news: NewsTeller,
) {
    for update in reader.read() {
        let told = match update {
            SiegeUpdate::Rank { gained } => {
                let own = players.iter().next().and_then(|info| info.name.as_deref());
                rank_news(&tables, own, gained)
            }
            _ => news_of(update, &war, &tables),
        };
        if let Some(told) = told {
            news.tell(told);
        }
    }
}

/// A rank that the player itself has gained, or the one that the server names.
fn rank_news(tables: &Tables, own: Option<&str>, gained: &SiegeRank) -> Option<News> {
    let rank = tables.battle_ranks.0.get(&gained.rank)?;
    let name = gained.name.as_deref().or(own)?;
    let title = super::rank::title(rank, tables)?;
    Some(News(RANK_GAINED, vec![name.to_owned(), title.to_owned()]))
}

/// What the player did is told to it alone: the barricade that it took down, the rate of a tax
/// that it set, the gold that it took, and the structure that it had built up or repaired.
pub(super) fn tell_answers(
    mut answers: MessageReader<SiegeResponse>,
    (tables, tax, war): (Res<Tables>, Res<FortressTax>, Res<FortressWar>),
    mut news: NewsTeller,
) {
    for answer in answers.read() {
        let SiegeResponse::Done(done) = answer else {
            continue;
        };
        let told = answer_news(&tables, &tax, done);
        if let Some(told) = told.or_else(|| works_news(&tables, &war, done)) {
            news.tell(told);
        }
    }
}

fn answer_news(tables: &Tables, tax: &FortressTax, done: &SiegeDone) -> Option<News> {
    match *done {
        SiegeDone::BarricadeRemoved { place } => {
            let mut places = tables.fortress_places.of_kind(StructureKind::Barricade);
            let shows = &places.find(|known| known.id == place)?.shows;
            let (_, name) = structure(tables, tables.character_index.id(shows)?)?;
            Some(News(REMOVED, vec![name.to_owned()]))
        }
        SiegeDone::TaxSet { percent } => {
            let name = super::fortress_name(tables, tax.0?.fortress_id).unwrap_or_default();
            Some(News(RATE_SET, vec![name.to_owned(), percent.to_string()]))
        }
        SiegeDone::TaxTaken { gold } => {
            let gold = format_thousands(gold.max(0) as u64);
            Some(News(TAXES_TAKEN, vec![gold]))
        }
        SiegeDone::GreetingSet => Some(News(GREETING_SET, Vec::new())),
        SiegeDone::BlessingBought => Some(News(BLESSED, Vec::new())),
        _ => None,
    }
}

/// A structure is told by the name that it had until then, and a camp that is built by its new
/// one [F OpenVSRO, e404152d5].
fn works_news(tables: &Tables, war: &FortressWar, done: &SiegeDone) -> Option<News> {
    let (fortress_id, place, text) = match *done {
        SiegeDone::Upgraded {
            fortress_id, place, ..
        } => (fortress_id, place, BUILT_UP),
        SiegeDone::Repaired {
            fortress_id, place, ..
        } => (fortress_id, place, REPAIRED),
        _ => return None,
    };
    let stood = war.structure_at(fortress_id, place)?.ref_id;
    let (row, name) = structure(tables, stood as i32)?;
    if row.max_hp().is_some() {
        return Some(News(text, vec![name.to_owned()]));
    }
    let first = tables.fortress_places.steps(row.code_name()).first()?;
    let (_, name) = structure(tables, tables.character_index.id(first)?)?;
    Some(News(BUILT, vec![name.to_owned()]))
}

/// The row of a structure, and its name.
pub(super) fn structure(tables: &Tables, ref_id: i32) -> Option<(&CharacterDataRow, &str)> {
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
        SiegeUpdate::Rewarded => Some(News(REWARDED, Vec::new())),
        SiegeUpdate::RewardDidNotFit { other: 0 } => Some(News(REWARD_LOST, Vec::new())),
        SiegeUpdate::CaveOpened => Some(News(CAVE_OPENED, Vec::new())),
        SiegeUpdate::CaveClosed => Some(News(CAVE_CLOSED, Vec::new())),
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
            let stands = war.structure_at(*fortress_id, *place)?;
            structure_news(tables, stands.ref_id, *state, guild)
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
    use super::*;
    use crate::assets::textdata::characterdata::CharacterData;
    use crate::assets::textdata::siegeplaces::{BuildPlace, FortressPlaces};
    use crate::assets::textdata::test_row;
    use crate::plugins::hud::siege::test::jangan;
    use crate::plugins::hud::system_message::model::SystemMessageLog;
    use crate::plugins::hud::toast::ShowToast;
    use crate::plugins::net::siege::Tax;
    use crate::plugins::textdata::{ClientCharacterData, ClientCharacterIndex};

    const GATE: u32 = 70;
    const POST: u32 = 71;
    const CAMP: u32 = 72;
    const BUILT_CAMP: u32 = 73;

    /// A gate, a command post and a camp before and after it is built, by the four type ids in
    /// the columns 9 to 12 of `characterdata` and the HP in column 59.
    fn tables() -> Tables {
        let row = |id: u32, code: &str, kind: &str, hp: &str| -> CharacterDataRow {
            let mut fields = vec![String::from("0"); 105];
            fields[1] = id.to_string();
            fields[2] = code.to_owned();
            for (column, tid) in ["1", "2", "5", kind].into_iter().enumerate() {
                fields[9 + column] = tid.to_owned();
            }
            fields[59] = hp.to_owned();
            test_row(fields)
        };
        let rows = [
            (GATE as i32, row(GATE, "GATE_ONE", "3", "1000")),
            (POST as i32, row(POST, "POST_ONE", "5", "1000")),
            (CAMP as i32, row(CAMP, "CAMP_ONE", "4", "0")),
            (BUILT_CAMP as i32, row(BUILT_CAMP, "CAMP_TWO", "4", "1000")),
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

    #[test]
    fn a_cave_is_told_when_it_opens_and_when_it_closes() {
        let told = |update| news_of(&update, &FortressWar::default(), &Tables::default());
        let opened = told(SiegeUpdate::CaveOpened);
        assert_eq!(opened, Some(News(CAVE_OPENED, vec![])));
        let closed = told(SiegeUpdate::CaveClosed);
        assert_eq!(closed, Some(News(CAVE_CLOSED, vec![])));
    }

    #[test]
    fn the_reward_for_a_fortress_is_told_and_whether_it_is_lost() {
        let told = |update| news_of(&update, &FortressWar::default(), &Tables::default());
        assert_eq!(told(SiegeUpdate::Rewarded), Some(News(REWARDED, vec![])));
        let lost = |other| told(SiegeUpdate::RewardDidNotFit { other });
        assert_eq!(lost(0), Some(News(REWARD_LOST, vec![])));
        assert_eq!(lost(1), None, "it is no word to the master");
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
            yaw: 0.0,
        };
        let index = [("GATE_ONE".to_owned(), GATE as i32)];
        let tables = Tables {
            fortress_places: FortressPlaces::default().with(place),
            character_index: ClientCharacterIndex::from_pairs(index),
            ..tables()
        };
        let removed = News(REMOVED, vec!["GATE_ONE".to_owned()]);
        let told = |place| {
            let done = SiegeDone::BarricadeRemoved { place };
            answer_news(&tables, &FortressTax(None), &done)
        };
        assert_eq!(told(42), Some(removed));
        assert_eq!(told(43), None);
    }

    /// What is built up or repaired is told by the name that it had until then, and a camp that
    /// is built by its new one.
    #[test]
    fn the_works_of_the_aide_are_told_by_the_name_of_the_structure() {
        let index = [("CAMP_TWO".to_owned(), BUILT_CAMP as i32)];
        let tables = Tables {
            fortress_places: FortressPlaces::default().with_steps("CAMP_ONE", &["CAMP_TWO"]),
            character_index: ClientCharacterIndex::from_pairs(index),
            ..tables()
        };
        let war = FortressWar::default()
            .with_structure(1, 3, GATE)
            .with_structure(1, 4, CAMP);
        let told = |done| works_news(&tables, &war, &done);
        let news = |text, name: &str| Some(News(text, vec![name.to_owned()]));
        let built_up = |place| SiegeDone::Upgraded {
            fortress_id: 1,
            place,
            choice: 0,
        };
        assert_eq!(told(built_up(3)), news(BUILT_UP, "GATE_ONE"));
        assert_eq!(told(built_up(4)), news(BUILT, "CAMP_TWO"));
        assert_eq!(told(built_up(5)), None, "no list has named the place");
        let repaired = SiegeDone::Repaired {
            fortress_id: 1,
            place: 3,
            hp: 1000,
        };
        assert_eq!(told(repaired), news(REPAIRED, "GATE_ONE"));
    }

    /// The new rate is told with the name of its fortress, and the gold that came out alone.
    #[test]
    fn the_master_is_told_the_new_rate_and_the_gold_it_took() {
        let tables = jangan();
        let tax = Tax {
            fortress_id: 1,
            percent: 5,
            chest: 80,
        };
        let told = |done| answer_news(&tables, &FortressTax(Some(tax)), &done);
        let rate = vec!["Jangan Fortress".to_owned(), "-5".to_owned()];
        let set = SiegeDone::TaxSet { percent: -5 };
        assert_eq!(told(set), Some(News(RATE_SET, rate)));
        let gold = vec!["1,234".to_owned()];
        let taken = SiegeDone::TaxTaken { gold: 1234 };
        assert_eq!(told(taken), Some(News(TAXES_TAKEN, gold)));
        let written = told(SiegeDone::GreetingSet);
        assert_eq!(written, Some(News(GREETING_SET, Vec::new())));
        let blessed = told(SiegeDone::BlessingBought);
        assert_eq!(blessed, Some(News(BLESSED, Vec::new())));
    }

    /// An application is told by the name of its fortress, in the words of its side.
    #[test]
    fn an_application_is_told_by_its_fortress_and_in_the_words_of_its_side() {
        let tables = jangan();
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

    /// Its own rank the player reads with its own name.
    #[test]
    fn a_rank_is_told_by_its_title_and_the_name_of_who_has_it() {
        let tables = super::super::rank::test::ranked();
        let told = |name: Option<&str>| {
            let gained = SiegeRank {
                own: u8::from(name.is_none()),
                name: name.map(str::to_owned),
                rank: 1,
            };
            rank_news(&tables, Some("Hero"), &gained)
        };
        let news = |name: &str| {
            let args = vec![name.to_owned(), "Soldier".to_owned()];
            Some(News(RANK_GAINED, args))
        };
        assert_eq!(told(None), news("Hero"));
        assert_eq!(told(Some("Zoe")), news("Zoe"));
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
