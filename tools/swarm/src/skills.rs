//! Bots that cast every skill of a mastery, to hold what the server makes of it against the data
//! of the game.
//!
//! Idea: three characters stand together for each mastery in the scene, with monsters beside
//! them: one casts, one is its friend and in its party, and one is its foe and wears another
//! cape. The one that casts has the highest rank of every skill for its level ([`known`]). It
//! tries each one on whom it is for and on whom it is not, with a weapon it does not go with,
//! without MP, without a target and while it rests ([`Case`]), whatever can be done next
//! ([`Caster::next`]). A try counts once the server has answered ([`Cast::verdict`]), and at the
//! end that stands in a list against what the data ask for ([`Skill::due`], [`Skills::print`]).

use std::collections::{BTreeMap, BTreeSet, HashMap, VecDeque};
use std::fmt;
use std::path::Path;
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::{Duration, Instant};

use bytes::Bytes;
use packets::agent::cape::{Cape, CapeRequest, CapeResponse};
use packets::agent::ingame::{
    ActionCommand, ActionKind, ActionTarget, EntityBarsUpdate, HitPosition, InviteResponse,
    LinkInstance, ObjectActionRequest, ObjectActionResponse, ObjectActionUpdate, SkillEnd,
    BARS_SOURCE_REGEN, STATE_KIND_LIFE,
};
use packets::agent::inventory::{InventoryMoveRequest, InventoryOperationRequest, ItemUseRequest};
use packets::agent::party::PartyCreationRequest;
use packets::Packet;
use serde::Deserialize;
use serde_json::{json, Value};
use sro_textdata::decode_textdata;
use sro_textdata::skilldata::{SkillData, SkillDataRow};

use crate::ablauf::SETUP;
use crate::accounts::Account;
use crate::fight::{ask, place, Spot};

/// What the names of all their accounts begin with.
const PREFIX: &str = "skill";
/// The opcodes they listen to.
const HEARD: [u16; 12] = [
    0x3011, 0x3020, 0x3057, 0x3080, 0x30BF, 0x3201, 0xB034, 0xB070, 0xB071, 0xB074, 0xB0BD, 0xB516,
];
/// Why the server turns a cast down.
const NO_MP: u16 = 0x3004;
const RESTS: u16 = 0x3005;
const WRONG_TARGET: u16 = 0x3006;
const WRONG_WEAPON: u16 = 0x300D;
/// No code of the server's: the cast begins and ends, and nothing comes of it.
const NOTHING: u16 = 0;
/// A kind of weapon in the data that stands for none.
const ANY: u8 = 255;
/// The slots of both hands, and the first one of the bag.
const HAND: u8 = 6;
const OTHER_HAND: u8 = 7;
const BAG: u8 = 13;
/// How many arrows or bolts and how many potions lie in the bag: full stacks.
const ARROWS: u16 = 250;
const POTIONS: u16 = 1000;
/// What kind of item such a potion is, as who drinks it says, and how long the next one waits.
const POTION: u16 = 0x10EC;
const SIPS: Duration = Duration::from_millis(4300);
/// How near to its school a monster is one of its own. The schools stand farther apart.
const NEAR: f64 = 75.0;
/// How long a bot waits between two requests, for the first answer to one, and for the end of
/// what has begun.
const PAUSE: Duration = Duration::from_millis(250);
const SILENT: Duration = Duration::from_secs(4);
const LASTS: Duration = Duration::from_secs(12);
/// How long after its end a cast still shows what it did, and after that a buff is taken off.
const SHOWS: Duration = Duration::from_millis(800);
const SHEDS: Duration = Duration::from_secs(1);
/// How often a bot tries what does not come out as the data ask for, and how long it waits
/// before it does so again: what was in the way may be over then.
const TRIES: u8 = 3;
const AGAIN: Duration = Duration::from_secs(20);
/// How long a bot stands still for its cape, and how long its friend has to join the party.
const DRESSES: Duration = Duration::from_secs(12);
const JOINS: Duration = Duration::from_secs(2);

/// The `[skills]` of a scene.
#[derive(Clone, Debug, Deserialize)]
pub struct Rules {
    /// The level of all characters and of the masteries.
    pub level: u8,
    /// So much that nobody dies of it.
    pub strength: u16,
    /// So little that the MP, of which they have none at first, come back slowly, and yet
    /// enough for the dearest skill.
    pub intellect: u16,
    /// What gives who casts a share of its MP at once, by its row in the item data.
    pub potion: u32,
    /// What stands beside each of those who cast, by its row in the character data, and how
    /// many of them.
    pub monster: u32,
    pub monsters: u8,
    pub school: Vec<School>,
}

/// The three who try the skills of one mastery.
#[derive(Clone, Debug, Deserialize)]
pub struct School {
    pub mastery: u32,
    /// Their row in the character data.
    pub model: u32,
    /// Where the one that casts stands at first: a region and the place in it. There are 20
    /// units of free ground around it.
    pub at: (u16, i32, i32, i32),
    /// What it holds in turn. Skills that go with one of them are also tried with another.
    pub weapon: Vec<Weapon>,
}

#[derive(Clone, Copy, Debug, Deserialize)]
pub struct Weapon {
    /// As the skills name it ([`SkillDataRow::required_weapons`]).
    pub kind: u8,
    /// Its row in the item data, and that of what the other hand holds.
    pub item: u32,
    pub shield: Option<u32>,
    pub arrows: Option<u32>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Role {
    Caster,
    Friend,
    Foe,
}

const ROLES: [Role; 3] = [Role::Caster, Role::Friend, Role::Foe];

impl Role {
    /// The name of the account of who has this role for the `mastery`.
    fn user(self, mastery: u32) -> String {
        let end = match self {
            Role::Caster => 'a',
            Role::Friend => 'b',
            Role::Foe => 'c',
        };
        format!("{PREFIX}{mastery}{end}")
    }

    fn cape(self) -> Cape {
        match self {
            Role::Caster | Role::Friend => Cape::Red,
            Role::Foe => Cape::Blue,
        }
    }
}

fn name(user: &str) -> String {
    user.replacen('s', "S", 1)
}

impl Rules {
    pub fn check(&self) -> Result<(), String> {
        let masteries: BTreeSet<u32> = self.school.iter().map(|school| school.mastery).collect();
        if masteries.is_empty() || masteries.len() != self.school.len() {
            return Err("skills: schools, each with a mastery of its own".to_owned());
        }
        if self.school.iter().any(|school| school.weapon.is_empty()) {
            return Err("skills: a weapon for each school".to_owned());
        }
        if self.level == 0 || self.monsters == 0 {
            return Err("skills: a level and monsters".to_owned());
        }
        Ok(())
    }

    /// How many bots there are, and what their accounts begin with.
    pub fn crowd(&self) -> (usize, String) {
        (self.school.len() * ROLES.len(), PREFIX.to_owned())
    }

    /// Their accounts, their characters and the monsters, as the world file has them.
    pub fn people(&self, data: &SkillData) -> Vec<(String, Value)> {
        let (mut out, mut mobs) = (Vec::new(), Vec::new());
        for school in &self.school {
            let (region, x, y, z) = school.at;
            let stands =
                |east, north| json!({"region": region, "x": x + east, "y": y, "z": z + north});
            for role in ROLES {
                let user = role.user(school.mastery);
                let mut figure = json!({
                    "name": name(&user), "ref": school.model, "level": self.level,
                    "str": self.strength, "int": self.intellect, "mp": 0,
                });
                let extra = match role {
                    Role::Caster => {
                        let skills = known(data, school.mastery, self.level);
                        let skills: Vec<u32> = skills.iter().map(|skill| skill.id).collect();
                        json!({
                            "steht": stands(0, 0), "tasche": bag(&school.weapon, self.potion),
                            "meisterschaften": [{"id": school.mastery, "stufe": self.level}],
                            "faehigkeiten": skills,
                        })
                    }
                    // So little that a cure shows.
                    Role::Friend => {
                        json!({"steht": stands(-8, 0), "hp": u32::from(self.strength) * 5})
                    }
                    Role::Foe => json!({"steht": stands(8, 0)}),
                };
                let (figure, extra) = (figure.as_object_mut(), extra.as_object());
                let mut figure = figure.expect("an object").clone();
                figure.extend(extra.expect("an object").clone());
                out.push((format!("charakter_{user}"), figure.into()));
                out.push((format!("konto_{user}"), json!({ "name": user })));
            }
            for nth in 0..i32::from(self.monsters) {
                let mut mob = stands(10 * nth - 5 * i32::from(self.monsters - 1), 16);
                mob["ref"] = self.monster.into();
                mobs.push(mob);
            }
        }
        out.push(("mobs".to_owned(), mobs.into()));
        out
    }
}

/// The slot of the bag where weapon `nth` lies while the bot does not hold it. What goes into the
/// other hand lies in the next one, and behind the last weapon lie the potions.
fn home(nth: usize) -> u8 {
    BAG + 2 * nth as u8
}

/// The bag with all weapons and the potions.
fn bag(weapons: &[Weapon], potion: u32) -> Vec<Value> {
    let slot = home(weapons.len()) - BAG;
    let mut out = vec![json!({"fach": slot, "ref": potion, "anzahl": POTIONS})];
    for (nth, weapon) in weapons.iter().enumerate() {
        let slot = home(nth) - BAG;
        out.push(json!({"fach": slot, "ref": weapon.item, "plus": 0}));
        out.extend(
            weapon
                .shield
                .map(|it| json!({"fach": slot + 1, "ref": it, "plus": 0})),
        );
        let arrows = |it| json!({"fach": slot + 1, "ref": it, "anzahl": ARROWS});
        out.extend(weapon.arrows.map(arrows));
    }
    out
}

/// The skills in the folder of the user's textdata, which the server reads too.
pub fn read() -> Result<SkillData, String> {
    let folder = std::env::var_os("OPENROAD_TEXTDATA_DIR");
    let folder = folder.ok_or("OPENROAD_TEXTDATA_DIR, the folder of the textdata, is needed")?;
    let folder = Path::new(&folder);
    let told = |e: std::io::Error| format!("{}: {e}", folder.display());
    let mut all = HashMap::new();
    for entry in std::fs::read_dir(folder).map_err(told)? {
        let path = entry.map_err(told)?.path();
        let file = path.file_name().unwrap_or_default().to_string_lossy();
        if file.starts_with("skilldata_") && !file.ends_with("enc.txt") {
            let text = decode_textdata(&std::fs::read(&path).map_err(told)?);
            let rows = SkillData::parse_shard(&text).map_err(|e| format!("{file}: {e}"))?;
            all.extend(rows.0);
        }
    }
    if all.is_empty() {
        return Err(format!("{} has no skilldata", folder.display()));
    }
    Ok(SkillData(all))
}

/// How a skill is cast, in the order in which that is tried.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
enum Case {
    /// Without the MP.
    Poor,
    /// With a weapon it does not go with.
    Misarmed,
    /// Without a target.
    Nobody,
    Own,
    Friend,
    Monster,
    Foe,
    /// On a place on the ground.
    Ground,
    /// Again as soon as it is over.
    Resting,
    /// On the friend after it died.
    Dead,
}

/// Whom a skill may be for, the best target of it first.
const WHOM: [Case; 6] = [
    Case::Monster,
    Case::Own,
    Case::Friend,
    Case::Foe,
    Case::Ground,
    Case::Dead,
];

/// A skill as the data of the game have it.
#[derive(Clone, Debug, Default, PartialEq)]
struct Skill {
    id: u32,
    name: String,
    /// The kinds of weapon it goes with; none if it goes with all.
    weapons: Vec<u8>,
    mp: u32,
    /// How long it takes, and how long after its beginning it can be cast again.
    takes: Duration,
    rests: Duration,
    /// Whether it wants a target, and who can be that.
    aims: bool,
    on: Vec<Case>,
}

impl Skill {
    fn of(row: &SkillDataRow) -> Skill {
        let (one, other) = row.required_weapons().unwrap_or((ANY, ANY));
        let takes = row.preparing_time_ms() + row.casting_time_ms() + row.action_duration_ms();
        let (friend, foe) = (row.targets_ally(), row.targets_enemy());
        let on = [
            (Case::Own, row.targets_self()),
            (Case::Friend, friend && !row.targets_dead()),
            (Case::Monster, foe && row.is_for(false)),
            (Case::Foe, foe && row.is_for(true)),
            (Case::Ground, row.carries("tele") || row.carries("tel2")),
            (Case::Dead, row.targets_dead()),
        ];
        Skill {
            id: row.id(),
            name: row.code_name().clone(),
            weapons: [one, other]
                .into_iter()
                .filter(|kind| *kind != ANY)
                .collect(),
            mp: row.mp_cost(),
            takes: Duration::from_millis(takes.into()),
            rests: Duration::from_millis(row.reuse_delay_ms().into()),
            aims: row.target_required(),
            on: on
                .into_iter()
                .filter(|(_, is)| *is)
                .map(|(case, _)| case)
                .collect(),
        }
    }

    /// On whom it is cast if it does not matter on whom.
    fn whom(&self) -> Case {
        let whom = WHOM.into_iter().find(|case| self.on.contains(case));
        whom.filter(|_| self.aims).unwrap_or(Case::Nobody)
    }

    fn fits(&self, weapon: &Weapon) -> bool {
        self.weapons.is_empty() || self.weapons.contains(&weapon.kind)
    }

    /// All that is tried with it by who has these weapons.
    fn cases(&self, weapons: &[Weapon]) -> Vec<Case> {
        let fits = |weapon: &Weapon| self.fits(weapon);
        let misfits = weapons.iter().any(fits) && !weapons.iter().all(fits);
        let again = self.rests >= self.takes + SHOWS + 2 * PAUSE;
        let all = [
            (Case::Poor, self.mp > 0),
            (Case::Misarmed, misfits),
            (Case::Nobody, true),
            (Case::Own, self.aims),
            (Case::Friend, self.aims),
            (Case::Monster, self.aims),
            (Case::Foe, self.aims),
            (Case::Ground, self.on.contains(&Case::Ground)),
            (Case::Resting, again),
            (Case::Dead, self.on.contains(&Case::Dead)),
        ];
        all.into_iter()
            .filter(|(_, is)| *is)
            .map(|(case, _)| case)
            .collect()
    }

    /// With which code the server has to turn it down, or `None` if it has to work. What wants a
    /// target and has none only begins and ends [F OpenVSRO, e404152d5].
    fn due(&self, case: Case) -> Option<u16> {
        match case {
            Case::Poor => Some(NO_MP),
            Case::Misarmed => Some(WRONG_WEAPON),
            Case::Resting => Some(RESTS),
            Case::Nobody => self.aims.then_some(NOTHING),
            whom => (!self.on.contains(&whom)).then_some(WRONG_TARGET),
        }
    }
}

/// What a character of the `level` can cast with the `mastery`: the highest rank of each skill.
fn known(data: &SkillData, mastery: u32, level: u8) -> Vec<Skill> {
    let mut best: BTreeMap<i32, &SkillDataRow> = BTreeMap::new();
    for row in data.0.values() {
        let needs = row.mastery_req().filter(|(of, _)| *of == mastery);
        let open = needs.is_some_and(|(_, needs)| needs <= u32::from(level));
        if open && row.is_castable() && row.ui_grid().is_some() {
            let best = best.entry(row.group_id()).or_insert(row);
            if best.basic_level() < row.basic_level() {
                *best = row;
            }
        }
    }
    best.into_values().map(Skill::of).collect()
}

/// What a cast did to those around it, as far as the server told.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
struct Found {
    hurt: u32,
    healed: u32,
    /// A buff came, by its row in the skill data.
    buff: Option<u32>,
    /// The bits of the bad states that came.
    states: u32,
    moved: bool,
    /// The dead friend stood up.
    raised: bool,
}

impl Found {
    /// The server showed a blow or a leap.
    fn sees(&mut self, kind: &ActionKind) {
        self.moved |= matches!(kind, ActionKind::Leap { .. });
        let struck = kind
            .damage()
            .into_iter()
            .flat_map(|damage| &damage.entities);
        let values = struck
            .flat_map(|one| &one.hits)
            .filter_map(|hit| hit.value());
        self.hurt += values.map(|value| value.amount).sum::<u32>();
    }
}

impl fmt::Display for Found {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        let amount = |what: &str, much: u32| (much > 0).then(|| format!("{what} {much}"));
        let all = [
            amount("hurts", self.hurt),
            amount("heals", self.healed),
            self.buff.map(|row| format!("buff {row}")),
            (self.states > 0).then(|| format!("state {:#X}", self.states)),
            self.moved.then(|| "moves".to_owned()),
            self.raised.then(|| "raises".to_owned()),
        ];
        let all: Vec<String> = all.into_iter().flatten().collect();
        write!(f, "{}", all.join(" + "))
    }
}

/// How a try came out.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Verdict {
    Works(Found),
    Refused(u16),
    Silent,
}

impl Verdict {
    /// Whether that is what the data ask for.
    fn is(self, due: Option<u16>) -> bool {
        match self {
            Verdict::Works(_) => due.is_none(),
            Verdict::Refused(code) => due == Some(code),
            Verdict::Silent => false,
        }
    }
}

impl fmt::Display for Verdict {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        match self {
            Verdict::Works(found) => write!(f, "{found}"),
            Verdict::Refused(NOTHING) => write!(f, "comes to nothing"),
            Verdict::Refused(code) => write!(f, "refused {code:04X}"),
            Verdict::Silent => write!(f, "no answer"),
        }
    }
}

/// A cast that runs.
#[derive(Clone, Debug)]
struct Cast {
    /// The place of the skill among those of the school.
    skill: usize,
    case: Case,
    target: ActionTarget,
    /// When it was asked for or began, and when it ended.
    since: Instant,
    begun: bool,
    ended: Option<Instant>,
    refused: Option<u16>,
    /// What the server calls it.
    instance: Option<u32>,
    found: Found,
}

impl Cast {
    fn new(now: Instant, skill: usize, case: Case, target: ActionTarget) -> Cast {
        Cast {
            skill,
            case,
            target,
            since: now,
            begun: false,
            ended: None,
            refused: None,
            instance: None,
            found: Found::default(),
        }
    }

    /// How it came out, as soon as that is sure. A cast that shows nothing does not prove that it
    /// works.
    fn verdict(&self, now: Instant) -> Option<Verdict> {
        if let Some(code) = self.refused {
            return Some(Verdict::Refused(code));
        }
        let lasts = if self.begun { LASTS } else { SILENT };
        let over = self.ended.map_or(self.since + lasts, |ended| ended + SHOWS);
        (over <= now).then_some(match self.begun {
            false => Verdict::Silent,
            true if self.found == Found::default() => Verdict::Refused(NOTHING),
            true => Verdict::Works(self.found),
        })
    }
}

/// What the bots of all schools share.
pub struct Skills {
    rules: Rules,
    /// The skills of each school.
    known: Vec<Vec<Skill>>,
    seen: Mutex<Seen>,
    /// How each case of each skill of each school came out last.
    came: Mutex<BTreeMap<(usize, usize, Case), Verdict>>,
    /// What else went wrong.
    troubles: Mutex<BTreeSet<String>>,
}

/// What the server's admin socket said last.
#[derive(Default)]
struct Seen {
    /// The unique ids and the HP of the characters by their names.
    players: HashMap<String, (u32, u32)>,
    /// The monsters that live, and where.
    monsters: Vec<(u32, Spot)>,
    /// The characters that it shall kill.
    doomed: Vec<u32>,
}

/// A character or a monster in an answer of the admin socket.
#[derive(Deserialize)]
struct Row {
    uid: u32,
    #[serde(default)]
    name: String,
    hp: u32,
    region: u16,
    x: f64,
    z: f64,
}

/// What the answer of the admin socket to `command`, which is also its key there, lists.
fn rows(socket: &str, command: &str) -> Result<Vec<Row>, String> {
    let list = ask(socket, command)?[command].take();
    serde_json::from_value(list).map_err(|e| format!("{command}: {e}"))
}

impl Skills {
    pub fn new(rules: &Rules, data: &SkillData) -> Skills {
        let of = |school: &School| known(data, school.mastery, rules.level);
        Skills {
            rules: rules.clone(),
            known: rules.school.iter().map(of).collect(),
            seen: Mutex::default(),
            came: Mutex::default(),
            troubles: Mutex::default(),
        }
    }

    fn seen(&self) -> MutexGuard<'_, Seen> {
        self.seen.lock().expect("what is seen")
    }

    fn trouble(&self, what: String) {
        self.troubles.lock().expect("troubles").insert(what);
    }

    /// Asks the admin socket every second who is there, and has it kill who shall die.
    pub fn watch(&self, socket: &str) -> Result<(), String> {
        loop {
            let (players, monsters) = (rows(socket, "players")?, rows(socket, "mobs")?);
            let doomed = {
                let mut seen = self.seen();
                let players = players.into_iter().map(|one| (one.name, (one.uid, one.hp)));
                seen.players = players.collect();
                let live = monsters.iter().filter(|one| one.hp > 0);
                let at = |one: &Row| (one.uid, place(one.region, one.x, one.z));
                seen.monsters = live.map(at).collect();
                std::mem::take(&mut seen.doomed)
            };
            for uid in doomed {
                ask(socket, &format!("kill {uid}"))?;
            }
            std::thread::sleep(Duration::from_secs(1));
        }
    }

    /// One line for each skill. What did not come out as the data ask for has a `!` before it.
    pub fn print(&self) {
        let came = self.came.lock().expect("what came");
        for (nth, (school, known)) in self.rules.school.iter().zip(&self.known).enumerate() {
            let [mut right, mut wrong, mut open] = [0; 3];
            for (at, skill) in known.iter().enumerate() {
                let mut line = format!("skills {} {} {}:", school.mastery, skill.id, skill.name);
                for case in skill.cases(&school.weapon) {
                    let verdict = came.get(&(nth, at, case));
                    let (count, mark) = match verdict {
                        None => (&mut open, "?"),
                        Some(verdict) if verdict.is(skill.due(case)) => (&mut right, ""),
                        Some(_) => (&mut wrong, "!"),
                    };
                    *count += 1;
                    let told = verdict.map_or("not tried".to_owned(), Verdict::to_string);
                    line += &format!(" {mark}{case:?} {told};");
                }
                println!("{line}");
            }
            let all = known.len();
            let school = school.mastery;
            println!(
                "skills {school}: {all}, {right} as in the data, {wrong} not, {open} not tried"
            );
        }
        for trouble in self.troubles.lock().expect("troubles").iter() {
            println!("skills: {trouble}");
        }
    }
}

/// One of the three of a school.
pub struct Pupil {
    role: Role,
    uid: Option<u32>,
    lives: bool,
    /// Whether it wears its cape, and when it asks for it again.
    wears: bool,
    asks: Option<Instant>,
    /// The buffs on it, each with when it takes it off: the next one could be of the same kind.
    buffs: Vec<(Instant, u32)>,
    answers: Vec<Packet>,
    skills: Arc<Skills>,
    caster: Option<Caster>,
}

impl Pupil {
    /// The bot with this account, unless no school has it.
    pub fn new(skills: &Arc<Skills>, account: &Account) -> Option<Pupil> {
        let mut schools = skills.rules.school.iter().enumerate();
        let (school, role) = schools.find_map(|(nth, school)| {
            let is = |role: &Role| role.user(school.mastery) == account.user;
            Some((nth, ROLES.into_iter().find(is)?))
        })?;
        Some(Pupil {
            role,
            uid: None,
            lives: true,
            wears: false,
            asks: None,
            buffs: Vec::new(),
            answers: Vec::new(),
            skills: Arc::clone(skills),
            caster: (role == Role::Caster).then(|| Caster::new(Arc::clone(skills), school)),
        })
    }

    /// A packet came in.
    pub fn hear(&mut self, now: Instant, opcode: u16, data: &Bytes) {
        if !HEARD.contains(&opcode) {
            return;
        }
        let packet = match Packet::deserialize(opcode, data.clone()) {
            Ok(packet) => packet,
            Err(why) => return self.skills.trouble(format!("{opcode:#06X}: {why}")),
        };
        match &packet {
            Packet::CelestialPosition(own) => self.uid = Some(own.unique_id),
            Packet::CharacterDied(_) => {
                self.lives = false;
                if self.role != Role::Friend {
                    self.skills.trouble(format!("a {:?} died", self.role));
                }
            }
            Packet::EntityStateUpdate(state) if self.uid == Some(state.unique_id) => {
                self.lives |= state.kind == STATE_KIND_LIFE && !state.is_death();
            }
            Packet::InvitePetition(_) => self.answers.push(InviteResponse::ACCEPT.into()),
            Packet::BuffAdd(buff) if self.uid == Some(buff.unique_id) => {
                self.buffs.push((now + SHEDS, buff.ref_skill_id));
            }
            Packet::CapeResponse(CapeResponse::Worn { unique_id, cape })
                if self.uid == Some(*unique_id) =>
            {
                self.wears = *cape != 0;
            }
            Packet::CapeResponse(CapeResponse::Refused { code }) => {
                self.skills
                    .trouble(format!("a cape is refused with {code:04X}"));
            }
            _ => {}
        }
        if let Some((caster, uid)) = self.caster.as_mut().zip(self.uid) {
            caster.hears(now, uid, &packet);
        }
    }

    /// What it does now. Until everybody is there who casts only tries what it lacks the MP for,
    /// all of that before it stands still for its cape, as it gets MP meanwhile.
    pub fn act(&mut self, now: Instant, signal: Option<Instant>) -> Vec<Packet> {
        let mut out = std::mem::take(&mut self.answers);
        let begun = signal.is_some_and(|signal| signal <= now);
        let Some(uid) = self.uid.filter(|_| self.lives) else {
            return out;
        };
        self.buffs.retain(|(until, ref_skill_id)| {
            let stays = now < *until;
            if !stays {
                let (ref_skill_id, instance) = (*ref_skill_id, LinkInstance(None));
                let off = ActionCommand::CancelBuff {
                    ref_skill_id,
                    instance,
                };
                out.push(ObjectActionRequest::Execute(off).into());
            }
            stays
        });
        let dresses = !self.wears && self.asks.is_some_and(|at| now < at);
        if dresses || !out.is_empty() {
            return out;
        }
        if let Some(caster) = &mut self.caster {
            let bare = self.buffs.is_empty();
            out.extend(caster.next(now, uid, self.wears && begun, bare));
            if !caster.idle {
                return out;
            }
        }
        if !self.wears {
            self.asks = Some(now + DRESSES);
            let cape = self.role.cape() as u8;
            out.push(CapeRequest { cape }.into());
        }
        out
    }
}

/// Something to try: a case of a skill.
#[derive(Clone, Copy, Debug)]
struct Task {
    /// The place of the skill among those of the school.
    skill: usize,
    case: Case,
    tries: u8,
    /// Not before this.
    from: Option<Instant>,
}

/// Goes through the skills of a school.
struct Caster {
    skills: Arc<Skills>,
    school: usize,
    mp: u32,
    tasks: Vec<Task>,
    /// From when on a skill can be cast again.
    ready: HashMap<usize, Instant>,
    cast: Option<Cast>,
    /// When it may ask for the next thing, and when it may drink again.
    pause: Option<Instant>,
    sips: Option<Instant>,
    /// Which weapon it holds, and how many arrows are left.
    holds: Option<usize>,
    arrows: u16,
    /// What it still moves in its bag to hold another one, and since when it waits for an answer.
    moves: VecDeque<InventoryMoveRequest>,
    moving: Option<Instant>,
    /// The HP and the bad states of those around it, as the server told them last.
    bars: HashMap<u32, (Option<u32>, u32)>,
    /// There was nothing to try when it looked last.
    idle: bool,
    /// It asked its friend into the party.
    asked_in: bool,
    /// The friend is dead, or is to be since then.
    dead: bool,
    doomed: Option<Instant>,
}

impl Caster {
    fn new(skills: Arc<Skills>, school: usize) -> Caster {
        let weapons = &skills.rules.school[school].weapon;
        let all = skills.known[school].iter().enumerate();
        let tasks = all.flat_map(|(at, skill)| {
            let task = move |case| Task {
                skill: at,
                case,
                tries: 0,
                from: None,
            };
            skill.cases(weapons).into_iter().map(task)
        });
        Caster {
            mp: 0,
            tasks: tasks.collect(),
            ready: HashMap::new(),
            cast: None,
            pause: None,
            sips: None,
            holds: None,
            arrows: ARROWS,
            moves: VecDeque::new(),
            moving: None,
            bars: HashMap::new(),
            idle: false,
            asked_in: false,
            dead: false,
            doomed: None,
            skills,
            school,
        }
    }

    fn school(&self) -> &School {
        &self.skills.rules.school[self.school]
    }

    fn skill(&self, at: usize) -> &Skill {
        &self.skills.known[self.school][at]
    }

    /// Who has the `role` in its school, and the HP.
    fn who(&self, role: Role) -> Option<(u32, u32)> {
        let name = name(&role.user(self.school().mastery));
        self.skills.seen().players.get(&name).copied()
    }

    /// The living monsters of its school, the nearest first.
    fn monsters(&self) -> Vec<u32> {
        let (region, x, _, z) = self.school().at;
        let [east, north] = place(region, x.into(), z.into());
        let far = |at: Spot| (at[0] - east).hypot(at[1] - north);
        let seen = self.skills.seen();
        let all = seen.monsters.iter().map(|(uid, at)| (far(*at), *uid));
        let mut near: Vec<(f64, u32)> = all.filter(|(far, _)| *far <= NEAR).collect();
        near.sort_by(|a, b| a.0.total_cmp(&b.0));
        near.into_iter().map(|(_, uid)| uid).collect()
    }

    fn hears(&mut self, now: Instant, uid: u32, packet: &Packet) {
        match packet {
            Packet::AmmoLeft(left) => self.arrows = left.count,
            Packet::InventoryOperationResponse(answer) if self.moving.take().is_some() => {
                if let Some(code) = answer.error {
                    let mastery = self.school().mastery;
                    let what = format!("{mastery} cannot change its weapon: {code:04X}");
                    self.skills.trouble(what);
                }
            }
            Packet::EntityBarsUpdate(bars) => self.bars(uid, bars),
            Packet::EntityStateUpdate(state) if state.kind == STATE_KIND_LIFE => {
                if self
                    .who(Role::Friend)
                    .is_some_and(|(friend, _)| friend == state.unique_id)
                {
                    let raised = self.dead && !state.is_death();
                    self.dead = state.is_death();
                    let cast = self.cast.as_mut().filter(|_| raised);
                    cast.into_iter().for_each(|cast| cast.found.raised = true);
                }
            }
            _ => {}
        }
        let players = ROLES.map(|role| self.who(role).map(|(uid, _)| uid));
        let Some(cast) = &mut self.cast else {
            return;
        };
        match packet {
            Packet::ObjectActionResponse(ObjectActionResponse::Started { .. }) => {
                (cast.begun, cast.since) = (true, now);
            }
            Packet::ObjectActionResponse(ObjectActionResponse::Ended { .. }) if cast.begun => {
                cast.ended = Some(now);
            }
            Packet::ObjectActionUpdate(ObjectActionUpdate::Failure { error }) => {
                cast.refused = Some(*error);
            }
            Packet::ObjectActionUpdate(ObjectActionUpdate::Success {
                source,
                instance,
                kind,
                ..
            }) if *source == uid => {
                cast.instance = Some(*instance);
                cast.found.sees(kind);
            }
            Packet::SkillEnd(SkillEnd::Success { instance, kind, .. })
                if cast.instance == Some(*instance) =>
            {
                cast.found.sees(kind);
            }
            Packet::SkillEnd(SkillEnd::Failure { error, instance })
                if cast.instance == Some(*instance) =>
            {
                cast.refused = Some(*error);
            }
            Packet::BuffAdd(buff) => {
                let on = Some(buff.unique_id);
                let aimed = matches!(&cast.target,
                    ActionTarget::Entity { unique_id } if *unique_id == buff.unique_id);
                if aimed || players.contains(&on) {
                    cast.found.buff = Some(buff.ref_skill_id);
                }
            }
            _ => {}
        }
    }

    /// Somebody's HP, MP or states are others now.
    fn bars(&mut self, uid: u32, bars: &EntityBarsUpdate) {
        if bars.unique_id == uid {
            self.mp = bars.mp.unwrap_or(self.mp);
        }
        let players = ROLES.map(|role| self.who(role));
        let player = players
            .into_iter()
            .flatten()
            .find(|(one, _)| *one == bars.unique_id);
        if player.is_none() && !self.monsters().contains(&bars.unique_id) {
            return;
        }
        let (hp, states) = self.bars.entry(bars.unique_id).or_default();
        let before = hp.or(player.map(|(_, hp)| hp));
        *hp = bars.hp.or(*hp);
        let healed = match (before, bars.hp) {
            (Some(before), Some(hp)) if bars.source & BARS_SOURCE_REGEN == 0 => {
                hp.saturating_sub(before)
            }
            _ => 0,
        };
        let came = bars.bad_status.unwrap_or(*states) & !*states;
        *states = bars.bad_status.unwrap_or(*states);
        if let Some(cast) = &mut self.cast {
            cast.found.healed += healed;
            cast.found.states |= came;
        }
    }

    /// What it asks the server for next, if it waits for nothing. Before it is `dressed` it only
    /// tries what it lacks the MP for, as it has none at first; and it must be `bare` of buffs.
    fn next(&mut self, now: Instant, uid: u32, dressed: bool, bare: bool) -> Option<Packet> {
        if let Some(cast) = &self.cast {
            let verdict = cast.verdict(now)?;
            let cast = self.cast.take()?;
            if let Some(again) = self.judged(now, cast, verdict) {
                return Some(again);
            }
        }
        let waits = |at: Option<Instant>| at.is_some_and(|at| now < at);
        if waits(self.pause) || waits(self.moving.map(|since| since + SILENT)) || !bare {
            return None;
        }
        self.pause = Some(now + PAUSE);
        self.moving = None;
        if let Some(step) = self.moves.pop_front() {
            self.moving = Some(now);
            return Some(InventoryOperationRequest::Move(step).into());
        }
        if dressed && !self.asked_in {
            let (unique_id, setup) = (self.who(Role::Friend)?.0, SETUP);
            self.asked_in = true;
            self.pause = Some(now + JOINS);
            return Some(PartyCreationRequest { unique_id, setup }.into());
        }
        let plan = self.plan(now, uid, dressed);
        self.idle = plan.is_none();
        let Some((at, case, weapon, target)) = plan else {
            self.dooms(now);
            let lacks =
                |task: &Task| task.case != Case::Poor && self.mp < self.skill(task.skill).mp;
            let drinks = dressed && !waits(self.sips) && self.tasks.iter().any(lacks);
            return drinks.then(|| {
                self.sips = Some(now + SIPS);
                let (slot, type_id) = (home(self.school().weapon.len()), POTION);
                ItemUseRequest::Simple { slot, type_id }.into()
            });
        };
        if self.holds != Some(weapon) {
            self.moves = self.change(weapon);
            self.holds = Some(weapon);
            return None;
        }
        Some(self.casts(now, at, case, target))
    }

    fn casts(&mut self, now: Instant, skill: usize, case: Case, target: ActionTarget) -> Packet {
        let ref_skill_id = self.skill(skill).id;
        self.cast = Some(Cast::new(now, skill, case, target.clone()));
        let cast = ActionCommand::CastSkill {
            ref_skill_id,
            target,
        };
        ObjectActionRequest::Execute(cast).into()
    }

    /// Notes how a cast came out. If the server began it, the skill rests now, and it is the time
    /// to try that too.
    fn judged(&mut self, now: Instant, cast: Cast, verdict: Verdict) -> Option<Packet> {
        let skill = self.skill(cast.skill);
        let (due, rests) = (skill.due(cast.case), skill.rests);
        let right = verdict.is(due);
        {
            let mut came = self.skills.came.lock().expect("what came");
            let last = came
                .entry((self.school, cast.skill, cast.case))
                .or_insert(verdict);
            if !last.is(due) {
                *last = verdict;
            }
        }
        for task in &mut self.tasks {
            if (task.skill, task.case) == (cast.skill, cast.case) {
                (task.tries, task.from) = (task.tries + 1, Some(now + AGAIN));
            }
        }
        self.tasks.retain(|task| {
            let this = (task.skill, task.case) == (cast.skill, cast.case);
            task.tries < TRIES && !(this && right)
        });
        if cast.instance.is_none() && !matches!(verdict, Verdict::Works(_)) {
            return None;
        }
        self.ready.insert(cast.skill, now + rests);
        let open = |task: &Task| (task.skill, task.case) == (cast.skill, Case::Resting);
        let again = cast.case != Case::Resting && now + PAUSE < cast.since + rests;
        (again && self.tasks.iter().any(open))
            .then(|| self.casts(now, cast.skill, Case::Resting, cast.target))
    }

    /// What can be tried now and is best tried first: the skill and the case, the weapon for it
    /// and the target. What lacks the MP goes first, then what goes with the weapon it holds.
    fn plan(
        &mut self,
        now: Instant,
        uid: u32,
        dressed: bool,
    ) -> Option<(usize, Case, usize, ActionTarget)> {
        let weapons = &self.school().weapon;
        let can = |(at, task): (usize, &Task)| {
            let skill = self.skill(task.skill);
            let rests = self.ready.get(&task.skill).copied().max(task.from);
            let poor = task.case == Case::Poor;
            if rests.is_some_and(|until| now < until) || poor != (self.mp < skill.mp) {
                return None;
            }
            let fits = |weapon: &Weapon| skill.fits(weapon) != (task.case == Case::Misarmed);
            let held = self.holds.filter(|nth| fits(&weapons[*nth]));
            let weapon = held.or_else(|| weapons.iter().position(fits))?;
            let target = self.target(uid, skill, task.case)?;
            let late = task.case == Case::Dead;
            let rank = (late, !poor, held.is_none(), task.case, skill.mp);
            (dressed || poor).then_some((rank, at, weapon, target))
        };
        let all = self.tasks.iter().enumerate().filter_map(can);
        let (_, at, weapon, target) = all.min_by_key(|(rank, ..)| *rank)?;
        let task = &mut self.tasks[at];
        let (skill, case) = (task.skill, task.case);
        if case != Case::Resting {
            return Some((skill, case, weapon, target));
        }
        // It has to be cast first, and `judged` tries it again then.
        task.tries += 1;
        let case = self.skill(skill).whom();
        Some((skill, case, weapon, target))
    }

    /// On whom it casts a skill in this case, if that one is there.
    fn target(&self, uid: u32, skill: &Skill, case: Case) -> Option<ActionTarget> {
        // The server says what it lacks before it looks at whom the skill is for.
        let lacks = matches!(case, Case::Poor | Case::Misarmed);
        let case = match case {
            Case::Resting => skill.whom(),
            _ if lacks => skill.whom(),
            case => case,
        };
        let friend = || self.who(Role::Friend).map(|(uid, _)| uid);
        let unique_id = match case {
            Case::Ground => {
                let (region, x, y, z) = self.school().at;
                let place = HitPosition { region, x, y, z };
                return Some(ActionTarget::Ground { place });
            }
            Case::Own => Some(uid),
            Case::Friend => friend().filter(|_| lacks || !self.dead),
            Case::Dead => friend().filter(|_| lacks || self.dead),
            Case::Foe => self.who(Role::Foe).map(|(uid, _)| uid),
            Case::Monster => self.monsters().first().copied(),
            _ => return Some(ActionTarget::None),
        };
        unique_id.map(|unique_id| ActionTarget::Entity { unique_id })
    }

    /// Has its friend die once only the skills for the dead want it.
    fn dooms(&mut self, now: Instant) {
        let wants = |case: Case| self.tasks.iter().any(|task| task.case == case);
        let asked = self.doomed.is_some_and(|since| now < since + AGAIN);
        if self.dead || asked || !wants(Case::Dead) || wants(Case::Friend) {
            return;
        }
        if let Some((uid, _)) = self.who(Role::Friend) {
            self.doomed = Some(now);
            self.skills.seen().doomed.push(uid);
        }
    }

    /// The moves in the bag after which it holds weapon `nth`.
    fn change(&self, nth: usize) -> VecDeque<InventoryMoveRequest> {
        let weapons = &self.school().weapon;
        let step = |source, target, amount| InventoryMoveRequest {
            source,
            target,
            amount,
        };
        let other = |weapon: &Weapon| match weapon.arrows {
            Some(_) => Some(self.arrows),
            None => weapon.shield.map(|_| 1),
        };
        let mut out = VecDeque::new();
        if let Some(old) = self.holds {
            let much = other(&weapons[old]);
            out.extend(much.map(|much| step(OTHER_HAND, home(old) + 1, much)));
            out.push_back(step(HAND, home(old), 1));
        }
        out.push_back(step(home(nth), HAND, 1));
        let much = other(&weapons[nth]);
        out.extend(much.map(|much| step(home(nth) + 1, OTHER_HAND, much)));
        out
    }
}

#[cfg(test)]
mod tests {
    use packets::agent::ingame::{BuffAdd, EntityStateUpdate, LIFE_STATE_ALIVE, LIFE_STATE_DEAD};
    use packets::agent::inventory::{InventoryOperationResponse, InventoryOperationResult};

    use super::*;

    const SWORD: Weapon = Weapon {
        kind: 2,
        item: 71,
        shield: Some(251),
        arrows: None,
    };
    const BOW: Weapon = Weapon {
        kind: 6,
        item: 215,
        shield: None,
        arrows: Some(62),
    };
    /// The unique ids of those who stand around in these tests.
    const CASTER: u32 = 1;
    const FRIEND: u32 = 2;
    const FOE: u32 = 3;
    const MONSTER: u32 = 4;

    fn rules() -> Rules {
        let school = School {
            mastery: 257,
            model: 1907,
            at: (24744, 280, 19, 1270),
            weapon: vec![SWORD, BOW],
        };
        Rules {
            level: 110,
            strength: 6000,
            intellect: 320,
            potion: 16,
            monster: 3954,
            monsters: 1,
            school: vec![school],
        }
    }

    /// Skill data whose rows have nothing but zeros besides these columns.
    fn data(rows: &[&[(usize, u32)]]) -> SkillData {
        let line = |cells: &&[(usize, u32)]| {
            let mut row = vec!["0".to_owned(); 120];
            for (column, cell) in cells.iter() {
                row[*column] = cell.to_string();
            }
            row.join("\t")
        };
        let lines: Vec<String> = rows.iter().map(line).collect();
        SkillData::parse_shard(&lines.join("\n")).unwrap()
    }

    /// A skill that rests for a minute and costs 10 MP times its id.
    fn skill(id: u32, on: &[Case]) -> Skill {
        Skill {
            id,
            mp: 10 * id,
            rests: Duration::from_secs(60),
            aims: !on.is_empty(),
            on: on.to_vec(),
            ..Skill::default()
        }
    }

    /// What the bots share if their school has these skills and everybody is there.
    fn skills(known: &[Skill]) -> Arc<Skills> {
        let mut skills = Skills::new(&rules(), &SkillData(HashMap::new()));
        skills.known = vec![known.to_vec()];
        let (region, x, _, z) = rules().school[0].at;
        let mut seen = skills.seen();
        for (role, uid) in ROLES.into_iter().zip([CASTER, FRIEND, FOE]) {
            seen.players.insert(name(&role.user(257)), (uid, 100));
        }
        seen.monsters = vec![(MONSTER, place(region, x.into(), z.into()))];
        drop(seen);
        Arc::new(skills)
    }

    #[test]
    fn who_casts_has_the_highest_rank_that_its_level_allows() {
        let row = |id, group, rank, activity, mastery, level, tab| {
            [
                (1, id),
                (2, group),
                (7, rank),
                (8, activity),
                (34, mastery),
                (36, level),
                (57, tab),
            ]
        };
        let rows = [
            row(10, 1, 1, 2, 257, 1, 0),
            row(11, 1, 2, 2, 257, 110, 0),
            row(12, 1, 3, 2, 257, 111, 0),
            row(20, 2, 1, 0, 257, 1, 0),
            row(30, 3, 1, 2, 257, 1, 255),
            row(40, 4, 1, 2, 258, 1, 0),
            row(50, 5, 1, 1, 257, 1, 0),
        ];
        let rows: Vec<&[(usize, u32)]> = rows.iter().map(|row| &row[..]).collect();
        let known = known(&data(&rows), 257, 110);
        let ids: Vec<u32> = known.iter().map(|skill| skill.id).collect();
        assert_eq!(ids, [11, 50]);
    }

    #[test]
    fn a_blow_has_to_work_on_monsters_and_foes_and_on_nobody_else() {
        // It wants a target, a sword and 60 MP and rests for 5 s.
        let row = [
            (1, 9),
            (14, 5000),
            (22, 1),
            (29, 1),
            (30, 1),
            (50, 2),
            (51, 255),
            (53, 60),
        ];
        let blow = Skill::of(&data(&[&row]).0[&9]);
        let due = |case: Case| (case, blow.due(case));
        let cases = blow.cases(&[SWORD, BOW]).into_iter().map(due);
        let all = [
            (Case::Poor, Some(0x3004)),
            (Case::Misarmed, Some(0x300D)),
            (Case::Nobody, Some(NOTHING)),
            (Case::Own, Some(0x3006)),
            (Case::Friend, Some(0x3006)),
            (Case::Monster, None),
            (Case::Foe, None),
            (Case::Resting, Some(0x3005)),
        ];
        assert_eq!(cases.collect::<Vec<_>>(), all);
        // Without another weapon it is never cast with the wrong one.
        assert!(!blow.cases(&[SWORD]).contains(&Case::Misarmed));
    }

    #[test]
    fn a_try_counts_once_the_server_has_answered() {
        let start = Instant::now();
        let after = |ms| start + Duration::from_millis(ms);
        let asked = Cast::new(start, 0, Case::Own, ActionTarget::None);
        assert_eq!(asked.verdict(after(3_999)), None);
        assert_eq!(asked.verdict(after(4_000)), Some(Verdict::Silent));
        let refused = Cast {
            refused: Some(WRONG_TARGET),
            ..asked.clone()
        };
        assert_eq!(refused.verdict(start), Some(Verdict::Refused(0x3006)));
        let found = Found {
            hurt: 7,
            ..Found::default()
        };
        let over = Cast {
            begun: true,
            ended: Some(after(5_000)),
            found,
            ..asked
        };
        assert_eq!(over.verdict(after(5_799)), None);
        assert_eq!(over.verdict(after(5_800)), Some(Verdict::Works(found)));
        let empty = Cast {
            found: Found::default(),
            ..over
        };
        assert_eq!(empty.verdict(after(5_800)), Some(Verdict::Refused(NOTHING)));
    }

    #[test]
    fn a_bot_lays_away_what_it_holds_before_it_takes_another_weapon() {
        let mut caster = Caster::new(skills(&[]), 0);
        let steps = |moves: VecDeque<InventoryMoveRequest>| -> Vec<(u8, u8, u16)> {
            let step = |one: InventoryMoveRequest| (one.source, one.target, one.amount);
            moves.into_iter().map(step).collect()
        };
        assert_eq!(steps(caster.change(0)), [(13, 6, 1), (14, 7, 1)]);
        caster.holds = Some(0);
        let to_the_bow = [(7, 14, 1), (6, 13, 1), (15, 6, 1), (16, 7, 250)];
        assert_eq!(steps(caster.change(1)), to_the_bow);
        (caster.holds, caster.arrows) = (Some(1), 240);
        assert_eq!(steps(caster.change(0))[0], (7, 16, 240));
    }

    #[test]
    fn the_world_has_three_characters_for_a_school_and_its_monsters() {
        let people = rules().people(&SkillData(HashMap::new()));
        let people: HashMap<String, Value> = people.into_iter().collect();
        assert_eq!(rules().crowd(), (3, "skill".to_owned()));
        for end in ["a", "b", "c"] {
            let user = format!("skill257{end}");
            assert_eq!(people[&format!("konto_{user}")]["name"], user);
            let figure = &people[&format!("charakter_{user}")];
            assert_eq!(figure["name"], format!("Skill257{end}"));
        }
        assert_eq!(people["mobs"].as_array().map(Vec::len), Some(1));
        let bag = people["charakter_skill257a"]["tasche"].as_array().unwrap();
        let bag = bag.iter().map(|it| (&it["fach"], &it["ref"]));
        let slots: Vec<(&Value, &Value)> = bag.collect();
        let all = [(4, 16), (0, 71), (1, 251), (2, 215), (3, 62)];
        assert_eq!(slots.len(), all.len());
        assert!(slots
            .iter()
            .zip(all)
            .all(|((slot, it), one)| **slot == one.0 && **it == one.1));
    }

    /// A server that keeps to the data, and what it knows of who casts.
    #[derive(Default)]
    struct Server {
        mp: u32,
        /// Where what it holds lay in the bag.
        weapon: u8,
        rests: HashMap<u32, Instant>,
        friend_is_dead: bool,
    }

    impl Server {
        fn bars(&self) -> Packet {
            let bars = EntityBarsUpdate {
                unique_id: CASTER,
                source: 0,
                flag: 2,
                hp: None,
                mp: Some(self.mp),
                unknown16: None,
                bad_status: None,
                bad_status_levels: Vec::new(),
            };
            bars.into()
        }

        fn friend(&mut self, value: u8) -> Packet {
            self.friend_is_dead = value == LIFE_STATE_DEAD;
            let state = EntityStateUpdate {
                unique_id: FRIEND,
                kind: STATE_KIND_LIFE,
                value,
                unk_u8_00: None,
            };
            state.into()
        }

        fn answers(&mut self, now: Instant, skills: &[Skill], asked: Packet) -> Vec<Packet> {
            match asked {
                Packet::CapeRequest(CapeRequest { cape }) => {
                    let unique_id = CASTER;
                    vec![CapeResponse::Worn { unique_id, cape }.into()]
                }
                Packet::InventoryOperationRequest(InventoryOperationRequest::Move(step)) => {
                    if step.target == HAND {
                        self.weapon = step.source;
                    }
                    let moved = InventoryOperationResult::Move {
                        source: step.source,
                        target: step.target,
                        amount: step.amount,
                        chained: Vec::new(),
                    };
                    let moved = InventoryOperationResponse {
                        result: 1,
                        operation: Some(moved),
                        error: None,
                    };
                    vec![moved.into()]
                }
                Packet::ItemUseRequest(_) => {
                    self.mp = 100;
                    vec![self.bars()]
                }
                Packet::ObjectActionRequest(ObjectActionRequest::Execute(
                    ActionCommand::CastSkill {
                        ref_skill_id,
                        target,
                    },
                )) => {
                    let skill = skills.iter().find(|skill| skill.id == ref_skill_id);
                    self.casts(now, skill.unwrap(), target)
                }
                _ => Vec::new(),
            }
        }

        fn casts(&mut self, now: Instant, skill: &Skill, target: ActionTarget) -> Vec<Packet> {
            let case = match target {
                ActionTarget::None => Case::Nobody,
                ActionTarget::Ground { .. } => Case::Ground,
                ActionTarget::Entity { unique_id } => match unique_id {
                    CASTER => Case::Own,
                    FRIEND if self.friend_is_dead => Case::Dead,
                    FRIEND => Case::Friend,
                    FOE => Case::Foe,
                    _ => Case::Monster,
                },
            };
            let weapon = if self.weapon == home(0) { SWORD } else { BOW };
            let lacks = [
                (
                    self.rests.get(&skill.id).is_some_and(|until| now < *until),
                    RESTS,
                ),
                (!skill.fits(&weapon), WRONG_WEAPON),
                (self.mp < skill.mp, NO_MP),
            ];
            let lacks = lacks.into_iter().find(|(is, _)| *is).map(|(_, code)| code);
            let begins = ObjectActionResponse::Started { queue_len: 1 };
            let ends = ObjectActionResponse::Ended { queue_len: 0 };
            match lacks.or(skill.due(case)) {
                None => {}
                Some(NOTHING) => return vec![begins.into(), ends.into()],
                Some(error) => return vec![ObjectActionUpdate::Failure { error }.into()],
            }
            self.mp -= skill.mp;
            self.rests.insert(skill.id, now + skill.rests);
            let buff = BuffAdd {
                unique_id: CASTER,
                ref_skill_id: skill.id,
                buff_instance_id: 0,
                skill_fields: Bytes::new(),
            };
            let mut out = vec![begins.into(), buff.into(), self.bars()];
            if case == Case::Dead {
                out.push(self.friend(LIFE_STATE_ALIVE));
            }
            out.push(ends.into());
            out
        }
    }

    #[test]
    fn a_school_goes_through_every_case_of_its_skills() {
        let all = [
            Skill {
                weapons: vec![SWORD.kind],
                ..skill(1, &[Case::Monster, Case::Foe])
            },
            Skill {
                weapons: vec![BOW.kind],
                ..skill(2, &[Case::Monster])
            },
            skill(3, &[Case::Own, Case::Friend]),
            skill(4, &[]),
            skill(5, &[Case::Ground]),
            skill(6, &[Case::Dead]),
        ];
        let skills = skills(&all);
        let account = Account {
            user: Role::Caster.user(257),
            password: String::new(),
            place: None,
            probe: String::new(),
            weapon: String::new(),
        };
        let mut pupil = Pupil::new(&skills, &account).unwrap();
        pupil.uid = Some(CASTER);
        let (mut server, start) = (Server::default(), Instant::now());
        // Ten minutes, of which the others take twenty seconds to come.
        for beat in 0..12_000 {
            let now = start + Duration::from_millis(50) * beat;
            let asked = pupil.act(now, Some(start + Duration::from_secs(20)));
            if asked.iter().any(|it| matches!(it, Packet::CapeRequest(_))) {
                // While it stands still for its cape it gets MP.
                let came = skills.came.lock().unwrap();
                assert!((0..all.len()).all(|at| came.contains_key(&(0, at, Case::Poor))));
            }
            let answers = |it| server.answers(now, &all, it);
            let mut heard: Vec<Packet> = asked.into_iter().flat_map(answers).collect();
            if skills.seen().doomed.pop().is_some() {
                heard.push(server.friend(LIFE_STATE_DEAD));
            }
            for (opcode, data) in heard.into_iter().map(Packet::into_serialize) {
                pupil.hear(now, opcode, &data);
            }
        }
        let came = skills.came.lock().unwrap();
        for (at, skill) in all.iter().enumerate() {
            for case in skill.cases(&[SWORD, BOW]) {
                let verdict = came.get(&(0, at, case));
                let right = verdict.is_some_and(|verdict| verdict.is(skill.due(case)));
                assert!(right, "{} {case:?}: {verdict:?}", skill.id);
            }
        }
        assert!(skills.troubles.lock().unwrap().is_empty());
    }
}
