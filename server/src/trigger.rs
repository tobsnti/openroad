//! What happens in a world when something else does: when the monsters at a door are dead, it opens
//! and the next ones wake. The user's data has it, in tables of the original server's database
//! ([`sro_textdata::trigger`], `docs/shard-export.md`). What each kind means is
//! [F OpenVSRO, e404152d5].

use std::collections::HashMap;

use sro_textdata::trigger::{
    Binding, Param, RefGameWorldBindTriggerCategory, RefTrigger, RefTriggerAction,
    RefTriggerActionParam, RefTriggerBindAction, RefTriggerBindCondition, RefTriggerBindEvent,
    RefTriggerCategoryBindTrigger, RefTriggerCommon, RefTriggerCondition, RefTriggerConditionParam,
    RefTriggerEvent,
};
use sro_textdata::{LoadError, Row, Table};

/// When `on` happens and all that it `asks` is true, each of its `deeds` is done, in this order:
/// the first time, or every time if it `repeats`.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Trigger {
    pub(crate) on: Event,
    pub(crate) asks: Vec<Condition>,
    pub(crate) repeats: bool,
    pub(crate) deeds: Vec<Deed>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Event {
    /// A character comes into the world.
    Enters,
    /// A monster is killed.
    Kills,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Condition {
    /// As many monsters of the hive with this number were killed as all its nests have.
    HiveIsDead(u32),
    /// The monster that is killed is of this model.
    IsOf(u32),
    /// It has this rarity, 0 for an ordinary one.
    HasRarity(u8),
    /// Its level is from the first to the second.
    HasLevel(u8, u8),
    /// The level of who kills it is from the first to the second.
    KillerHasLevel(u8, u8),
}

#[derive(Clone, Debug, PartialEq)]
pub(crate) enum Deed {
    /// The nest with this number wakes.
    Wake(u32),
    /// The door with this name opens or shuts.
    Switch { door: String, is_open: bool },
    /// A text of `textuisystem.txt` is shown, at `place`
    /// ([`packets::agent::ingame::NoticeUpdate::TextAt`]).
    Tell { place: u8, key: String, whom: Whom },
    /// Monsters of the model `ref_id` come up around somebody, `count` of them around each, with
    /// the chance `chance` of 1.
    Send {
        ref_id: u32,
        rarity: u8,
        chance: f32,
        count: u8,
        whom: Whom,
    },
}

/// The places of a [`Deed::Tell`].
const TOAST: u8 = 1;
const LINE: u8 = 2;

/// To whom a deed is done.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Whom {
    /// Everybody who is in the same layer.
    All,
    /// One of those, by lot.
    Anyone,
    /// Who came in, or killed the monster.
    Who,
}

/// The tables that [`read`] reads.
pub(crate) const FILES: [&str; 12] = [
    RefGameWorldBindTriggerCategory::FILES[0],
    RefTriggerCategoryBindTrigger::FILES[0],
    RefTrigger::FILES[0],
    RefTriggerCommon::FILES[0],
    RefTriggerBindEvent::FILES[0],
    RefTriggerEvent::FILES[0],
    RefTriggerBindCondition::FILES[0],
    RefTriggerCondition::FILES[0],
    RefTriggerConditionParam::FILES[0],
    RefTriggerBindAction::FILES[0],
    RefTriggerAction::FILES[0],
    RefTriggerActionParam::FILES[0],
];

/// What each has, by its number, in the order of the rows.
type Bound = HashMap<u32, Vec<u32>>;

/// The values of each group, by their names.
type Values = HashMap<String, HashMap<String, String>>;

/// The triggers of each world, by its id. `text` gives the text of a file, which is empty for one
/// that is missing, and `model` the monster with a code name.
///
/// A trigger with an event or a condition of a kind that is not in [`Event`] or [`Condition`] is
/// left out, and so is a single action of another kind than those of [`Deed`].
pub(crate) fn read<'a>(
    text: impl Fn(&str) -> &'a str,
    model: impl Fn(&str) -> Option<u32>,
) -> Result<HashMap<u16, Vec<Trigger>>, LoadError> {
    let categories = bound::<RefGameWorldBindTriggerCategory>(&text)?;
    let triggers = bound::<RefTriggerCategoryBindTrigger>(&text)?;
    let tables = Tables {
        kinds: table(&text)?,
        triggers: table(&text)?,
        events: table(&text)?,
        conditions: table(&text)?,
        actions: table(&text)?,
        its_events: bound::<RefTriggerBindEvent>(&text)?,
        its_conditions: bound::<RefTriggerBindCondition>(&text)?,
        its_actions: bound::<RefTriggerBindAction>(&text)?,
        asked: values::<RefTriggerConditionParam>(&text)?,
        done: values::<RefTriggerActionParam>(&text)?,
        model,
    };
    let of_world = |(world, categories): (u32, Vec<u32>)| {
        let triggers = categories.iter().flat_map(|one| its(&triggers, *one));
        let triggers = triggers.filter_map(|id| tables.trigger(id));
        Some((u16::try_from(world).ok()?, triggers.collect()))
    };
    Ok(categories.into_iter().filter_map(of_world).collect())
}

fn table<'a, R: Row>(text: &impl Fn(&str) -> &'a str) -> Result<Table<R>, LoadError> {
    Table::parse(text(R::FILES[0]))
}

fn bound<'a, R: Binding>(text: &impl Fn(&str) -> &'a str) -> Result<Bound, LoadError> {
    let mut all = Bound::new();
    for (of, its) in table::<R>(text)?.rows().iter().map(Binding::pair) {
        all.entry(of).or_default().push(its);
    }
    Ok(all)
}

fn values<'a, R: Param>(text: &impl Fn(&str) -> &'a str) -> Result<Values, LoadError> {
    let mut all = Values::new();
    for (group, name, value) in table::<R>(text)?.into_rows().into_iter().map(Param::parts) {
        all.entry(group).or_default().insert(name, value);
    }
    Ok(all)
}

/// What `of` has in `all`.
fn its(all: &Bound, of: u32) -> impl Iterator<Item = u32> + '_ {
    all.get(&of).into_iter().flatten().copied()
}

/// The tables, and how to find the model of a monster.
struct Tables<M> {
    kinds: Table<RefTriggerCommon>,
    triggers: Table<RefTrigger>,
    events: Table<RefTriggerEvent>,
    conditions: Table<RefTriggerCondition>,
    actions: Table<RefTriggerAction>,
    its_events: Bound,
    its_conditions: Bound,
    its_actions: Bound,
    asked: Values,
    done: Values,
    model: M,
}

impl<M: Fn(&str) -> Option<u32>> Tables<M> {
    fn kind(&self, id: u32) -> Option<&str> {
        Some(&self.kinds.get(id)?.name)
    }

    fn trigger(&self, id: u32) -> Option<Trigger> {
        let row = self.triggers.get(id).filter(|row| row.is_active)?;
        // None has more than one [V Shard].
        let event = self.events.get(its(&self.its_events, id).next()?)?;
        let asks = its(&self.its_conditions, id).map(|id| self.condition(id));
        let deeds = its(&self.its_actions, id).filter_map(|id| self.deed(id));
        Some(Trigger {
            on: match self.kind(event.kind)? {
                "TRIGGER_EVENT_WORLD_ENTRANCE" => Event::Enters,
                "TRIGGER_EVENT_MONSTER_KILL" => Event::Kills,
                _ => return None,
            },
            asks: asks.collect::<Option<_>>()?,
            repeats: row.repeats,
            deeds: deeds.collect(),
        })
    }

    fn condition(&self, id: u32) -> Option<Condition> {
        let row = self.conditions.get(id)?;
        let values = self.asked.get(&row.group)?;
        match self.kind(row.kind)? {
            "TRIGGER_CONDITION_MONSTER_HIVE_KILL" => {
                let hive = values.get("HIVE_MONSTER_SELECT")?.parse().ok()?;
                Some(Condition::HiveIsDead(hive))
            }
            "TRIGGER_CONDITION_MONSTER_KILL" => {
                let model = (self.model)(values.get("MONSTER_SELECT")?)?;
                Some(Condition::IsOf(model))
            }
            "TRIGGER_CONDITION_MONSTER_RARITY_KILL" => {
                let rarity = values.get("NUM_INPUT")?.parse().ok()?;
                Some(Condition::HasRarity(rarity))
            }
            "TRIGGER_CONDITION_MONSTER_LEVEL_KILL" => {
                let (least, most) = levels(values)?;
                Some(Condition::HasLevel(least, most))
            }
            "TRIGGER_CONDITION_USER_LEVEL" => {
                let (least, most) = levels(values)?;
                Some(Condition::KillerHasLevel(least, most))
            }
            _ => None,
        }
    }

    fn deed(&self, id: u32) -> Option<Deed> {
        let row = self.actions.get(id)?;
        let values = self.done.get(&row.group)?;
        let whom = || match values.get("TARGET_PLAYER_INS_SELECT")?.as_str() {
            "TARGET_PLAYER_ALL" => Some(Whom::All),
            "TARGET_PLAYER_RANDOM" => Some(Whom::Anyone),
            "TARGET_PLAYER_EVENT_USER" => Some(Whom::Who),
            _ => None,
        };
        let tell = |place| {
            Some(Deed::Tell {
                place,
                key: values.get("STRING_INPUT")?.clone(),
                whom: whom()?,
            })
        };
        match self.kind(row.kind)? {
            "TRIGGER_ACTION_MONSTER_ACTIVE_NEST" => {
                let nest = values.get("NEST_MONSTER_SELECT")?.parse().ok()?;
                Some(Deed::Wake(nest))
            }
            "TRIGGER_ACTION_SWITCH_EVENTZONE" => Some(Deed::Switch {
                door: values.get("EVENT_ZONE_SELECT")?.clone(),
                is_open: values.get("ON_OFF_SWITCH")? == "ON",
            }),
            "TRIGGER_ACTION_MESSAGE_NOTIFY_WINDOW" => tell(TOAST),
            "TRIGGER_ACTION_MESSAGE_SYSTEM_WINDOW" => tell(LINE),
            "TRIGGER_ACTION_MONSTER_LOAD_MONSTER" => Some(Deed::Send {
                ref_id: (self.model)(values.get("MONSTER_SELECT")?)?,
                rarity: values.get("NUM_INPUT_1")?.parse().ok()?,
                chance: values.get("FLOAT_INPUT")?.parse().ok()?,
                count: values.get("NUM_INPUT_2")?.parse().ok()?,
                whom: whom()?,
            }),
            _ => None,
        }
    }
}

/// The lowest and the highest level that `values` allow. A trigger that wants both has a condition
/// for each. Of the other signs that there are [F OpenVSRO, e404152d5] no row makes use.
fn levels(values: &HashMap<String, String>) -> Option<(u8, u8)> {
    let level = values.get("NUM_INPUT")?.parse().ok()?;
    match values.get("SIGN_SELECT")?.as_str() {
        "SIGN_LEFT_BIG_EQUAL" => Some((level, u8::MAX)),
        "SIGN_RIGHT_BIG_EQUAL" => Some((0, level)),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Of a trigger "1" if it repeats, its event, its conditions and its actions: each its kind
    /// without `TRIGGER_`, and its values.
    type Rows<'a> = (&'a str, &'a str, &'a [&'a str], &'a [&'a str]);

    /// World 63 with `triggers`, read from rows with as many columns as the user's.
    fn of_rows(triggers: &[Rows]) -> Vec<Trigger> {
        let mut files = HashMap::<String, String>::new();
        let mut add = |file: &str, row: String| {
            let text = files.entry(format!("ref{file}.tsv")).or_default();
            *text += &format!("1\t{}\n", row.replace(' ', "\t"));
        };
        add("gameworldbindtriggercategory", "2 63 4".to_owned());
        let mut id = 100;
        for (trigger, (repeats, event, asks, deeds)) in (14..).zip(triggers) {
            let of_category = format!("{trigger} 4 {trigger}");
            add("triggercategorybindtrigger", of_category);
            add("trigger", format!("{trigger} TRI_GOD 1 {repeats} x 0"));
            let event = std::slice::from_ref(event);
            for (what, parts) in [("event", event), ("condition", *asks), ("action", *deeds)] {
                for part in parts {
                    id += 1;
                    let mut words = part.split(' ');
                    let kind = words.next().expect("its kind comes first");
                    add("triggercommon", format!("{id} TRIGGER_{kind} x 0 0 0 0"));
                    add(
                        &format!("triggerbind{what}"),
                        format!("{id} {trigger} {id}"),
                    );
                    let more = match what {
                        "condition" => format!(" RETURN_TRUE RETURN_FALSE 0 GROUP_{id}"),
                        "action" => format!(" 0 GROUP_{id}"),
                        _ => String::new(),
                    };
                    add(&format!("trigger{what}"), format!("{id} {id}{more}"));
                    for value in words {
                        let value = value.replace('=', " ");
                        let of_group = format!("{id} GROUP_{id} {value} x");
                        add(&format!("trigger{what}param"), of_group);
                    }
                }
            }
        }
        let text = |file: &str| files.get(file).map_or("", String::as_str);
        let model = |name: &str| match name {
            "MOB_GOD_GHOST_CURSE_A1" => Some(36343),
            "MOB_GOD_GHOST_UNDINE_A1" => Some(36335),
            _ => None,
        };
        read(text, model).unwrap().remove(&63).unwrap()
    }

    fn tell(place: u8, key: &str, whom: Whom) -> Deed {
        Deed::Tell {
            place,
            key: key.to_owned(),
            whom,
        }
    }

    /// With the values of the triggers 14, 370, 72 and 408 of the user's tables.
    #[test]
    fn a_trigger_is_what_its_rows_say() {
        let door = "POS_STRUCTURE_GOD_BIG_GATE_WRECK_B1_1";
        let read = of_rows(&[
            (
                "0",
                "EVENT_MONSTER_KILL",
                &["CONDITION_MONSTER_HIVE_KILL HIVE_MONSTER_SELECT=675"],
                &["ACTION_MONSTER_ACTIVE_NEST NEST_MONSTER_SELECT=30121"],
            ),
            (
                "1",
                "EVENT_WORLD_ENTRANCE",
                &[],
                &["ACTION_MESSAGE_NOTIFY_WINDOW STRING_INPUT=UIIT_KILL \
                   TARGET_PLAYER_INS_SELECT=TARGET_PLAYER_EVENT_USER"],
            ),
            (
                "0",
                "EVENT_MONSTER_KILL",
                &["CONDITION_MONSTER_HIVE_KILL HIVE_MONSTER_SELECT=809"],
                &[
                    "ACTION_MONSTER_LOAD_MONSTER NUM_INPUT_1=6 \
                     MONSTER_SELECT=MOB_GOD_GHOST_CURSE_A1 FLOAT_INPUT=1 \
                     TARGET_PLAYER_INS_SELECT=TARGET_PLAYER_RANDOM NUM_INPUT_2=1",
                    "ACTION_SWITCH_EVENTZONE \
                     EVENT_ZONE_SELECT=POS_STRUCTURE_GOD_BIG_GATE_WRECK_B1_1 ON_OFF_SWITCH=ON",
                    "ACTION_MESSAGE_SYSTEM_WINDOW STRING_INPUT=UIIT_OPEN \
                     TARGET_PLAYER_INS_SELECT=TARGET_PLAYER_ALL",
                ],
            ),
            (
                "0",
                "EVENT_MONSTER_KILL",
                &["CONDITION_MONSTER_KILL MONSTER_SELECT=MOB_GOD_GHOST_UNDINE_A1"],
                &[],
            ),
        ]);
        let once = |asks: Condition, deeds| Trigger {
            on: Event::Kills,
            asks: vec![asks],
            repeats: false,
            deeds,
        };
        let ghost = Deed::Send {
            ref_id: 36343,
            rarity: 6,
            chance: 1.0,
            count: 1,
            whom: Whom::Anyone,
        };
        let opens = Deed::Switch {
            door: door.to_owned(),
            is_open: true,
        };
        let greeting = Trigger {
            on: Event::Enters,
            asks: vec![],
            repeats: true,
            deeds: vec![tell(1, "UIIT_KILL", Whom::Who)],
        };
        let said = tell(2, "UIIT_OPEN", Whom::All);
        let expected = [
            once(Condition::HiveIsDead(675), vec![Deed::Wake(30121)]),
            greeting,
            once(Condition::HiveIsDead(809), vec![ghost, opens, said]),
            once(Condition::IsOf(36335), vec![]),
        ];
        assert_eq!(read, expected);
    }

    /// With the values of trigger 29, which brings a pillar.
    #[test]
    fn a_trigger_may_ask_for_the_levels_of_a_monster_and_of_its_killer() {
        let read = of_rows(&[(
            "1",
            "EVENT_MONSTER_KILL",
            &[
                "CONDITION_MONSTER_RARITY_KILL NUM_INPUT=0",
                "CONDITION_MONSTER_LEVEL_KILL SIGN_SELECT=SIGN_LEFT_BIG_EQUAL NUM_INPUT=35",
                "CONDITION_MONSTER_LEVEL_KILL SIGN_SELECT=SIGN_RIGHT_BIG_EQUAL NUM_INPUT=50",
                "CONDITION_USER_LEVEL SIGN_SELECT=SIGN_LEFT_BIG_EQUAL NUM_INPUT=35",
                "CONDITION_USER_LEVEL SIGN_SELECT=SIGN_RIGHT_BIG_EQUAL NUM_INPUT=57",
            ],
            &[],
        )]);
        let asks = [
            Condition::HasRarity(0),
            Condition::HasLevel(35, 255),
            Condition::HasLevel(0, 50),
            Condition::KillerHasLevel(35, 255),
            Condition::KillerHasLevel(0, 57),
        ];
        assert_eq!(read[0].asks, asks);
    }

    /// The second has the values of one of the temple of Jupiter (464).
    #[test]
    fn a_trigger_that_asks_for_something_unknown_is_left_out_but_not_one_that_does() {
        let read = of_rows(&[
            (
                "1",
                "EVENT_MONSTER_KILL",
                &["CONDITION_POSITION_EVENTZONE_IN EVENT_ZONE_SELECT=POS_A"],
                &["ACTION_MONSTER_ACTIVE_NEST NEST_MONSTER_SELECT=1"],
            ),
            (
                "0",
                "EVENT_MONSTER_KILL",
                &["CONDITION_MONSTER_HIVE_KILL HIVE_MONSTER_SELECT=1438"],
                &[
                    "ACTION_CREATEOBJECT_TELEPORT RUNTIME_POTAL_SELECT=INS_QUEST_TELEPORT",
                    "ACTION_MESSAGE_SYSTEM_WINDOW STRING_INPUT=UIIT_STT_JUPITER_A_008 \
                     TARGET_PLAYER_INS_SELECT=TARGET_PLAYER_ALL",
                ],
            ),
        ]);
        let [trigger] = &read[..] else {
            panic!("{read:?}");
        };
        assert_eq!(
            trigger.deeds,
            [tell(2, "UIIT_STT_JUPITER_A_008", Whom::All)]
        );
    }
}
