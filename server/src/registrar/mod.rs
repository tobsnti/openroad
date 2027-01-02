//! What a module adds to the world: the client requests it acts on, what it
//! keeps and what it does with time (ADR 0015).
//!
//! Idea: a handler takes its request as a type, and the type stands for the
//! opcode ([`C2s`]). So no handler gets the body of another packet, and a
//! packet that only servers send cannot have one. The registrar reads the
//! body strictly, checks the session's phase and calls the handler. What the
//! client is owed in return is the handler's signature, with a method for
//! each: [`Registrar::handle`], [`Registrar::handle_silent`] and
//! [`Registrar::handle_locked`]. Where several modules share an opcode, each
//! takes its own sub-kinds of it ([`Registrar::handle_sub`]).
//!
//! Each module registers its own, and [`crate::features`] lists the modules
//! (`docs/server-features.md` shows how).

mod phases;
mod state;
#[cfg(test)]
mod tests;

use std::any::{Any, TypeId};
use std::collections::{BTreeMap, HashMap};
use std::panic::Location;

use bytes::Bytes;
use packets::agent::character_data::{InventoryItem, ParsedCharacterInfo};
use packets::agent::entity_spawn::SpawnedEntity;
use packets::agent::flagwar::FlagWarOffer;
use packets::agent::guild::GuildMember;
use packets::agent::guild_leadership::GuildGpHistoryEntry;
use packets::agent::ingame::CharacterDied;
use packets::agent::inventory::{InventoryMoveRequest, ItemUseRequest};
use packets::agent::murder::Mark;
use packets::identity;
use packets::judge::{decode_exact, decode_exact_as};
use packets::login::BanInfo;
use packets::{C2s, Packet, S2c, SubKind};
use sro_textdata::shops::ShopCurrency;
use sro_textdata::teleport::TeleportInfo;

pub use phases::Phases;
pub(crate) use state::States;

use crate::boosts::Boosts;
use crate::filter::{Answer, Filter};
use crate::gameworld::Shrine;
use crate::layer::Layer;
use crate::persist::rows::Rows;
use crate::persist::{Migrations, Persist};
use crate::refdata::{Buff, RefData};
use crate::store::{AccountId, Character, Item, Position, Store};
use crate::talk::Entry;
use crate::tick::{Part, Stage};
use crate::world::{reason_of, Reason, SessionId, World};

/// A body a handler can take: it can be read strictly ([`decode_exact_as`]).
pub trait Body: Clone + TryFrom<Bytes> + Into<Bytes> + 'static {}

impl<P: Clone + TryFrom<Bytes> + Into<Bytes> + 'static> Body for P {}

/// What the modules registered. Two handlers for one request are a mistake in
/// the wiring and panic when the server starts, as two states of one type do.
#[derive(Default)]
pub struct Registrar {
    /// By opcode, and by sub-kind where the modules share the opcode.
    handlers: BTreeMap<(u16, Option<u8>), Box<Run>>,
    /// Each with where it was registered, which names it to whoever measures them.
    timers: Vec<(Stage, &'static Location<'static>, Timer)>,
    starts: Vec<fn(&mut World)>,
    opens: Vec<fn(&mut World, Layer)>,
    closes: Vec<fn(&mut World, Layer)>,
    enters: Vec<Hook>,
    leaves: Vec<Hook>,
    interrupts: Vec<Hook>,
    stirs: Vec<Hook>,
    deeds: Vec<Hook>,
    talks: Vec<Hook>,
    appears: Vec<Hook>,
    hurts: Vec<fn(&mut World, u32, u32, u32)>,
    heals: Vec<fn(&mut World, u32, u32, u32)>,
    calms: Vec<fn(&mut World, u32, u32, u32)>,
    kills: Vec<fn(&mut World, u32, u32)>,
    deaths: Vec<fn(&mut World, Death)>,
    strikes: Vec<fn(&mut World, u32, u32, u32)>,
    companion_deaths: Vec<fn(&mut World, u32, u32)>,
    dismissals: Vec<Hook>,
    captive_losses: Vec<fn(&mut World, u32, u32, CaptiveLost)>,
    collected: Vec<fn(&mut World, u32, u32)>,
    earns: Vec<fn(&mut World, u32, u32)>,
    unlearns: Vec<fn(&mut World, u32, u32)>,
    regains: Vec<fn(&mut World, u32, u32)>,
    trades: Vec<fn(&mut World, u32, u64, u64)>,
    talk_ends: Vec<fn(&mut World, u32, u32)>,
    selects: Vec<fn(&mut World, u32, u32)>,
    zones: Vec<fn(&mut World, u32, &str)>,
    npcs: Vec<fn(&mut World, u32)>,
    levels: Vec<fn(&mut World, u32)>,
    rises: Vec<fn(&mut World, u32, u8)>,
    suits: Vec<fn(&mut World, u32)>,
    drafts: Vec<Hook>,
    shrine_quests: Vec<fn(&mut World, u32)>,
    shrine_points: Vec<fn(&mut World, u32, Shrine, u32)>,
    berserk_levels: Vec<fn(&mut World, u32, u8)>,
    drops: Vec<Drops>,
    wants: Vec<Wants>,
    quests_to_do: Vec<QuestToDo>,
    has_shrine_quest: Vec<fn(&World, u32) -> bool>,
    items: Vec<fn(&mut World, u32, u32, i32)>,
    topics: Vec<Topics>,
    greetings: Vec<fn(&World, u32, u32) -> Vec<u8>>,
    flag_war: Option<fn(&World, u32, u32) -> Option<FlagWarOffer>>,
    erases: Vec<fn(&mut World, &Character)>,
    states: Vec<Load>,
    /// Of the states that outlive the process.
    changed: Vec<Changed>,
    migrations: Vec<Migrations>,
    filter: Filter,
    dimensions: Vec<(&'static str, Dimension)>,
    refusals: BTreeMap<u16, Refusal>,
    /// By the channel's number on the wire.
    channels: BTreeMap<u8, Channel>,
    /// By the group's number on the wire.
    letter_groups: BTreeMap<u8, LetterGroup>,
    looks: Vec<Look>,
    companion_looks: Vec<Look>,
    monster_looks: Vec<Look>,
    item_looks: Vec<ItemLook>,
    boosts: Vec<Boost>,
    lasting_boosts: Vec<LastingBoost>,
    records: Vec<Box<Record>>,
    hunters: Option<Together>,
    sharers: Option<Together>,
    companion_bag: Option<fn(&mut World, u32, Item) -> Result<Item, u16>>,
    cargo: Option<(CargoOf, CargoMut)>,
    comrades: Option<Together>,
    foes: Vec<(u8, Foes)>,
    assault: Option<fn(&World, u32, u32) -> Assault>,
    guilt: Option<fn(&World, u32) -> Guilt>,
    must_walk: Option<fn(&World, u32) -> bool>,
    collections: Option<fn(&World, u32, u32) -> bool>,
    disguises: Option<Disguises>,
    rooted: Option<fn(&World, u32) -> bool>,
    attack_bars: Vec<fn(&World, u32, u32) -> Option<u16>>,
    logout_bars: Vec<fn(&World, u32) -> Option<u16>>,
    hang_up: Option<fn(&mut World, u32)>,
    suit_bars: Vec<fn(&World, u32) -> Option<u16>>,
    gate_bars: Vec<fn(&World, u32, &TeleportInfo) -> Option<u16>>,
    match_bars: Vec<fn(&World, u32) -> bool>,
    passages: Vec<fn(&World, u32, u32) -> Option<Passage>>,
    login_bars: Vec<fn(&World, AccountId) -> Option<BanInfo>>,
    /// By the type of the request, the [`RequestBar`]s of it.
    request_bars: HashMap<TypeId, Box<dyn Any + Send + Sync>>,
    silences: Vec<fn(&World, u32) -> Option<Packet>>,
    festivals: Vec<Festival>,
    guests: Vec<Guest>,
    gainers: Option<Gainers>,
    kill_bonuses: Vec<BonusOf>,
    gm_level: Option<GmLevel>,
    guilds: Option<(GuildOf, KnownGuildOf, SetPost, SpendPoints, SpentPoints)>,
    structures: Option<(StructureBar, StructureStruck)>,
    fortress_war: Option<(InWar, WarReturn, WarPartOf)>,
    matches: Option<(InMatch, Raises)>,
    fortress_npcs: Option<(TaxPercent, TaxIncome, Serves)>,
    captives: Option<(CatchIt, LeadsOne, PartWith, LeadIt)>,
    /// What becomes of a used item, by its TypeIDs.
    item_uses: BTreeMap<(u32, u32, u32, u32), ItemUse>,
    /// Whom an item of a single kind is thrown at. It goes before its TypeIDs.
    thrown: BTreeMap<u32, ThrownAt>,
    /// The use of the items that lay a snare, whatever their TypeIDs are.
    snares: Option<ItemUse>,
    foe_of: Option<fn(&World, u32) -> Option<u32>>,
    /// The worn slots that are not the inventory's own.
    worn_slots: BTreeMap<u8, WornSlot>,
    member_classes: BTreeMap<Group, MemberClass>,
    mercenaries: Option<(Mercenaries, Abilities)>,
    earned_buffs: Vec<EarnedBuffs>,
    lasting_buffs: Option<LastingBuffs>,
    purses: HashMap<ShopCurrency, Purse>,
}

type Run = dyn Fn(&mut World, SessionId, &[u8]) -> Outcome + Send + Sync;
type Load = fn(&mut States, &dyn Store) -> Result<(), String>;
type Changed = fn(&mut States, &mut Rows, &mut Rows);
type Timer = fn(&mut World);
type Hook = fn(&mut World, u32);
type Drops = fn(&mut World, u32, u32) -> Vec<(u32, Item)>;
type Wants = fn(&World, u32, u32) -> bool;
type QuestToDo = fn(&World, u32, &str) -> bool;
type Topics = fn(&World, u32, u32) -> Vec<Entry>;
type Dimension = fn(&World, u32) -> u8;
type Refusal = fn(&World, u32) -> Packet;
type Channel = fn(&World, u32) -> Result<Vec<SessionId>, u16>;
type LetterGroup = fn(&World, u32, Vec<String>) -> Result<Vec<String>, u16>;
type Look = fn(&World, u32, &mut SpawnedEntity);
type ItemLook = fn(&World, &Item, &mut InventoryItem);
type Boost = fn(&World, u32) -> Boosts;
type LastingBoost = fn(&Character, &RefData) -> Boosts;
type Record = dyn Fn(&World, &Character, &mut ParsedCharacterInfo) + Send + Sync;
type Together = fn(&World, u32) -> Option<Vec<u32>>;
type Gainers = fn(&World, u32, Position) -> Option<Vec<(u32, f32)>>;
type BonusOf = fn(&mut World, u32, f32) -> KillBonus;
type Foes = fn(&World, u32, u32) -> Option<bool>;
type GmLevel = fn(&World, AccountId) -> u8;
type GuildOf = fn(&World, u32) -> Option<u32>;
type KnownGuildOf = fn(&World, u32) -> Option<KnownGuild<'_>>;
type SetPost = fn(&mut World, u32, u32, u8);
type SpendPoints = fn(&mut World, u32, u32, u32, u8);
type SpentPoints = fn(&World, u32) -> Vec<GuildGpHistoryEntry>;
type StructureBar = fn(&World, u32, u32) -> Option<u16>;
type StructureStruck = fn(&mut World, u32, u32, u32);
type InWar = fn(&World, u32) -> bool;
type WarReturn = fn(&mut World, u32) -> Option<Position>;
type WarPartOf = fn(&World, u32) -> Option<WarPart>;
type InMatch = fn(&World, u32) -> Option<bool>;
type Raises = fn(&mut World, u32) -> bool;
type TaxPercent = fn(&World, u32, Option<u32>) -> i16;
type TaxIncome = fn(&mut World, u32, u64);
type Serves = fn(&World, u32, u8) -> bool;
type CatchIt = fn(&mut World, u32, u32, u32) -> Catch;
type LeadsOne = fn(&World, u32, u32) -> bool;
type PartWith = fn(&mut World, u32, u32);
type LeadIt = fn(&mut World, u32, u32);
type WornSlot = fn(&mut World, u32, InventoryMoveRequest) -> Result<(), u16>;
type ThrownAt = fn(&World, u32) -> Result<u32, u16>;
type MemberClass = fn(&World, u32) -> u8;
type Mercenaries = fn(&World, u32) -> Result<u8, u16>;
type Abilities = fn(&World, u32) -> u8;
type EarnedBuffs = (&'static [u32], fn(&World, u32) -> &'static [u32]);
type LastingBuffs = (
    fn(&World, u32, u32) -> bool,
    fn(&World, u32, &Buff) -> Result<(), u16>,
    fn(&mut World, u32, &Buff),
);
type Purse = (
    fn(&World, u32, u64) -> Result<(), u16>,
    fn(&mut World, u32, u64),
);
type CargoOf = fn(&World, u32) -> Option<Cargo<'_>>;
type CargoMut = fn(&mut World, u32) -> Option<&mut Vec<Item>>;
type RequestBar<P> = fn(&World, u32, &P) -> Option<Vec<Packet>>;

/// The value of the dimension `logout` while a character counts down to it
/// (`server/data/msgfilter.tsv`).
pub(crate) const COUNTS_DOWN: u8 = 4;

/// What goes on only on some days of the year ([`Registrar::festival`]).
pub struct Festival {
    pub name: &'static str,
    /// The first and the last of its days, each a month and a day of it. The last may lie in
    /// the next year.
    pub days: [(u32, u32); 2],
    /// Begins it, or ends it.
    pub turn: fn(&mut World, bool),
}

/// A monster that comes up in place of others ([`Registrar::guest`]).
pub struct Guest {
    pub ref_id: u32,
    /// Whether it comes at the moment.
    pub comes: fn(&World) -> bool,
}

/// What others know of a guild ([`Registrar::guilds`]).
pub struct KnownGuild<'a> {
    pub name: &'a str,
    pub level: u8,
    pub points: u32,
    pub master: &'a str,
    /// The revision of its crest, 0 without one.
    pub crest: u32,
    /// The number of its union, 0 without one.
    pub union: u32,
    pub union_crest: u32,
    /// Whether it fights another guild.
    pub at_war: bool,
    pub members: &'a [GuildMember],
}

/// The part of a guild in the war for the fortresses ([`Registrar::fortress_war`]).
#[derive(Clone, Copy)]
pub struct WarPart {
    /// Whether it holds a fortress. Else it has applied for one.
    pub holds: bool,
    /// Whether the war is on, and not only to come.
    pub is_on: bool,
}

/// The bag of a transport pet that is in the game ([`Registrar::cargo`]).
pub struct Cargo<'a> {
    /// The unique id of the pet.
    pub pet: u32,
    /// How many slots the bag has, from 0 on.
    pub size: u8,
    pub items: &'a [Item],
    /// Whether the pet is near enough to its owner to trade out of its bag.
    pub in_reach: bool,
    /// How much its trade goods count for a character of its owner's level, 0 without any.
    pub scale: u32,
}

impl Cargo<'_> {
    /// 0 without trade goods, and up to 5 the more they are [F OpenVSRO, e404152d5], at the
    /// steps of the original's data [V Shard, _RefShardContentConfig.Value].
    pub(crate) fn stage(&self) -> u8 {
        const ABOVE: [u32; 5] = [0, 510, 918, 1428, 2142];
        ABOVE.map(|below| u8::from(self.scale > below)).iter().sum()
    }

    /// Whether special goods (3-3-8-2) are among the goods in it.
    pub(crate) fn has_special_goods(&self, refdata: &RefData) -> bool {
        let mut items = self.items.iter();
        items.any(|item| refdata.is_special_good(item.ref_id))
    }
}

/// The strifes between characters, by what one dies of there ([`Registrar::foes`]), the
/// strongest first [F OpenVSRO, e404152d5].
const STRIFES: [u8; 4] = [
    CharacterDied::FORTRESS_WAR,
    CharacterDied::FREE_BATTLE,
    CharacterDied::JOB,
    CharacterDied::GUILD_WAR,
];

/// How far a character may go with one that is no foe of its ([`Registrar::assault`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Assault {
    /// As far as with a foe.
    Open,
    /// It may attack the other, but what hits more than one leaves the other out.
    Aimed,
    /// Its attack is refused with the code.
    Barred(u16),
}

/// A blow killed a character ([`Registrar::on_death`]).
#[derive(Clone, Copy)]
pub struct Death {
    pub uid: u32,
    /// The monster or the character that struck it. A companion counts for its owner.
    pub by: u32,
    /// What it died of ([`CharacterDied::death_cause`]).
    pub cause: u8,
    /// The level it died with. By now it may have lost that one.
    pub level: u8,
}

/// What became of a throw at a monster ([`Registrar::captives`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Catch {
    /// The monster is gone, and its captive goes after the character.
    Caught,
    /// The throw missed, and the monster is as it was.
    Escaped,
    /// The character has nothing selected.
    NoTarget,
    /// What it has selected is out of reach.
    TooFar,
    /// It is not the monster that was asked for.
    OtherMonster,
    /// The character leads such a captive already.
    HasOne,
}

/// Why a character lost what a quest had it catch ([`Registrar::on_captive_lost`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CaptiveLost {
    /// It was killed.
    Died,
    /// Its owner was.
    OwnerDied,
}

/// Where a gate that a module put up leads one character, and whether it may go
/// ([`Registrar::passage`]).
#[derive(Clone, Debug, PartialEq)]
pub struct Passage {
    /// The places that the client is told of when it selects the gate, in the order in which it
    /// names them.
    pub ways: Vec<Position>,
    /// Why the character may not go through, if it may not: the code its request is refused with.
    pub barred: Option<u16>,
}

/// What a character has done to others that were no foes of its ([`Registrar::guilt`]).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Guilt {
    pub mark: Mark,
    /// Its penalty points: with any it is a murderer.
    pub points: u32,
}

/// What the module of the disguises knows and does ([`Registrar::disguise`]).
struct Disguises {
    goes_as: fn(&World, u32) -> Option<Disguise>,
    unmask: fn(&mut World, u32),
}

/// As whom a character goes about who looks like somebody else ([`Registrar::disguise`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Disguise {
    /// As the monster of this model, whose speed and whose blow it has.
    Monster(u32),
    /// As another character, which is a matter of looks alone.
    Character,
    /// As itself, risen in the form of a beast, which only keeps it from going berserk.
    Beast,
}

/// What a module adds to what a character gains by a kill ([`Registrar::kill_bonus`]).
#[derive(Clone, Copy, Default, PartialEq, Debug)]
pub struct KillBonus {
    /// So much more EXP and SP-EXP there is.
    pub percent: u32,
    /// What the 0x3056 ends with
    /// ([`ReceiveExperience`](packets::agent::ingame::ReceiveExperience)).
    pub cumulated: Option<u32>,
    pub accumulated: Option<(u32, u32)>,
}

/// What a character belongs to until it leaves ([`Registrar::member_class`]).
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Debug)]
pub enum Group {
    Guild,
    Academy,
    Party,
}

/// What a module has said of the use of an item.
#[derive(Clone, Copy)]
pub(crate) enum ItemUse {
    /// One of the item is used up ([`Registrar::item_use`]).
    Up {
        may: fn(&World, u32, u32) -> Result<(), u16>,
        used: fn(&mut World, u32, u32),
    },
    /// The item stays in the bag ([`Registrar::item_stays`]).
    Stays {
        may: fn(&World, u32, Item) -> Result<(), u16>,
        used: fn(&mut World, u32, Item),
    },
    /// One of the item is used up, whichever it is ([`Registrar::item_spent`]).
    Spent {
        may: fn(&World, u32, Item) -> Result<(), u16>,
        used: fn(&mut World, u32, Item),
    },
    /// The item is used on another one or on a COS ([`Registrar::item_on`]).
    On {
        may: fn(&World, u32, u32, u32) -> Result<(), u16>,
        used: fn(&mut World, u32, u32, u32),
    },
    /// The request says more than which item it is ([`Registrar::item_with`]).
    With {
        may: fn(&World, u32, u32, &ItemUseRequest) -> Result<(), u16>,
        used: fn(&mut World, u32, u32, ItemUseRequest),
    },
    /// The item is thrown at somebody ([`Registrar::thrown`]).
    Thrown { at: ThrownAt },
    /// The module says why it cannot be used, and whether it is used up
    /// ([`Registrar::item_tells`]).
    Tells {
        may: fn(&mut World, u32, u32) -> Result<bool, u16>,
        used: fn(&mut World, u32, u32),
    },
}

/// What is left to do for a frame once its handler ran.
pub(crate) struct Outcome {
    /// The one answer a locked request gets.
    pub answer: Option<Packet>,
    /// Why the frame was not acted on.
    pub rejected: Option<Reason>,
}

impl Registrar {
    /// A request the handler answers with any number of frames, or does not act
    /// on for a [`Reason`], which is reported but not told the client.
    pub fn handle<P: C2s + Body>(
        &mut self,
        handler: fn(&mut World, SessionId, P) -> Result<(), Reason>,
        phases: Phases,
    ) {
        self.add(P::OP, None, answering(handler, Gate::of::<P>(phases)));
    }

    /// [`Registrar::handle`] for one sub-kind of a request that several modules
    /// share, as buying is one of 0x7034. A sub-kind nobody handles is reported
    /// like an opcode nobody handles.
    pub fn handle_sub<P: SubKind + Body>(
        &mut self,
        handler: impl Fn(&mut World, SessionId, P) -> Result<(), Reason> + Send + Sync + 'static,
        phases: Phases,
    ) {
        let gate = Gate::of::<P::Whole>(phases);
        self.add(P::Whole::OP, Some(P::KIND), answering(handler, gate));
    }

    /// A request the client expects no answer to.
    pub fn handle_silent<P: C2s + Body>(
        &mut self,
        handler: fn(&mut World, SessionId, P),
        phases: Phases,
    ) {
        let gate = Gate::of::<P>(phases);
        self.add(P::OP, None, move |world, session, body| {
            let request = gate.read(world, session, body);
            let handled = request.map(|request| handler(world, session, request));
            Outcome {
                answer: None,
                rejected: handled.err(),
            }
        });
    }

    /// A request that locks its group in the original client until the answer
    /// arrives: talking to an NPC (0x7046) and leaving a stall (0x70B5)
    /// [V original handler]. The handler returns the answer, so there is
    /// exactly one; when it is not called, the answer is `refusal`.
    pub fn handle_locked<P: C2s + Body, A: S2c + Into<Packet> + 'static>(
        &mut self,
        handler: fn(&mut World, SessionId, P) -> A,
        refusal: fn() -> A,
        phases: Phases,
    ) {
        let gate = Gate::of::<P>(phases);
        self.add(P::OP, None, move |world, session, body| {
            let request = gate.read(world, session, body);
            let (answer, rejected) = match request {
                Ok(request) => (Some(handler(world, session, request).into()), None),
                // Its answer is among what the client was sent.
                Err(Reason::Barred) => (None, Some(Reason::Barred)),
                Err(reason) => (Some(refusal().into()), Some(reason)),
            };
            Outcome { answer, rejected }
        });
    }

    /// What the module has to remember, empty at first. Its handlers and timers
    /// reach it with [`World::state`] and [`World::state_mut`].
    pub fn state<S: Default + Send + 'static>(&mut self) {
        self.states.push(|states, _| {
            states.add(S::default());
            Ok(())
        });
    }

    /// As [`Registrar::state`], for what outlives the process: it is read from
    /// the store when the server starts, and what an action changes of it is
    /// written with the rest of the action ([`crate::persist`]). `steps` make
    /// its tables ([`Migrations`]), which are the module's alone. The database
    /// knows them by `owner`, so that name has to stay.
    pub fn persist<S: Persist + Send + 'static>(
        &mut self,
        owner: &'static str,
        steps: &'static [&'static str],
    ) {
        self.states.push(|states, store| {
            states.add(S::load(store)?);
            Ok(())
        });
        self.changed.push(|states, before, after| {
            states.get_mut::<S>().changed(before, after);
        });
        self.migrations.push(Migrations { owner, steps });
    }

    /// Calls `timer` on every step, at `stage`. No order is promised between
    /// the timers of one stage.
    #[track_caller]
    pub fn timer(&mut self, stage: Stage, timer: fn(&mut World)) {
        self.timers.push((stage, Location::caller(), timer));
    }

    /// A dimension of a character's state that `server/data/msgfilter.tsv` has
    /// rules for: `value` gives the original's number for what the module
    /// keeps. Several modules may give the same dimension, as each occupation
    /// of a character is another module's; one with nothing to say gives a
    /// value that no rule names.
    pub fn dimension(&mut self, name: &'static str, value: fn(&World, u32) -> u8) {
        assert!(self.filter.knows(name), "msgfilter.tsv has no `{name}`");
        self.dimensions.push((name, value));
    }

    /// What the client is told when the state of its character forbids the
    /// request, where `msgfilter_antwort.tsv` leaves it to the `module`.
    pub fn refusal<P: C2s>(&mut self, refusal: fn(&World, u32) -> Packet) {
        self.refusals.insert(P::OP, refusal);
    }

    /// The chat channel `kind` ([`packets::agent::chat::chat_type`]): `hearers`
    /// gives the sessions that hear a line of the character `uid`, its own among
    /// them, or the code its client is told when it may not speak there.
    pub fn channel(
        &mut self,
        kind: u8,
        hearers: fn(&World, uid: u32) -> Result<Vec<SessionId>, u16>,
    ) {
        let other = self.channels.insert(kind, hearers);
        assert!(other.is_none(), "chat channel {kind} has two modules");
    }

    /// Whom one letter can go to at once as the group `kind`
    /// ([`packets::agent::letter::letter_group`]): `receivers` gives those of
    /// the names that the character `uid` may write to there, or the code its
    /// client is told when it may write to nobody.
    pub fn letter_group(
        &mut self,
        kind: u8,
        receivers: fn(&World, uid: u32, names: Vec<String>) -> Result<Vec<String>, u16>,
    ) {
        let other = self.letter_groups.insert(kind, receivers);
        assert!(other.is_none(), "letter group {kind} has two modules");
    }

    /// Calls `look` when the character `uid` comes into the sight of a client, to
    /// fill in what the module knows of it, such as a guild or a stall. The
    /// record (0x3015) has by then what every character has. No order is
    /// promised, so each module fills in fields of its own. A client that sees
    /// the character already hears of a change from the module's packets.
    pub fn look(&mut self, look: fn(&World, uid: u32, &mut SpawnedEntity)) {
        self.looks.push(look);
    }

    /// Calls `look` when the companion `uid` comes into the sight of a client, to fill in
    /// what the module knows of it, as [`Self::look`] does for a character.
    pub fn companion_look(&mut self, look: fn(&World, uid: u32, &mut SpawnedEntity)) {
        self.companion_looks.push(look);
    }

    /// Calls `look` when the monster `uid` comes into the sight of a client, to fill in what
    /// the module knows of it, as [`Self::look`] does for a character.
    pub fn monster_look(&mut self, look: fn(&World, uid: u32, &mut SpawnedEntity)) {
        self.monster_looks.push(look);
    }

    /// Calls `look` when a client is sent the record of an item that somebody
    /// holds, to fill in what the module keeps of it, such as the companion behind
    /// a summoner. The record has by then what every new item of its kind has. No
    /// order is promised, so each module fills in items of its own.
    pub fn item_look(&mut self, look: fn(&World, &Item, &mut InventoryItem)) {
        self.item_looks.push(look);
    }

    /// Adds to the values of characters: `boosts` gives what the module adds to
    /// those of the character `uid`, and is asked whenever one is reckoned with.
    /// The buffs and the states do so.
    pub fn boosts(&mut self, boosts: fn(&World, uid: u32) -> Boosts) {
        self.boosts.push(boosts);
    }

    /// [`Registrar::boosts`] that follow from the character alone, but not from its place, HP
    /// and MP: they are asked for only after it changed. What is worn and the passive skills
    /// do so.
    pub fn lasting_boosts(&mut self, boosts: fn(&Character, &RefData) -> Boosts) {
        self.lasting_boosts.push(boosts);
    }

    /// Puts what the module keeps of a character into the record that its own
    /// client is sent on the way into the world (0x3013), at the login and after
    /// every teleport: `part` gives it for the character, which is not in the
    /// world yet, and `place` names the one field where it goes.
    pub fn record<T: 'static>(
        &mut self,
        place: fn(&mut ParsedCharacterInfo) -> Option<&mut T>,
        part: fn(&World, &Character) -> T,
    ) {
        let put = move |world: &World, character: &Character, record: &mut ParsedCharacterInfo| {
            if let Some(place) = place(record) {
                *place = part(world, character);
            }
        };
        self.records.push(Box::new(put));
    }

    /// Calls `hook` once, when the world has its NPCs and gate buildings and
    /// nobody is in it yet.
    pub fn on_start(&mut self, hook: fn(&mut World)) {
        self.starts.push(hook);
    }

    /// Calls `hook` with the layer of a copy of a world that opens. It has its NPCs, and
    /// nobody is in it yet.
    pub fn on_open(&mut self, hook: fn(&mut World, Layer)) {
        self.opens.push(hook);
    }

    /// Calls `hook` with the layer of a copy of a world that closes. Nobody is in it any
    /// more; its NPCs and what lies on its ground go after the hooks.
    pub fn on_close(&mut self, hook: fn(&mut World, Layer)) {
        self.closes.push(hook);
    }

    /// Calls `hook` with the unique id of a character that comes into the game,
    /// at its login and after every teleport. Its client has loaded the world
    /// (0x3012), was sent its values and what stands around it, and gets what
    /// the hook sends. No order is promised between the hooks.
    pub fn on_enter(&mut self, hook: fn(&mut World, uid: u32)) {
        self.enters.push(hook);
    }

    /// Calls `hook` with the unique id of a character that leaves the world,
    /// while [`World::player`] still has it. There are two ways to leave, and
    /// [`World::session_of`] tells them apart:
    /// - For another place, a teleport: it is the character's session. Its
    ///   client still gets what the hook sends, ahead of the 0x34B5. The
    ///   character comes back under another unique id and keeps its `id`.
    /// - For good, when its session ends by a disconnect, a logout or an
    ///   overflow: it is `None`, and nothing reaches the client any more. What
    ///   the hook changes of the character is stored with it.
    ///
    /// A session can also end while its character is on its way into the game,
    /// so a hook may get a unique id that never was in the game, or one that
    /// left for another place before.
    pub fn on_leave(&mut self, hook: fn(&mut World, uid: u32)) {
        self.leaves.push(hook);
    }

    /// Calls `hook` with the unique id of a character that stays in the world
    /// but has to drop what it is at with others: it dies, or its client asks
    /// to log out.
    pub fn on_interrupt(&mut self, hook: fn(&mut World, uid: u32)) {
        self.interrupts.push(hook);
    }

    /// Calls `hook` with the unique id of a character that stirs: it sets out,
    /// its client asks for an action (0x7074) or moves an item (0x7034), or it
    /// gives or takes a hit. What needs a character to keep still ends there
    /// [F OpenVSRO, e404152d5].
    pub fn on_stir(&mut self, hook: fn(&mut World, uid: u32)) {
        self.stirs.push(hook);
    }

    /// Calls `hook` with the unique id of a character that strikes or casts, or sends its pet
    /// to [F OpenVSRO, e404152d5].
    pub fn on_deed(&mut self, hook: fn(&mut World, uid: u32)) {
        self.deeds.push(hook);
    }

    /// Calls `hook` with the unique id of a character whose client asks to talk to an NPC.
    pub fn on_talk(&mut self, hook: fn(&mut World, uid: u32)) {
        self.talks.push(hook);
    }

    /// Calls `hook` with the unique id of a monster that came up. Who sees it was
    /// shown it.
    pub fn on_appear(&mut self, hook: fn(&mut World, monster: u32)) {
        self.appears.push(hook);
    }

    /// Calls `hook` with the unique ids of a character and of the monster its
    /// attack hurt but did not kill, and the damage. Who sees them was told of
    /// the hits.
    pub fn on_hurt(&mut self, hook: fn(&mut World, by: u32, monster: u32, damage: u32)) {
        self.hurts.push(hook);
    }

    /// Calls `hook` with the unique ids of a character and of whom it healed,
    /// maybe itself, by a skill that monsters mind, and the HP it gave.
    pub fn on_heal(&mut self, hook: fn(&mut World, by: u32, healed: u32, hp: u32)) {
        self.heals.push(hook);
    }

    /// Calls `hook` with the unique ids of a character and of a monster that a skill lets feel
    /// less threatened by it, and by how much. The monster may fight nobody, or others.
    pub fn on_calm(&mut self, hook: fn(&mut World, by: u32, monster: u32, less: u32)) {
        self.calms.push(hook);
    }

    /// Calls `hook` with the unique ids of a character and of the monster that
    /// its last hit killed. The monster is still in the world, with whom it was
    /// hurt by, and who sees it was told that it died. No order is promised
    /// between the hooks.
    pub fn on_kill(&mut self, hook: fn(&mut World, killer: u32, monster: u32)) {
        self.kills.push(hook);
    }

    /// Calls `hook` when a blow killed a character. The admin's `kill` is no blow. The dead
    /// is still in the world, and who sees it was told that it died. No order is promised
    /// between the hooks.
    pub fn on_death(&mut self, hook: fn(&mut World, Death)) {
        self.deaths.push(hook);
    }

    /// Calls `hook` with the unique ids of two characters when an attack of the one took HP
    /// off the other, and with how many. The companion of either counts for it. Who died of it
    /// is dead by then, and [`Registrar::on_death`] was called.
    pub fn on_strike(&mut self, hook: fn(&mut World, by: u32, uid: u32, damage: u32)) {
        self.strikes.push(hook);
    }

    /// Calls `hook` with the unique id of a character whose companion a blow killed, the
    /// mount under it too, and that of the monster or the character that struck it, as
    /// [`Self::on_death`] does.
    pub fn on_companion_death(&mut self, hook: fn(&mut World, owner: u32, by: u32)) {
        self.companion_deaths.push(hook);
    }

    /// Calls `hook` with the unique id of a monster that goes alive: one that a character
    /// caught for a quest, or that came for a quest and whose time is up. It is there still:
    /// who breeds the monsters takes it away.
    pub fn on_dismiss(&mut self, hook: fn(&mut World, monster: u32)) {
        self.dismissals.push(hook);
    }

    /// Calls `hook` with the unique id of a character and the model of what a quest had it
    /// catch when it loses that by a death. It is gone by then. None is called when its owner
    /// leaves the place, or when the quest itself takes it.
    pub fn on_captive_lost(&mut self, hook: fn(&mut World, uid: u32, model: u32, CaptiveLost)) {
        self.captive_losses.push(hook);
    }

    /// Calls `hook` with the unique id of a character that entered the last talisman of a theme
    /// in its collection book, and the number of the theme.
    pub fn on_collected(&mut self, hook: fn(&mut World, uid: u32, theme: u32)) {
        self.collected.push(hook);
    }

    /// Calls `hook` with the unique id of a character and the id of the skill that a
    /// potion took from it, or a level of it. The character knows it no more by then.
    pub fn on_unlearn(&mut self, hook: fn(&mut World, uid: u32, skill: u32)) {
        self.unlearns.push(hook);
    }

    /// Calls `hook` with the unique id of a character that earned skill points
    /// with its SP-EXP, and how many. It has them, and its client was told. Those
    /// a quest gives as they are do not count.
    pub fn on_earn(&mut self, hook: fn(&mut World, uid: u32, points: u32)) {
        self.earns.push(hook);
    }

    /// Calls `hook` with the unique id of a character that has another level: it rose, or its
    /// death cost it one. Its client was told.
    pub fn on_level(&mut self, hook: fn(&mut World, uid: u32)) {
        self.levels.push(hook);
    }

    /// Calls `hook` with the unique id of a character that rose above the highest level it
    /// had, and that level. It has what the new one gives, and its client was told.
    pub fn on_rise(&mut self, hook: fn(&mut World, uid: u32, from: u8)) {
        self.rises.push(hook);
    }

    /// Calls `hook` with the unique id of a character that put the suit of a job on, or took
    /// it off. Who sees it was told.
    pub fn on_suit(&mut self, hook: fn(&mut World, uid: u32)) {
        self.suits.push(hook);
    }

    /// Calls `hook` with the unique id of a character that is about to come into a match in a
    /// team that was drawn for it. That takes the place of the party it is in.
    pub fn on_draft(&mut self, hook: fn(&mut World, uid: u32)) {
        self.drafts.push(hook);
    }

    /// Calls `hook` with the unique id of a character that took a quest which gives points for
    /// a shrine, or has it no more. Its client was told.
    pub fn on_shrine_quest(&mut self, hook: fn(&mut World, uid: u32)) {
        self.shrine_quests.push(hook);
    }

    /// Calls `hook` with the unique id of a character that a quest gives `points` for a
    /// `shrine`.
    pub fn on_shrine_points(
        &mut self,
        hook: fn(&mut World, uid: u32, shrine: Shrine, points: u32),
    ) {
        self.shrine_points.push(hook);
    }

    /// Calls `hook` with the unique id of a character whose berserk a quest gives a `level`.
    pub fn on_berserk_level(&mut self, hook: fn(&mut World, uid: u32, level: u8)) {
        self.berserk_levels.push(hook);
    }

    /// Calls `hook` with the unique id of a character that stood up where it died, and the
    /// EXP it gets back of what the death took, which may be none. Who sees it was told that
    /// it lives.
    pub fn on_regain(&mut self, hook: fn(&mut World, uid: u32, exp: u32)) {
        self.regains.push(hook);
    }

    /// Calls `hook` with the unique id of a character that sells trade goods, what it is `paid`
    /// for them, and how much more than they cost they bring, 0 for less. What its party adds
    /// to that counts too. The gold is paid by then, and the goods still lie where they were.
    pub fn on_trade(&mut self, hook: fn(&mut World, uid: u32, paid: u64, profit: u64)) {
        self.trades.push(hook);
    }

    /// Calls `hook` with the unique ids of a character and of the NPC that it selects, after it
    /// was told what that offers.
    pub fn on_select(&mut self, hook: fn(&mut World, uid: u32, npc: u32)) {
        self.selects.push(hook);
    }

    /// Calls `hook` with the unique ids of a character whose talk with an NPC ends, or whose
    /// time at a menu of it, and of the NPC. It is still at it by then.
    pub fn on_talk_end(&mut self, hook: fn(&mut World, uid: u32, npc: u32)) {
        self.talk_ends.push(hook);
    }

    /// Calls `hook` with the unique id of a character that walked into a zone,
    /// and the name the zone has in the ground's files: a gate, or a place in a
    /// fortress. It is there by then, and may still be on its way. Who is put
    /// into a zone does not count.
    pub fn on_zone(&mut self, hook: fn(&mut World, uid: u32, zone: &str)) {
        self.zones.push(hook);
    }

    /// Calls `hook` with the unique id of a character whose client was just shown an NPC, as
    /// it came into the game or near to one.
    pub fn on_npcs(&mut self, hook: fn(&mut World, uid: u32)) {
        self.npcs.push(hook);
    }

    /// What falls from a monster besides its loot: `drops` gives it for the
    /// `monster` that the last hit of the character `killer` killed, each item
    /// with the unique id of the character it is kept for. The quests do so;
    /// events are to.
    pub fn drops(&mut self, drops: fn(&mut World, killer: u32, monster: u32) -> Vec<(u32, Item)>) {
        self.drops.push(drops);
    }

    /// Who may pick up an item that is for a quest or an event (TypeIDs 3, 3, 9):
    /// `wants` says whether the character `uid` needs one more of the item
    /// `ref_id`. Of several modules one is enough, and without any nobody may.
    pub fn wants(&mut self, wants: fn(&World, uid: u32, ref_id: u32) -> bool) {
        self.wants.push(wants);
    }

    /// Whether the character `uid` still has the quest with the code name `quest` to do: `to_do`
    /// says so of a quest that its module gives and the character did not finish. Of several
    /// modules one is enough. A quest that none gives holds nobody up. The traders of the special
    /// goods ask for it.
    pub fn quest_to_do(&mut self, to_do: fn(&World, uid: u32, quest: &str) -> bool) {
        self.quests_to_do.push(to_do);
    }

    /// Whether the character `uid` has a quest that gives points for a shrine
    /// ([`Quest::shrine_points`](crate::quests::Quest::shrine_points)), done or not: `has` says
    /// so. Of several modules one is enough. The war of the jobs asks for it.
    pub fn shrine_quest(&mut self, has: fn(&World, uid: u32) -> bool) {
        self.has_shrine_quest.push(has);
    }

    /// Calls `hook` when the character `uid` has `more` of the item `ref_id` in
    /// its bag, or fewer where `more` is negative: it picked it up, bought or sold
    /// it, put it on or took it off, or moved it into its storage or out of it. Its
    /// client is told of the item after that. What another character gets or gives,
    /// and what is thrown away or used, calls no hook yet: none of it can be what
    /// a quest counts (TypeIDs 3, 3, 9).
    pub fn on_items(&mut self, hook: fn(&mut World, uid: u32, ref_id: u32, more: i32)) {
        self.items.push(hook);
    }

    /// What there is to talk about with an NPC: `topics` gives what the module has
    /// for the character `uid` at the NPC `npc`, by their unique ids. The NPC lists
    /// the topics of all modules in one menu, and offers to talk only if there is
    /// one. In the original its quests and its events share that menu
    /// [F OpenVSRO, e404152d5].
    pub fn topics(&mut self, topics: fn(&World, uid: u32, npc: u32) -> Vec<Entry>) {
        self.topics.push(topics);
    }

    /// What the character `uid` hears of the NPC `npc` as it selects it, by their unique ids:
    /// the bytes `greeting` gives stand behind what the NPC offers (0xB045), and in front of what
    /// a gate building offers [F OpenVSRO, e404152d5].
    pub fn greeting(&mut self, greeting: fn(&World, uid: u32, npc: u32) -> Vec<u8>) {
        self.greetings.push(greeting);
    }

    /// What the NPC `npc` has of Capture the Flag for the character `uid`, by their unique ids.
    /// It stands behind what the NPC offers too (0xB045) [F OpenVSRO, e404152d5].
    pub fn flag_war(&mut self, offer: fn(&World, uid: u32, npc: u32) -> Option<FlagWarOffer>) {
        let other = self.flag_war.replace(offer);
        assert!(other.is_none(), "two modules have Capture the Flag");
    }

    /// Who hunts as one: `hunters` gives the unique ids of the characters in the
    /// game that hunt together with the character `uid`, itself among them, or
    /// `None` where it hunts alone. One module says so.
    pub fn hunters(&mut self, hunters: fn(&World, uid: u32) -> Option<Vec<u32>>) {
        let other = self.hunters.replace(hunters);
        assert!(other.is_none(), "two modules say who hunts together");
    }

    /// Who is in one party: `comrades` gives the unique ids of the characters in
    /// the game that are in that of the character `uid`, itself among them, or
    /// `None` where it is in none. One module says so.
    pub fn comrades(&mut self, comrades: fn(&World, uid: u32) -> Option<Vec<u32>>) {
        let other = self.comrades.replace(comrades);
        assert!(other.is_none(), "two modules say who is in a party");
    }

    /// Who may hurt whom in a strife of one kind: `foes` says whether the characters `a` and `b`
    /// are enemies in it, in either order, and gives `None` where they do not share it. Asked of
    /// a character and itself it says by that whether it is in one at all. `cause` is what one
    /// dies of there by the other ([`CharacterDied`]). Of all that two share only the strongest
    /// counts, as [`STRIFES`] has them.
    pub fn foes(&mut self, cause: u8, foes: fn(&World, a: u32, b: u32) -> Option<bool>) {
        let rank = |cause| STRIFES.iter().position(|strife| *strife == cause);
        assert!(rank(cause).is_some(), "nobody dies of {cause} by a foe");
        self.foes.push((cause, foes));
        self.foes.sort_by_key(|(cause, _)| rank(*cause));
    }

    /// How far one may go with who is no foe ([`Registrar::foes`]): `assault` says it for the
    /// character `by` and the character `target`. One module says so, and without it nobody
    /// is attacked but a foe.
    pub(crate) fn assault(&mut self, assault: fn(&World, by: u32, target: u32) -> Assault) {
        let other = self.assault.replace(assault);
        assert!(other.is_none(), "two modules say who may be attacked");
    }

    /// Who is a murderer: `guilt` says what the character `uid` has done. One module says so.
    pub fn guilt(&mut self, guilt: fn(&World, uid: u32) -> Guilt) {
        let other = self.guilt.replace(guilt);
        assert!(other.is_none(), "two modules say who is a murderer");
    }

    /// Who must walk: `must_walk` says whether no gate building, return scroll or call takes the
    /// character `uid` away now. One module says so.
    pub fn must_walk(&mut self, must_walk: fn(&World, uid: u32) -> bool) {
        let other = self.must_walk.replace(must_walk);
        assert!(other.is_none(), "two modules say who must walk");
    }

    /// The collection books: `has` says whether the character with the id `character` in the
    /// store entered every talisman of the theme with the number `theme`. One module says so.
    pub fn collections(&mut self, has: fn(&World, character: u32, theme: u32) -> bool) {
        let other = self.collections.replace(has);
        assert!(other.is_none(), "two modules have the collection books");
    }

    /// Who goes about as somebody else: `goes_as` says as whom the character `uid` does, if it
    /// does, and with `unmask` it goes about as itself again. Whom it fights and what it earns
    /// stay those of the character it is. One module says so.
    pub fn disguise(
        &mut self,
        goes_as: fn(&World, uid: u32) -> Option<Disguise>,
        unmask: fn(&mut World, uid: u32),
    ) {
        let other = self.disguises.replace(Disguises { goes_as, unmask });
        assert!(other.is_none(), "two modules say who is in disguise");
    }

    /// Who goes nowhere: `rooted` says whether something holds `uid` where it stands, a
    /// character on foot, a mount, a companion or a monster. One module says so.
    pub fn roots(&mut self, rooted: fn(&World, uid: u32) -> bool) {
        let other = self.rooted.replace(rooted);
        assert!(other.is_none(), "two modules say who goes nowhere");
    }

    /// `barred` says why the character `by` may not attack the character `target` now, a foe
    /// or not, if it may not: the code its attack is refused with.
    pub fn bars_attack(&mut self, barred: fn(&World, by: u32, target: u32) -> Option<u16>) {
        self.attack_bars.push(barred);
    }

    /// `barred` says why the character `uid` may not log out now, if it may not: the
    /// code its request is refused with.
    pub fn bars_logout(&mut self, barred: fn(&World, uid: u32) -> Option<u16>) {
        self.logout_bars.push(barred);
    }

    /// `hook` hears that the client of the character `uid`, in the game, is gone. The
    /// character stays until that module closes its session. One module does so.
    pub fn on_hang_up(&mut self, hook: fn(&mut World, uid: u32)) {
        let other = self.hang_up.replace(hook);
        assert!(other.is_none(), "two modules keep who has no client");
    }

    /// `barred` says why the character `uid` may not put the suit of its job on or take it off
    /// now, if it may not: the code its request is refused with.
    pub fn bars_suit(&mut self, barred: fn(&World, uid: u32) -> Option<u16>) {
        self.suit_bars.push(barred);
    }

    /// `barred` says why no teleporter may send the character `uid` to the teleport point
    /// `to`, if none may: the code its request is refused with.
    pub fn bars_gate(&mut self, barred: fn(&World, uid: u32, to: &TeleportInfo) -> Option<u16>) {
        self.gate_bars.push(barred);
    }

    /// `barred` says whether something that the character `uid` is at keeps it from coming into
    /// a match. It is told that it is busy.
    pub fn bars_match(&mut self, barred: fn(&World, uid: u32) -> bool) {
        self.match_bars.push(barred);
    }

    /// `passage` says where the gate `gate`, a gate building that the module put up with
    /// [`World::add_gate`], leads the character `uid`, or `None` if the gate is not its own. The
    /// gate offers that to the client, which asks for one of the ways by its place in the list
    /// [F OpenVSRO, e404152d5]. Of several modules the first that knows the gate answers.
    pub fn passage(&mut self, passage: fn(&World, uid: u32, gate: u32) -> Option<Passage>) {
        self.passages.push(passage);
    }

    /// `barred` says why and until when an account may not log in, if it may not: what its
    /// client is told in place of the way to the game.
    pub fn bars_login(&mut self, barred: fn(&World, AccountId) -> Option<BanInfo>) {
        self.login_bars.push(barred);
    }

    /// `barred` says whether the character `uid` is kept from the request `P`, one sub-kind of a
    /// shared opcode or a whole one: it gives what its client is sent then, with the answer where
    /// that waits for one. It is asked in the game, right before the handler. Of several modules
    /// the first that bars a request answers it.
    pub fn bars_request<P: Body>(
        &mut self,
        barred: fn(&World, uid: u32, request: &P) -> Option<Vec<Packet>>,
    ) {
        let bars = self.request_bars.entry(TypeId::of::<P>());
        let bars = bars.or_insert_with(|| Box::new(Vec::<RequestBar<P>>::new()));
        let bars: Option<&mut Vec<RequestBar<P>>> = bars.downcast_mut();
        bars.expect("kept by its request").push(barred);
    }

    /// `silenced` says whether nobody is to read what the character `uid` writes: it gives what
    /// its client is told then. For the words that a request brings along and that are no reason
    /// to refuse it, such as the title of a stall.
    pub fn silences(&mut self, silenced: fn(&World, uid: u32) -> Option<Packet>) {
        self.silences.push(silenced);
    }

    /// The operator can have `festival` held, at once or on its days
    /// (`server/src/features/festival/`).
    pub fn festival(&mut self, festival: Festival) {
        let name = festival.name;
        let other = self.festivals.iter().any(|other| other.name == name);
        assert!(!other, "two festivals are called {name}");
        self.festivals.push(festival);
    }

    /// `guest` comes up in place of every other champion. Any hit takes one HP off it, and it has
    /// no loot but what [`Self::drops`] gives [F OpenVSRO, e404152d5].
    pub fn guest(&mut self, guest: Guest) {
        self.guests.push(guest);
    }

    pub(crate) fn guests(&self) -> &[Guest] {
        &self.guests
    }

    pub(crate) fn festivals(&self) -> &[Festival] {
        &self.festivals
    }

    /// Who shares what it picks up: `sharers` gives the unique ids of the
    /// characters in the game that share it with the character `uid`, itself
    /// among them and first who has the first turn, or `None` where it keeps it.
    /// One module says so.
    pub fn sharers(&mut self, sharers: fn(&World, uid: u32) -> Option<Vec<u32>>) {
        let other = self.sharers.replace(sharers);
        assert!(other.is_none(), "two modules say who shares");
    }

    /// What companions carry: `stow` puts an item into the bag of the companion with
    /// the unique id and gives it back as it lies there then, or the code of the
    /// refusal. The item has its serial number by then ([`World::number`]). One module
    /// says so.
    pub fn companion_bag(&mut self, stow: fn(&mut World, u32, Item) -> Result<Item, u16>) {
        let other = self.companion_bag.replace(stow);
        assert!(other.is_none(), "two modules say what a companion carries");
    }

    /// The bag of the transport pet of the character with the unique id, `None` while
    /// it has none in the game: `of` shows it, and `of_mut` gives what lies in it, to
    /// change it. One module says so.
    pub fn cargo(&mut self, of: CargoOf, of_mut: CargoMut) {
        let other = self.cargo.replace((of, of_mut));
        assert!(
            other.is_none(),
            "two modules say what a transport pet carries"
        );
    }

    /// Who gains by a monster's death: `gainers` gives the unique ids of the
    /// characters that gain for the damage of the character `uid`, the killer
    /// standing at the position, and each one's factor on what the damage gives
    /// alone; or `None` where only `uid` gains, by 1. One module says so.
    pub fn gainers(
        &mut self,
        gainers: fn(&World, uid: u32, killer: Position) -> Option<Vec<(u32, f32)>>,
    ) {
        let other = self.gainers.replace(gainers);
        assert!(other.is_none(), "two modules say who gains");
    }

    /// Adds to what a kill gives: `bonus` says how much more the character `uid` gains,
    /// whose group took `part` of the monster's HP, and is asked before it gains. What
    /// several modules add is added up.
    pub fn kill_bonus(&mut self, bonus: fn(&mut World, uid: u32, part: f32) -> KillBonus) {
        self.kill_bonuses.push(bonus);
    }

    /// How far an account may go as a game master: `level` gives 0 for a
    /// player's and 1 to 6 for a game master's. One module says so.
    pub fn gm_level(&mut self, level: fn(&World, AccountId) -> u8) {
        let other = self.gm_level.replace(level);
        assert!(other.is_none(), "two modules give the GM levels");
    }

    /// The guilds, for the modules that are not theirs: `of` gives the number of the guild that
    /// a character, given by its id in the store, is in, and `known` what others know of the
    /// guild with a number, or `None` if it is no more. `set_post` gives the member with a
    /// character id a post in the war for a fortress, or 0, and tells the guild. `spend` takes
    /// points of the guild that the character `uid` spends, tells the guild and notes it in its
    /// history, and `spent` gives that history. One module says so.
    pub fn guilds(
        &mut self,
        of: GuildOf,
        known: KnownGuildOf,
        set_post: SetPost,
        spend: SpendPoints,
        spent: SpentPoints,
    ) {
        let other = self.guilds.replace((of, known, set_post, spend, spent));
        assert!(other.is_none(), "two modules have the guilds");
    }

    /// The structures of the fortresses, for whoever strikes one: `barred` says why the character
    /// may not attack the structure, if it may not, and `struck` is called when a hit of the
    /// character has taken HP of it, with how many, or has killed a guard. Both get the unique id
    /// of the character, then that of the structure. One module says so.
    pub fn structures(&mut self, barred: StructureBar, struck: StructureStruck) {
        let other = self.structures.replace((barred, struck));
        assert!(other.is_none(), "two modules have the structures");
    }

    /// The war for the fortresses, for the modules that do not have it: `in_war` says whether the
    /// character `uid` is in a fortress while there is war, `comes_back` where it comes back to
    /// from its death there, and `part` which part a guild has in it, if any. One module says so.
    pub fn fortress_war(&mut self, in_war: InWar, comes_back: WarReturn, part: WarPartOf) {
        let other = self.fortress_war.replace((in_war, comes_back, part));
        assert!(other.is_none(), "two modules have the war");
    }

    /// The matches of the arenas, for the modules that do not have them: `in_match` says of a
    /// character or a monster whether the match that it is in goes on, and `None` if it is in
    /// none. `raises` has the match bring back the dead character `uid`, whose client asks to get
    /// up, and says whether it does. One module says so.
    pub(crate) fn matches(&mut self, in_match: InMatch, raises: Raises) {
        let other = self.matches.replace((in_match, raises));
        assert!(other.is_none(), "two modules have the matches");
    }

    /// What the fortresses have to say to the NPCs in them and in their towns. `percent` says what
    /// a fortress puts on top of the prices for the guild with this number, or for who has none,
    /// `income` is called with the gold that came in, and `serves` says whether an NPC with this
    /// option ([`crate::placed::options`]) does anything for the character with this unique id
    /// where that stands. One module says so.
    pub fn fortress_npcs(&mut self, percent: TaxPercent, income: TaxIncome, serves: Serves) {
        let other = self.fortress_npcs.replace((percent, income, serves));
        assert!(other.is_none(), "two modules have the NPCs");
    }

    /// What a quest has a character catch, and what it leads then. All of them get the unique id of
    /// the character. `catch` has it throw something at what it has selected, to catch a monster
    /// of the first model, which becomes a companion of the second. `leads` says whether it leads
    /// a captive of the model, and `part_with` lets that go. `lead` gives it one that it did not
    /// catch. One module says so.
    pub fn captives(&mut self, catch: CatchIt, leads: LeadsOne, part_with: PartWith, lead: LeadIt) {
        let other = self.captives.replace((catch, leads, part_with, lead));
        assert!(other.is_none(), "two modules have the captives");
    }

    /// The use of the items with the TypeIDs `kind` (0x704C): `may` says whether
    /// the character `uid` can use the item `ref_id` now, or the code its client
    /// is told while it keeps the item. `used` is called when it has one less
    /// and everyone who has to know was told.
    pub fn item_use(
        &mut self,
        kind: (u32, u32, u32, u32),
        may: fn(&World, uid: u32, ref_id: u32) -> Result<(), u16>,
        used: fn(&mut World, uid: u32, ref_id: u32),
    ) {
        self.add_item_use(kind, ItemUse::Up { may, used });
    }

    /// As [`Registrar::item_use`], for an item that is not used up, such as what
    /// calls a companion: `may` and `used` are told which one it is, for each of
    /// them may stand for something else.
    pub fn item_stays(
        &mut self,
        kind: (u32, u32, u32, u32),
        may: fn(&World, uid: u32, item: Item) -> Result<(), u16>,
        used: fn(&mut World, uid: u32, item: Item),
    ) {
        self.add_item_use(kind, ItemUse::Stays { may, used });
    }

    /// As [`Registrar::item_stays`], for an item that is used up, such as the essence of a
    /// monster.
    pub fn item_spent(
        &mut self,
        kind: (u32, u32, u32, u32),
        may: fn(&World, uid: u32, item: Item) -> Result<(), u16>,
        used: fn(&mut World, uid: u32, item: Item),
    ) {
        self.add_item_use(kind, ItemUse::Spent { may, used });
    }

    /// As [`Registrar::item_use`], for an item that is used on another one, such as what
    /// makes the rent of a pet longer, or on a COS: `may` and `used` are told the slot or
    /// the unique id that the client names, whatever is there.
    pub fn item_on(
        &mut self,
        kind: (u32, u32, u32, u32),
        may: fn(&World, uid: u32, ref_id: u32, on: u32) -> Result<(), u16>,
        used: fn(&mut World, uid: u32, ref_id: u32, on: u32),
    ) {
        self.add_item_use(kind, ItemUse::On { may, used });
    }

    /// As [`Registrar::item_use`], for an item whose request brings what the player chose or
    /// wrote, such as the words for all players: `may` and `used` are given the request too.
    pub fn item_with(
        &mut self,
        kind: (u32, u32, u32, u32),
        may: fn(&World, uid: u32, ref_id: u32, request: &ItemUseRequest) -> Result<(), u16>,
        used: fn(&mut World, uid: u32, ref_id: u32, request: ItemUseRequest),
    ) {
        self.add_item_use(kind, ItemUse::With { may, used });
    }

    /// The use of the item `ref_id`, whatever else has its TypeIDs: it is thrown at another
    /// character, whose client shows what comes of it (0x305C). `at` gives the unique id of that
    /// one, or the code that the client of the character `uid` is told while it keeps the item.
    pub fn thrown(&mut self, ref_id: u32, at: fn(&World, uid: u32) -> Result<u32, u16>) {
        let other = self.thrown.insert(ref_id, at);
        assert!(other.is_none(), "two modules throw the item {ref_id}");
    }

    /// As [`Registrar::item_use`], for an item whose module tells the player in its own words
    /// why it cannot be used now, such as the tool of a quest. `may` says whether one of it
    /// is used up, too.
    pub fn item_tells(
        &mut self,
        kind: (u32, u32, u32, u32),
        may: fn(&mut World, uid: u32, ref_id: u32) -> Result<bool, u16>,
        used: fn(&mut World, uid: u32, ref_id: u32),
    ) {
        self.add_item_use(kind, ItemUse::Tells { may, used });
    }

    /// As [`Registrar::item_tells`], for the items whose skill lays a snare
    /// ([`RefData::snare`](crate::refdata::RefData::snare)). It goes before their TypeIDs, which
    /// they share with scrolls. One module has them.
    pub fn snares(
        &mut self,
        may: fn(&mut World, uid: u32, ref_id: u32) -> Result<bool, u16>,
        used: fn(&mut World, uid: u32, ref_id: u32),
    ) {
        let other = self.snares.replace(ItemUse::Tells { may, used });
        assert!(other.is_none(), "two modules lay snares");
    }

    /// Whom a monster fights: `foe` gives the unique id of that one, if the monster with this
    /// one fights. One module says so.
    pub fn foe_of(&mut self, foe: fn(&World, monster: u32) -> Option<u32>) {
        let other = self.foe_of.replace(foe);
        assert!(other.is_none(), "two modules say whom a monster fights");
    }

    fn add_item_use(&mut self, kind: (u32, u32, u32, u32), item_use: ItemUse) {
        let other = self.item_uses.insert(kind, item_use);
        assert!(other.is_none(), "two modules use the items {kind:?}");
    }

    /// What goes into the worn slot `slot` and out of it is the module's: `change`
    /// is given every such move of the character `uid` (0x7034 op 0) and refuses it
    /// with a code, or has it in hand from then on. The client waits until the
    /// module ends the move with `inventory::api::finish_move`.
    pub fn worn_slot(
        &mut self,
        slot: u8,
        change: fn(&mut World, uid: u32, request: InventoryMoveRequest) -> Result<(), u16>,
    ) {
        let other = self.worn_slots.insert(slot, change);
        assert!(other.is_none(), "two modules have the worn slot {slot}");
    }

    /// Says what a character, given by its id in the store, is in `group`: 0 nothing, 1 one
    /// of its members, 2 who leads it. The lobby's list has it for the client (0xB007), and
    /// the lobby deletes nobody who is in a guild or an academy.
    pub fn member_class(&mut self, group: Group, class: fn(&World, character: u32) -> u8) {
        let other = self.member_classes.insert(group, class);
        assert!(other.is_none(), "two modules have the group {group:?}");
    }

    /// How many mercenaries the character `uid` may call with a scroll: `allowed` gives the
    /// number that its guild lets it call at once, or the code its client is told while it keeps
    /// the scroll. What they are good at is `abilities`, bits of
    /// [`packets::agent::guild_mercenary`]. One module says so.
    pub fn mercenaries(&mut self, allowed: Mercenaries, abilities: Abilities) {
        let other = self.mercenaries.replace((allowed, abilities));
        assert!(other.is_none(), "two modules say who may call mercenaries");
    }

    /// Gives characters the buffs of `skills` as long as they earn them: `earned` says which of
    /// them the character `uid` earns now. One module gives a buff.
    pub fn earned_buffs(
        &mut self,
        skills: &'static [u32],
        earned: fn(&World, uid: u32) -> &'static [u32],
    ) {
        for (given, _) in &self.earned_buffs {
            let twice = skills.iter().find(|skill| given.contains(skill));
            assert!(twice.is_none(), "two modules give the buff {twice:?}");
        }
        self.earned_buffs.push((skills, earned));
    }

    /// Puts buffs on characters that no teleport and no logout ends: `has` says whether the buff
    /// of a skill is on the character `uid`, `may` whether those that are leave one its place, or
    /// the code that the client is told. `put` puts it on, and its skill cools down from then on.
    /// One module does so.
    pub fn lasting_buffs(
        &mut self,
        has: fn(&World, uid: u32, skill: u32) -> bool,
        may: fn(&World, uid: u32, &Buff) -> Result<(), u16>,
        put: fn(&mut World, uid: u32, &Buff),
    ) {
        let other = self.lasting_buffs.replace((has, may, put));
        assert!(other.is_none(), "two modules put on buffs that last");
    }

    /// Keeps the `currency` that some goods cost besides gold, such as points: `may` says
    /// whether the character `uid` can pay `cost` of it now, or the code its client is told.
    /// `pay` is called when the gold is paid and the goods are in the bag: it takes `cost` and
    /// tells everyone who has to know. One module has a currency.
    pub fn purse(
        &mut self,
        currency: ShopCurrency,
        may: fn(&World, uid: u32, cost: u64) -> Result<(), u16>,
        pay: fn(&mut World, uid: u32, cost: u64),
    ) {
        let other = self.purses.insert(currency, (may, pay));
        assert!(other.is_none(), "two modules have the {currency:?}");
    }

    /// Calls `hook` with a character that is gone for good after this action.
    /// Its account is not connected. The rows that a module keeps of it have to
    /// go now: with one that is left, the store refuses the change set.
    pub fn on_erase(&mut self, hook: fn(&mut World, &Character)) {
        self.erases.push(hook);
    }

    fn add(
        &mut self,
        opcode: u16,
        kind: Option<u8>,
        run: impl Fn(&mut World, SessionId, &[u8]) -> Outcome + Send + Sync + 'static,
    ) {
        let clash = |(op, other): &(u16, Option<u8>)| {
            *op == opcode && (kind.is_none() || other.is_none() || *other == kind)
        };
        assert!(
            !self.handlers.keys().any(clash),
            "{opcode:#06X} has two handlers (sub-kind {kind:?})"
        );
        self.handlers.insert((opcode, kind), Box::new(run));
    }

    /// The state of every module, as a new world on `store` starts with it.
    pub(crate) fn states(&self, store: &dyn Store) -> Result<States, String> {
        let mut states = States::default();
        for load in &self.states {
            load(&mut states, store)?;
        }
        Ok(states)
    }

    /// Adds the rows of what the action that ends here touched of the modules'
    /// states, as they were before it and as they are now.
    pub(crate) fn changed(&self, states: &mut States, (before, after): (&mut Rows, &mut Rows)) {
        for changed in &self.changed {
            changed(states, before, after);
        }
    }

    pub(crate) fn migrations(self) -> Vec<Migrations> {
        self.migrations
    }

    /// Acts on one frame of `session`.
    pub(crate) fn run(
        &self,
        world: &mut World,
        session: SessionId,
        opcode: u16,
        body: &[u8],
    ) -> Outcome {
        let mut outcome = self.handle_frame(world, session, opcode, body);
        if outcome.rejected == Some(Reason::Forbidden) {
            let told = match self.filter.answer(opcode) {
                Some(Answer::Packet(packet)) => Some(Packet::clone(packet)),
                Some(Answer::Module) => world.uid(session).ok().and_then(|uid| {
                    let refusal = self.refusals.get(&opcode)?;
                    Some(refusal(world, uid))
                }),
                Some(Answer::Pass) | None => None,
            };
            outcome.answer = told.or(outcome.answer);
        }
        outcome
    }

    fn handle_frame(
        &self,
        world: &mut World,
        session: SessionId,
        opcode: u16,
        body: &[u8],
    ) -> Outcome {
        if let Some(run) = self.handlers.get(&(opcode, None)) {
            return run(world, session, body);
        }
        if let Some((kind, rest)) = body.split_first() {
            if let Some(run) = self.handlers.get(&(opcode, Some(*kind))) {
                return run(world, session, rest);
            }
        }
        // Read all the same: the report tells what the server does not handle
        // from what it does not know.
        let read = decode_exact(opcode, body);
        Outcome {
            answer: None,
            rejected: Some(read.map_or_else(reason_of, |_| Reason::NotHandled)),
        }
    }
}

/// What the world asks of the modules and tells them. A new hook needs its field,
/// its method of the registrar and its function here, and no other file.
impl World {
    /// Tells the modules that the world has its NPCs and gate buildings
    /// ([`Registrar::on_start`]).
    pub(crate) fn started(&mut self) {
        for hook in &self.registrar().starts {
            hook(self);
        }
    }

    /// Tells the modules that the copy `layer` opens ([`Registrar::on_open`]).
    pub(crate) fn opened(&mut self, layer: Layer) {
        for hook in &self.registrar().opens {
            hook(self, layer);
        }
    }

    /// Tells the modules that the copy `layer` closes ([`Registrar::on_close`]).
    pub(crate) fn closed(&mut self, layer: Layer) {
        for hook in &self.registrar().closes {
            hook(self, layer);
        }
    }

    /// Tells the modules that the character `uid` has come into the game
    /// ([`Registrar::on_enter`]).
    pub(crate) fn entered(&mut self, uid: u32) {
        for hook in &self.registrar().enters {
            hook(self, uid);
        }
    }

    /// Tells the modules that the character `uid` leaves the world, before it
    /// does ([`Registrar::on_leave`]).
    pub(crate) fn leave(&mut self, uid: u32) {
        for hook in &self.registrar().leaves {
            hook(self, uid);
        }
    }

    /// Tells the module that keeps characters without a client, if there is one, that `uid`
    /// is one now ([`Registrar::on_hang_up`]). Whether there is one.
    pub(crate) fn keep(&mut self, uid: u32) -> bool {
        let hook = self.registrar().hang_up;
        if let Some(hook) = hook {
            hook(self, uid);
        }
        hook.is_some()
    }

    /// Tells the modules that the character `uid` has to drop what it is at
    /// ([`Registrar::on_interrupt`]).
    pub(crate) fn interrupt(&mut self, uid: u32) {
        for hook in &self.registrar().interrupts {
            hook(self, uid);
        }
    }

    /// Tells the modules that the character `uid` stirs
    /// ([`Registrar::on_stir`]).
    pub(crate) fn stir(&mut self, uid: u32) {
        for hook in &self.registrar().stirs {
            hook(self, uid);
        }
    }

    /// Tells the modules that the character `uid` strikes or casts, or sends its pet to
    /// ([`Registrar::on_deed`]).
    pub(crate) fn deed(&mut self, uid: u32) {
        for hook in &self.registrar().deeds {
            hook(self, uid);
        }
    }

    /// Tells the modules that the character `uid` asks to talk to an NPC
    /// ([`Registrar::on_talk`]).
    pub(crate) fn talk(&mut self, uid: u32) {
        for hook in &self.registrar().talks {
            hook(self, uid);
        }
    }

    /// Tells the modules that `monster` came up ([`Registrar::on_appear`]).
    pub(crate) fn appeared(&mut self, monster: u32) {
        for hook in &self.registrar().appears {
            hook(self, monster);
        }
    }

    /// Tells the modules that the character `by` took `damage` off `monster`, or
    /// threatens it as much, which lives on ([`Registrar::on_hurt`]).
    pub(crate) fn hurt(&mut self, by: u32, monster: u32, damage: u32) {
        for hook in &self.registrar().hurts {
            hook(self, by, monster, damage);
        }
    }

    /// Tells the modules that the character `by` healed `uid` by `hp`
    /// ([`Registrar::on_heal`]).
    pub(crate) fn healed(&mut self, by: u32, uid: u32, hp: u32) {
        for hook in &self.registrar().heals {
            hook(self, by, uid, hp);
        }
    }

    /// Tells the modules that the character `by` threatens `monster` by so much `less`
    /// ([`Registrar::on_calm`]).
    pub(crate) fn calmed(&mut self, by: u32, monster: u32, less: u32) {
        for hook in &self.registrar().calms {
            hook(self, by, monster, less);
        }
    }

    /// Tells the modules that the last hit of the character `killer` killed
    /// `monster` ([`Registrar::on_kill`]).
    pub(crate) fn killed(&mut self, killer: u32, monster: u32) {
        for hook in &self.registrar().kills {
            hook(self, killer, monster);
        }
    }

    /// What the modules add to the values of the character `uid`
    /// ([`Registrar::boosts`], [`Registrar::lasting_boosts`]).
    pub(crate) fn boosts(&self, uid: u32) -> Boosts {
        let registrar = self.registrar();
        let lasting = self.kept_boosts(uid, |character| {
            let boosts = registrar.lasting_boosts.iter();
            boosts.map(|of| of(character, self.refdata())).sum()
        });
        let now = registrar.boosts.iter().map(|of| of(self, uid));
        lasting.into_iter().chain(now).sum()
    }

    /// Tells the modules of a `death` by a blow ([`Registrar::on_death`]).
    pub(crate) fn died(&mut self, death: Death) {
        for hook in &self.registrar().deaths {
            hook(self, death);
        }
    }

    /// Tells the modules that an attack of `by` took `damage` HP off the character `uid` or its
    /// companion, unless `by` is no character ([`Registrar::on_strike`]).
    pub(crate) fn struck(&mut self, by: u32, uid: u32, damage: u32) {
        if self.player(by).is_some() && by != uid {
            for hook in &self.registrar().strikes {
                hook(self, by, uid, damage);
            }
        }
    }

    /// Tells the modules that a blow of `by` killed a companion of the character `owner`
    /// ([`Registrar::on_companion_death`]).
    pub(crate) fn companion_died(&mut self, owner: u32, by: u32) {
        for hook in &self.registrar().companion_deaths {
            hook(self, owner, by);
        }
    }

    /// Takes `monster` away alive, which the modules are told ([`Registrar::on_dismiss`]).
    pub(crate) fn dismiss(&mut self, monster: u32) {
        for hook in &self.registrar().dismissals {
            hook(self, monster);
        }
    }

    /// Tells the modules that the character `uid` lost the captive of the model `model`
    /// ([`Registrar::on_captive_lost`]).
    pub(crate) fn captive_lost(&mut self, uid: u32, model: u32, why: CaptiveLost) {
        for hook in &self.registrar().captive_losses {
            hook(self, uid, model, why);
        }
    }

    /// Tells the modules that the character `uid` completed the `theme` of its collection book
    /// ([`Registrar::on_collected`]).
    pub(crate) fn collected(&mut self, uid: u32, theme: u32) {
        for hook in &self.registrar().collected {
            hook(self, uid, theme);
        }
    }

    /// Tells the modules that the character `uid` no longer knows `skill`
    /// ([`Registrar::on_unlearn`]).
    pub(crate) fn unlearned(&mut self, uid: u32, skill: u32) {
        for hook in &self.registrar().unlearns {
            hook(self, uid, skill);
        }
    }

    /// Tells the modules that the character `uid` earned `points` skill points
    /// ([`Registrar::on_earn`]).
    pub(crate) fn earned(&mut self, uid: u32, points: u32) {
        for hook in &self.registrar().earns {
            hook(self, uid, points);
        }
    }

    /// Tells the modules that the character `uid` has another level ([`Registrar::on_level`]).
    pub(crate) fn changed_level(&mut self, uid: u32) {
        for hook in &self.registrar().levels {
            hook(self, uid);
        }
    }

    /// Tells the modules that the character `uid` rose above `from`, the highest level it had
    /// ([`Registrar::on_rise`]).
    pub(crate) fn rose(&mut self, uid: u32, from: u8) {
        for hook in &self.registrar().rises {
            hook(self, uid, from);
        }
    }

    /// Tells the modules that the character `uid` changed the suit of its job
    /// ([`Registrar::on_suit`]).
    pub(crate) fn changed_suit(&mut self, uid: u32) {
        for hook in &self.registrar().suits {
            hook(self, uid);
        }
    }

    /// Tells the modules that the character `uid` is about to come into a match in a team that
    /// was drawn for it ([`Registrar::on_draft`]).
    pub(crate) fn drafted(&mut self, uid: u32) {
        for hook in &self.registrar().drafts {
            hook(self, uid);
        }
    }

    /// Tells the modules that the character `uid` took a quest for a shrine, or has it no more
    /// ([`Registrar::on_shrine_quest`]).
    pub(crate) fn changed_shrine_quest(&mut self, uid: u32) {
        for hook in &self.registrar().shrine_quests {
            hook(self, uid);
        }
    }

    /// Tells the modules that a quest gives the character `uid` `points` for a `shrine`
    /// ([`Registrar::on_shrine_points`]).
    pub(crate) fn gave_shrine_points(&mut self, uid: u32, shrine: Shrine, points: u32) {
        for hook in &self.registrar().shrine_points {
            hook(self, uid, shrine, points);
        }
    }

    /// Tells the modules that a quest gives the berserk of the character `uid` this `level`
    /// ([`Registrar::on_berserk_level`]).
    pub(crate) fn gave_berserk_level(&mut self, uid: u32, level: u8) {
        for hook in &self.registrar().berserk_levels {
            hook(self, uid, level);
        }
    }

    /// Tells the modules that the character `uid` gets back `exp` EXP
    /// ([`Registrar::on_regain`]).
    pub(crate) fn regained(&mut self, uid: u32, exp: u32) {
        for hook in &self.registrar().regains {
            hook(self, uid, exp);
        }
    }

    /// Tells the modules that the character `uid` sells trade goods for what it is `paid`, which
    /// is `profit` more than they cost ([`Registrar::on_trade`]).
    pub(crate) fn traded(&mut self, uid: u32, paid: u64, profit: u64) {
        for hook in &self.registrar().trades {
            hook(self, uid, paid, profit);
        }
    }

    /// Tells the modules that the character `uid` is about to leave the NPC `npc`
    /// ([`Registrar::on_talk_end`]).
    pub(crate) fn talk_ends(&mut self, uid: u32, npc: u32) {
        for hook in &self.registrar().talk_ends {
            hook(self, uid, npc);
        }
    }

    /// Tells the modules that the character `uid` walked into `zone`
    /// ([`Registrar::on_zone`]).
    pub(crate) fn walked_into(&mut self, uid: u32, zone: &str) {
        for hook in &self.registrar().zones {
            hook(self, uid, zone);
        }
    }

    /// Tells the modules that the client of the character `uid` was shown an NPC
    /// ([`Registrar::on_npcs`]).
    pub(crate) fn npcs_shown(&mut self, uid: u32) {
        for hook in &self.registrar().npcs {
            hook(self, uid);
        }
    }

    /// Whether the monsters `ref_id` are guests ([`Registrar::guest`]).
    pub(crate) fn is_guest(&self, ref_id: u32) -> bool {
        let registrar = self.registrar();
        let mut guests = registrar.guests.iter();
        guests.any(|guest| guest.ref_id == ref_id)
    }

    /// What the character `uid` can talk about with the NPC `npc`
    /// ([`Registrar::topics`]).
    pub(crate) fn topics(&self, uid: u32, npc: u32) -> Vec<Entry> {
        let registrar = self.registrar();
        let modules = registrar.topics.iter();
        modules.flat_map(|topics| topics(self, uid, npc)).collect()
    }

    /// What the NPC `npc` has of Capture the Flag for the character `uid`
    /// ([`Registrar::flag_war`]).
    pub(crate) fn flag_war(&self, uid: u32, npc: u32) -> Option<FlagWarOffer> {
        self.registrar().flag_war?(self, uid, npc)
    }

    /// Tells the modules that the character `uid` selected the NPC `npc`
    /// ([`Registrar::on_select`]).
    pub(crate) fn npc_selected(&mut self, uid: u32, npc: u32) {
        for hook in &self.registrar().selects {
            hook(self, uid, npc);
        }
    }

    /// What the character `uid` hears of the NPC `npc` as it selects it
    /// ([`Registrar::greeting`]).
    pub(crate) fn greeting(&self, uid: u32, npc: u32) -> Vec<u8> {
        let registrar = self.registrar();
        let modules = registrar.greetings.iter();
        let of_all = modules.flat_map(|greeting| greeting(self, uid, npc));
        of_all.collect()
    }

    /// The unique ids of the characters that hunt together with the character
    /// `uid`, itself among them ([`Registrar::hunters`]).
    pub(crate) fn hunters(&self, uid: u32) -> Vec<u32> {
        let together = self.registrar().hunters.and_then(|of| of(self, uid));
        together.unwrap_or_else(|| vec![uid])
    }

    /// The unique ids of the characters in the party of the character `uid`, itself
    /// among them ([`Registrar::comrades`]).
    pub(crate) fn comrades(&self, uid: u32) -> Vec<u32> {
        let together = self.registrar().comrades.and_then(|of| of(self, uid));
        together.unwrap_or_else(|| vec![uid])
    }

    /// The strongest strife that the characters `a` and `b` share, by what one dies of there,
    /// and whether they are enemies in it ([`Registrar::foes`]).
    fn strife(&self, a: u32, b: u32) -> Option<(u8, bool)> {
        let registrar = self.registrar();
        let mut strifes = registrar.foes.iter();
        strifes.find_map(|(cause, foes)| Some((*cause, foes(self, a, b)?)))
    }

    /// Whether the characters `a` and `b` are enemies ([`Registrar::foes`]); none is
    /// its own. Whether they may fight where they are is another question
    /// ([`RefData::is_battlefield`](crate::refdata::RefData::is_battlefield)).
    pub fn foes(&self, a: u32, b: u32) -> bool {
        self.foes_by(a, b).is_some()
    }

    /// What one of the characters `a` and `b` dies of by the other, if they are enemies
    /// ([`Registrar::foes`]).
    pub(crate) fn foes_by(&self, a: u32, b: u32) -> Option<u8> {
        let (cause, are_foes) = self.strife(a, b)?;
        (a != b && are_foes).then_some(cause)
    }

    /// How far the character `by` may go with the character `target`, which is no foe of its
    /// ([`Registrar::assault`]); `None` where no module says so, and for who is on its side in
    /// a strife that they share [F OpenVSRO, e404152d5].
    pub(crate) fn assault(&self, by: u32, target: u32) -> Option<Assault> {
        let assault = self.registrar().assault?;
        let far = assault(self, by, target);
        let is_barred = matches!(far, Assault::Barred(_));
        (is_barred || self.strife(by, target).is_none()).then_some(far)
    }

    /// What the character `uid` has done to others that were no foes of its
    /// ([`Registrar::guilt`]).
    pub fn guilt(&self, uid: u32) -> Guilt {
        let guilt = self.registrar().guilt;
        guilt.map_or(Guilt::default(), |of| of(self, uid))
    }

    /// Whether the characters `a` and `b` do each other no good outside of a party: foes do
    /// not, nor do two of which one is in a stronger strife than the other
    /// ([`Registrar::foes`]). Where they share none, nobody from level 20 on does to who has a
    /// [`Mark`], nor as long as it has one itself [F OpenVSRO, e404152d5].
    pub(crate) fn shuns(&self, a: u32, b: u32) -> bool {
        const GROWN: u8 = 20;
        let grown = |uid| self.player(uid).is_some_and(|p| p.character.level >= GROWN);
        let marked = |uid| self.guilt(uid).mark != Mark::None;
        let outlaws = || grown(a) && grown(b) && (marked(a) || marked(b));
        let own = |uid| self.strife(uid, uid).map(|(cause, _)| cause);
        let are_foes = || match self.strife(a, b) {
            Some((_, are_foes)) => are_foes,
            None => outlaws(),
        };
        a != b && (own(a) != own(b) || are_foes())
    }

    /// Whether the character `uid` has penalty points ([`Registrar::guilt`]).
    pub(crate) fn is_murderer(&self, uid: u32) -> bool {
        self.guilt(uid).mark == Mark::Murderer
    }

    /// Whether the character `uid` must walk ([`Registrar::must_walk`]).
    pub(crate) fn must_walk(&self, uid: u32) -> bool {
        let must_walk = self.registrar().must_walk;
        must_walk.is_some_and(|must_walk| must_walk(self, uid))
    }

    /// Whether the character with the id `character` in the store has the whole `theme` in its
    /// collection book ([`Registrar::collections`]).
    pub(crate) fn has_collected(&self, character: u32, theme: u32) -> bool {
        let collections = self.registrar().collections;
        collections.is_some_and(|has| has(self, character, theme))
    }

    /// As whom the character `uid` goes about, if not as itself ([`Registrar::disguise`]).
    pub(crate) fn disguise(&self, uid: u32) -> Option<Disguise> {
        let registrar = self.registrar();
        let disguises = registrar.disguises.as_ref()?;
        (disguises.goes_as)(self, uid)
    }

    /// The monster as which the character `uid` goes about, if it is one.
    pub(crate) fn goes_as(&self, uid: u32) -> Option<u32> {
        match self.disguise(uid)? {
            Disguise::Monster(model) => Some(model),
            Disguise::Character | Disguise::Beast => None,
        }
    }

    /// The character `uid` goes about as itself from here ([`Registrar::disguise`]).
    pub(crate) fn unmask(&mut self, uid: u32) {
        let registrar = self.registrar();
        if let Some(disguises) = &registrar.disguises {
            (disguises.unmask)(self, uid);
        }
    }

    /// Whether something holds `uid` where it stands ([`Registrar::roots`]).
    pub(crate) fn rooted(&self, uid: u32) -> bool {
        let rooted = self.registrar().rooted;
        rooted.is_some_and(|rooted| rooted(self, uid))
    }

    /// Why the character `by` may not attack the character `target` now, if a module minds
    /// ([`Registrar::bars_attack`]).
    pub(crate) fn attack_barred(&self, by: u32, target: u32) -> Option<u16> {
        let registrar = self.registrar();
        let mut bars = registrar.attack_bars.iter();
        bars.find_map(|barred| barred(self, by, target))
    }

    /// Why the character `uid` may not log out now, if a module minds
    /// ([`Registrar::bars_logout`]).
    pub(crate) fn logout_barred(&self, uid: u32) -> Option<u16> {
        let registrar = self.registrar();
        let mut bars = registrar.logout_bars.iter();
        bars.find_map(|barred| barred(self, uid))
    }

    /// Why the character `uid` may not change the suit of its job now, if a module minds
    /// ([`Registrar::bars_suit`]).
    pub(crate) fn suit_barred(&self, uid: u32) -> Option<u16> {
        let registrar = self.registrar();
        let mut bars = registrar.suit_bars.iter();
        bars.find_map(|barred| barred(self, uid))
    }

    /// Why no teleporter may send the character `uid` to the teleport point `to`, if a
    /// module minds ([`Registrar::bars_gate`]).
    pub(crate) fn gate_barred(&self, uid: u32, to: u32) -> Option<u16> {
        let to = self.refdata().teleports().info.get(&to)?;
        let registrar = self.registrar();
        let mut bars = registrar.gate_bars.iter();
        bars.find_map(|barred| barred(self, uid, to))
    }

    /// Whether the character `uid` may not come into a match now, because a module minds
    /// ([`Registrar::bars_match`]).
    pub(crate) fn match_barred(&self, uid: u32) -> bool {
        let registrar = self.registrar();
        let mut bars = registrar.match_bars.iter();
        bars.any(|barred| barred(self, uid))
    }

    /// Where the gate `gate` leads the character `uid`, if a module put it up
    /// ([`Registrar::passage`]).
    pub(crate) fn passage(&self, uid: u32, gate: u32) -> Option<Passage> {
        let registrar = self.registrar();
        let mut passages = registrar.passages.iter();
        passages.find_map(|passage| passage(self, uid, gate))
    }

    /// Why and until when `account` may not log in, if a module minds
    /// ([`Registrar::bars_login`]).
    pub(crate) fn login_barred(&self, account: AccountId) -> Option<BanInfo> {
        let registrar = self.registrar();
        let mut bars = registrar.login_bars.iter();
        bars.find_map(|barred| barred(self, account))
    }

    /// What the client of the character `uid` is sent if a module keeps it from `request`
    /// ([`Registrar::bars_request`]).
    fn request_barred<P: Body>(&self, uid: u32, request: &P) -> Option<Vec<Packet>> {
        let registrar = self.registrar();
        let bars = registrar.request_bars.get(&TypeId::of::<P>())?;
        let bars: &Vec<RequestBar<P>> = bars.downcast_ref().expect("kept by its request");
        bars.iter().find_map(|barred| barred(self, uid, request))
    }

    /// What the client of the character `uid` is told if nobody is to read what it writes
    /// ([`Registrar::silences`]).
    pub(crate) fn silenced(&self, uid: u32) -> Option<Packet> {
        let registrar = self.registrar();
        let mut modules = registrar.silences.iter();
        modules.find_map(|silenced| silenced(self, uid))
    }

    /// The unique ids of the characters that share what they pick up with the
    /// character `uid`, itself among them ([`Registrar::sharers`]). For the
    /// loot, and for the quests, whose monsters they hunt in turn.
    pub(crate) fn sharers(&self, uid: u32) -> Vec<u32> {
        let together = self.registrar().sharers.and_then(|of| of(self, uid));
        together.unwrap_or_else(|| vec![uid])
    }

    /// Puts `item` into the bag of the companion `uid` ([`Registrar::companion_bag`]).
    /// For the loot.
    pub(crate) fn stow_in_companion(&mut self, uid: u32, item: Item) -> Result<Item, u16> {
        let stow = self.registrar().companion_bag;
        stow.expect("a module says what a companion carries")(self, uid, item)
    }

    /// The bag of the transport pet of the character `uid` ([`Registrar::cargo`]).
    /// For the trade between the towns.
    pub(crate) fn cargo(&self, uid: u32) -> Option<Cargo<'_>> {
        let (of, _) = self.registrar().cargo?;
        of(self, uid)
    }

    /// What lies in [`Self::cargo`], to change it.
    pub(crate) fn cargo_mut(&mut self, uid: u32) -> Option<&mut Vec<Item>> {
        let (_, of_mut) = self.registrar().cargo?;
        of_mut(self, uid)
    }

    /// The unique ids of the characters that gain for the damage of the character
    /// `uid` to a monster whose killer stands at `killer`, each with its factor on
    /// what the damage gives alone ([`Registrar::gainers`]).
    pub(crate) fn gainers(&self, uid: u32, killer: Position) -> Vec<(u32, f32)> {
        let gainers = self.registrar().gainers;
        let together = gainers.and_then(|of| of(self, uid, killer));
        together.unwrap_or_else(|| vec![(uid, 1.0)])
    }

    /// What the modules add to what the character `uid` gains by a kill, its group having
    /// taken `part` of the monster's HP ([`Registrar::kill_bonus`]).
    pub(crate) fn kill_bonus(&mut self, uid: u32, part: f32) -> KillBonus {
        let mut bonus = KillBonus::default();
        for of in &self.registrar().kill_bonuses {
            let more = of(self, uid, part);
            bonus.percent += more.percent;
            bonus.cumulated = bonus.cumulated.or(more.cumulated);
            bonus.accumulated = bonus.accumulated.or(more.accumulated);
        }
        bonus
    }

    /// How far `account` may go as a game master, 0 for a player's
    /// ([`Registrar::gm_level`]).
    pub(crate) fn gm_level(&self, account: AccountId) -> u8 {
        let level = self.registrar().gm_level;
        level.map_or(0, |of| of(self, account))
    }

    /// Whether the character `uid` is a game master's ([`World::gm_level`]).
    pub(crate) fn is_gm(&self, uid: u32) -> bool {
        let account = self.jid(uid).map(AccountId);
        account.is_some_and(|account| self.gm_level(account) > 0)
    }

    /// The number of the guild that the character `uid` is in ([`Registrar::guilds`]). For the
    /// fortresses.
    pub(crate) fn guild_of(&self, uid: u32) -> Option<u32> {
        let (of, ..) = self.registrar().guilds?;
        of(self, self.player(uid)?.character.id)
    }

    /// What others know of the guild `number` ([`Registrar::guilds`]). For the fortresses.
    pub(crate) fn known_guild(&self, number: u32) -> Option<KnownGuild<'_>> {
        let (_, known, ..) = self.registrar().guilds?;
        known(self, number)
    }

    /// The member `character` of the guild `number` has the `post` in the war for a fortress
    /// from now on, none if 0 ([`Registrar::guilds`]). For the fortresses.
    pub(crate) fn set_siege_post(&mut self, number: u32, character: u32, post: u8) {
        if let Some((_, _, set_post, ..)) = self.registrar().guilds {
            set_post(self, number, character, post);
        }
    }

    /// The guild `number` has `points` less, which it has, as the character `uid` spent them on
    /// `reason` (`packets::agent::guild_leadership::GuildGpHistoryEntry::reason`)
    /// ([`Registrar::guilds`]). For the fortresses.
    pub(crate) fn spend_guild_points(&mut self, number: u32, uid: u32, points: u32, reason: u8) {
        if let Some((.., spend, _)) = self.registrar().guilds {
            spend(self, number, uid, points, reason);
        }
    }

    /// What the points of the guild `number` went for, the last first ([`Registrar::guilds`]).
    /// For the fortresses.
    pub(crate) fn spent_guild_points(&self, number: u32) -> Vec<GuildGpHistoryEntry> {
        let guilds = self.registrar().guilds;
        guilds.map_or(Vec::new(), |(.., spent)| spent(self, number))
    }

    /// Why the character `uid` may not attack `structure`, if it may not
    /// ([`Registrar::structures`]).
    pub(crate) fn structure_barred(&self, uid: u32, structure: u32) -> Option<u16> {
        let (barred, _) = self.registrar().structures?;
        barred(self, uid, structure)
    }

    /// A hit of the character `by` took `damage` HP of `structure` ([`Registrar::structures`]).
    pub(crate) fn structure_struck(&mut self, by: u32, structure: u32, damage: u32) {
        if let Some((_, struck)) = self.registrar().structures {
            struck(self, by, structure, damage);
        }
    }

    /// Whether the character `uid` is in the war for a fortress ([`Registrar::fortress_war`]).
    pub(crate) fn in_war(&self, uid: u32) -> bool {
        let war = self.registrar().fortress_war;
        war.is_some_and(|(in_war, ..)| in_war(self, uid))
    }

    /// Where the character `uid` comes back to from a death in the war for a fortress, if it is
    /// in one ([`Registrar::fortress_war`]).
    pub(crate) fn war_return(&mut self, uid: u32) -> Option<Position> {
        let (_, comes_back, _) = self.registrar().fortress_war?;
        self.in_war(uid).then(|| comes_back(self, uid)).flatten()
    }

    /// Whether the match goes on that the character or the monster `uid` is in, if it is in one
    /// ([`Registrar::matches`]).
    pub(crate) fn in_match(&self, uid: u32) -> Option<bool> {
        let (in_match, _) = self.registrar().matches?;
        in_match(self, uid)
    }

    /// Whether a match brings back the dead character `uid` ([`Registrar::matches`]).
    pub(crate) fn raises(&mut self, uid: u32) -> bool {
        let matches = self.registrar().matches;
        matches.is_some_and(|(_, raises)| raises(self, uid))
    }

    /// The character `uid` throws something at what it has selected, to catch a monster of the
    /// model `monster`, which becomes a companion of the model `captive`
    /// ([`Registrar::captives`]).
    pub(crate) fn catch(&mut self, uid: u32, monster: u32, captive: u32) -> Catch {
        let captives = self.registrar().captives;
        captives.map_or(Catch::NoTarget, |(catch, ..)| {
            catch(self, uid, monster, captive)
        })
    }

    /// A companion of the model `captive` goes after the character `uid` from now on, which did not
    /// catch it ([`Registrar::captives`]).
    pub(crate) fn lead(&mut self, uid: u32, captive: u32) {
        if let Some((.., lead)) = self.registrar().captives {
            lead(self, uid, captive);
        }
    }

    /// Whom the monster `uid` fights, if it does ([`Registrar::foe_of`]).
    pub(crate) fn foe_of(&self, uid: u32) -> Option<u32> {
        self.registrar().foe_of.and_then(|foe| foe(self, uid))
    }

    /// Whether the character `uid` leads a captive of the model `captive`
    /// ([`Registrar::captives`]).
    pub(crate) fn leads(&self, uid: u32, captive: u32) -> bool {
        let captives = self.registrar().captives;
        captives.is_some_and(|(_, leads, ..)| leads(self, uid, captive))
    }

    /// The character `uid` lets the captive of the model `captive` go, if it leads one
    /// ([`Registrar::captives`]).
    pub(crate) fn part_with(&mut self, uid: u32, captive: u32) {
        if let Some((_, _, part_with, _)) = self.registrar().captives {
            part_with(self, uid, captive);
        }
    }

    /// The part that the guild with this number has in the war for the fortresses, if it has one
    /// ([`Registrar::fortress_war`]).
    pub(crate) fn war_part(&self, guild: u32) -> Option<WarPart> {
        let (_, _, part) = self.registrar().fortress_war?;
        part(self, guild)
    }

    /// What the fortress of the NPC or gate building `ref_id` puts on top of the prices there, in
    /// percent, for the character `uid`; without one, what the fortress has set for everybody
    /// ([`Registrar::fortress_npcs`]).
    pub(crate) fn tax_percent(&self, ref_id: u32, uid: Option<u32>) -> i16 {
        let fortress = self.refdata().fortress_of(ref_id);
        let taxes = fortress.zip(self.registrar().fortress_npcs);
        let guild = uid.and_then(|uid| self.guild_of(uid));
        taxes.map_or(0, |(fortress, (percent, ..))| {
            percent(self, fortress, guild)
        })
    }

    /// The tax on `gold` that passes between the character `uid` and the NPC or gate building
    /// `ref_id`. It is less than 0 where the fortress makes a price better.
    pub(crate) fn tax(&self, ref_id: u32, uid: u32, gold: u64) -> i64 {
        let percent = i64::from(self.tax_percent(ref_id, Some(uid)));
        i64::try_from(gold).map_or(0, |gold| gold.saturating_mul(percent) / 100)
    }

    /// A character has paid the `tax` at the NPC or gate building `ref_id`. The fortress gets it,
    /// and pays nothing for a better price [F OpenVSRO, e404152d5].
    pub(crate) fn take_tax(&mut self, ref_id: u32, tax: i64) {
        let taxes = self.registrar().fortress_npcs;
        let fortress = self.refdata().fortress_of(ref_id);
        if let (Some((_, income, _)), Some(fortress), true) = (taxes, fortress, tax > 0) {
            income(self, fortress, tax.unsigned_abs());
        }
    }

    /// Whether an NPC with this option does anything for the character `uid`
    /// ([`Registrar::fortress_npcs`]).
    pub(crate) fn serves(&self, uid: u32, option: u8) -> bool {
        let fortresses = self.registrar().fortress_npcs;
        fortresses.is_none_or(|(_, _, serves)| serves(self, uid, option))
    }

    /// Whether the guild with this number is in the war for a fortress now.
    pub(crate) fn guild_in_war(&self, guild: u32) -> bool {
        self.war_part(guild).is_some_and(|part| part.is_on)
    }

    /// What falls from `monster`, which the character `killer` killed, besides its
    /// loot, and for whom ([`Registrar::drops`]). For the loot.
    pub(crate) fn more_drops(&mut self, killer: u32, monster: u32) -> Vec<(u32, Item)> {
        let mut drops = Vec::new();
        for module in &self.registrar().drops {
            drops.extend(module(self, killer, monster));
        }
        drops
    }

    /// Whether a module says that the character `uid` needs one more of the item
    /// `ref_id` ([`Registrar::wants`]). For the loot.
    pub(crate) fn wants(&self, uid: u32, ref_id: u32) -> bool {
        let registrar = self.registrar();
        let mut modules = registrar.wants.iter();
        modules.any(|wants| wants(self, uid, ref_id))
    }

    /// Whether a module says that the character `uid` still has the quest with the code name
    /// `quest` to do ([`Registrar::quest_to_do`]). For the traders of the special goods.
    pub(crate) fn has_quest_to_do(&self, uid: u32, quest: &str) -> bool {
        let registrar = self.registrar();
        let mut modules = registrar.quests_to_do.iter();
        modules.any(|to_do| to_do(self, uid, quest))
    }

    /// Whether a module says that the character `uid` has a quest for a shrine
    /// ([`Registrar::shrine_quest`]).
    pub(crate) fn has_shrine_quest(&self, uid: u32) -> bool {
        let registrar = self.registrar();
        registrar.has_shrine_quest.iter().any(|has| has(self, uid))
    }

    /// Tells the modules that the character `uid` has `more` of the item `ref_id`
    /// in its bag, or fewer ([`Registrar::on_items`]).
    pub(crate) fn items_changed(&mut self, uid: u32, ref_id: u32, more: i32) {
        for hook in &self.registrar().items {
            hook(self, uid, ref_id, more);
        }
    }

    /// What a module does with the item `ref_id` when it is used, `None` where no
    /// module has its kind ([`Registrar::item_use`]). For the inventory.
    pub(crate) fn item_use(&self, ref_id: u32) -> Option<ItemUse> {
        if let Some(at) = self.registrar().thrown.get(&ref_id) {
            return Some(ItemUse::Thrown { at: *at });
        }
        let refdata = self.refdata();
        let skill = refdata.skill_of_item(ref_id);
        if skill.is_some_and(|skill| refdata.snare(skill).is_some()) {
            return self.registrar().snares;
        }
        let kind = self.refdata().item(ref_id)?.type_ids()?;
        self.registrar().item_uses.get(&kind).copied()
    }

    /// What is asked before the worn slot `slot` changes, `None` where the inventory
    /// itself decides ([`Registrar::worn_slot`]). For the inventory.
    pub(crate) fn worn_slot(&self, slot: u8) -> Option<WornSlot> {
        self.registrar().worn_slots.get(&slot).copied()
    }

    /// What the character with this id in the store is in `group`
    /// ([`Registrar::member_class`]). For the lobby and the arena.
    pub(crate) fn member_class(&self, group: Group, character: u32) -> u8 {
        let class = self.registrar().member_classes.get(&group).copied();
        class.map_or(0, |class| class(self, character))
    }

    /// The name of the guild that the character with this id in the store is in, empty without
    /// one ([`Registrar::guilds`]). For the parties, the academies and the mercenaries.
    pub(crate) fn guild_name(&self, character: u32) -> &str {
        let guilds = self.registrar().guilds;
        let number = guilds.and_then(|(of, ..)| of(self, character));
        let guild = number.and_then(|number| self.known_guild(number));
        guild.map_or("", |guild| guild.name)
    }

    /// How many mercenaries the character `uid` may call, or why none, if a module says
    /// ([`Registrar::mercenaries`]). For the scrolls of the guilds.
    pub(crate) fn mercenaries(&self, uid: u32) -> Option<Result<u8, u16>> {
        let guild = self.registrar().mercenaries;
        guild.map(|(allowed, _)| allowed(self, uid))
    }

    /// What the mercenaries of the character `uid` are good at ([`Registrar::mercenaries`]).
    pub(crate) fn mercenary_abilities(&self, uid: u32) -> u8 {
        let guild = self.registrar().mercenaries;
        guild.map_or(0, |(_, abilities)| abilities(self, uid))
    }

    /// What [`Registrar::earned_buffs`] was told. For the buffs.
    pub(crate) fn earned_buffs(&self) -> Vec<EarnedBuffs> {
        self.registrar().earned_buffs.clone()
    }

    /// Whether the buff of `skill` is on the character `uid` ([`Registrar::lasting_buffs`]).
    pub(crate) fn has_buff(&self, uid: u32, skill: u32) -> bool {
        let buffs = self.registrar().lasting_buffs;
        buffs.is_some_and(|(has, ..)| has(self, uid, skill))
    }

    /// Whether `buff` finds its place on the character `uid`, or the code that its client is told
    /// ([`Registrar::lasting_buffs`]).
    pub(crate) fn may_put_buff(&self, uid: u32, buff: &Buff) -> Result<(), u16> {
        let buffs = self.registrar().lasting_buffs;
        buffs.map_or(Ok(()), |(_, may, _)| may(self, uid, buff))
    }

    /// `buff` is on the character `uid` from here, for its whole time in the game
    /// ([`Registrar::lasting_buffs`]).
    pub(crate) fn put_buff(&mut self, uid: u32, buff: &Buff) {
        if let Some((.., put)) = self.registrar().lasting_buffs {
            put(self, uid, buff);
        }
    }

    /// What [`Registrar::purse`] was told of `currency`, if a module has it. For the stores.
    pub(crate) fn purse(&self, currency: ShopCurrency) -> Option<Purse> {
        self.registrar().purses.get(&currency).copied()
    }

    /// Tells the modules that `character` is gone for good
    /// ([`Registrar::on_erase`]).
    pub(crate) fn erased(&mut self, character: &Character) {
        for hook in &self.registrar().erases {
            hook(self, character);
        }
    }

    pub(crate) fn run_timers(&mut self, stage: Stage, mut done: impl FnMut(Part)) {
        let registrar = self.registrar();
        for &(_, place, timer) in registrar.timers.iter().filter(|(at, ..)| *at == stage) {
            timer(self);
            done(Part::Timer(stage, place));
        }
    }

    /// Whether the state of the character `uid` forbids its client the request
    /// `opcode` ([`crate::filter`]): one dimension that refuses it is enough.
    pub(crate) fn forbids(&self, uid: u32, opcode: u16) -> bool {
        let registrar = self.registrar();
        let refuses = |(name, value): &(&'static str, Dimension)| {
            registrar.filter.refuses(name, value(self, uid), opcode)
        };
        registrar.dimensions.iter().any(refuses)
    }

    /// Who hears the character `uid` in the chat channel `kind`, or the code
    /// for its client; `None` for a channel no module has
    /// ([`Registrar::channel`]). For the chat.
    pub(crate) fn hearers(&self, kind: u8, uid: u32) -> Option<Result<Vec<SessionId>, u16>> {
        Some(self.registrar().channels.get(&kind)?(self, uid))
    }

    /// Those of `names` that the character `uid` may write to in the letter
    /// group `kind`, or the code for its client; `None` for a group no module
    /// has ([`Registrar::letter_group`]). For the letters.
    pub(crate) fn receivers(
        &self,
        kind: u8,
        uid: u32,
        names: Vec<String>,
    ) -> Option<Result<Vec<String>, u16>> {
        Some(self.registrar().letter_groups.get(&kind)?(self, uid, names))
    }

    /// What the character `uid` is busy with: the `occupation` of
    /// `server/data/msgfilter.tsv` that a module gives it, 0 for none.
    pub fn occupation(&self, uid: u32) -> u8 {
        self.dimension("occupation", uid)
    }

    /// Whether the character `uid` is about to log out: whether the `logout` that a
    /// module gives it is [`COUNTS_DOWN`].
    pub fn logs_out(&self, uid: u32) -> bool {
        self.dimension("logout", uid) == COUNTS_DOWN
    }

    /// The state the body of the character `uid` is in, such as untouchable:
    /// the `body` that a module gives it, 0 for none. For the sight, which shows
    /// it, and for what follows from it.
    pub fn body_state(&self, uid: u32) -> u8 {
        self.dimension("body", uid)
    }

    /// What the modules give the character `uid` for a dimension of which it has
    /// one value at a time, 0 for none.
    fn dimension(&self, name: &str, uid: u32) -> u8 {
        let registrar = self.registrar();
        let dimensions = registrar.dimensions.iter();
        let given = dimensions.filter(|(of, _)| *of == name);
        let mut values = given.map(|(_, value)| value(self, uid));
        values.find(|value| *value != 0).unwrap_or(0)
    }

    /// Lets the modules fill in what they know of the character `uid` in the
    /// record others are shown of it ([`Registrar::look`]). For the sight.
    pub(crate) fn complete_look(&self, uid: u32, shown: &mut SpawnedEntity) {
        for look in &self.registrar().looks {
            look(self, uid, shown);
        }
    }

    /// The same for the companion `uid` ([`Registrar::companion_look`]). For
    /// [`crate::companion`].
    pub(crate) fn complete_companion(&self, uid: u32, shown: &mut SpawnedEntity) {
        for look in &self.registrar().companion_looks {
            look(self, uid, shown);
        }
    }

    /// The same for the monster `uid` ([`Registrar::monster_look`]). For [`crate::monster`].
    pub(crate) fn complete_monster(&self, uid: u32, shown: &mut SpawnedEntity) {
        for look in &self.registrar().monster_looks {
            look(self, uid, shown);
        }
    }

    /// Lets the modules fill in what they keep of `item` in its record
    /// ([`Registrar::item_look`]). For [`crate::held`].
    pub(crate) fn complete_item(&self, item: &Item, record: &mut InventoryItem) {
        for look in &self.registrar().item_looks {
            look(self, item, record);
        }
    }

    /// Lets the modules put what they keep of `character` into the record its own
    /// client is sent ([`Registrar::record`]). For the way into the world.
    pub(crate) fn complete_record(&self, character: &Character, record: &mut ParsedCharacterInfo) {
        for put in &self.registrar().records {
            put(self, character, record);
        }
    }
}

fn answering<P: Body>(
    handler: impl Fn(&mut World, SessionId, P) -> Result<(), Reason>,
    gate: Gate,
) -> impl Fn(&mut World, SessionId, &[u8]) -> Outcome {
    move |world, session, body| {
        let request = gate.read(world, session, body);
        let handled = request.and_then(|request| handler(world, session, request));
        Outcome {
            answer: None,
            rejected: handled.err(),
        }
    }
}

/// What has to hold for a request before its handler is called.
#[derive(Clone, Copy)]
struct Gate {
    opcode: u16,
    phases: Phases,
    /// Whether the character's state can forbid it.
    checked: bool,
}

impl Gate {
    fn of<P: C2s>(phases: Phases) -> Gate {
        Gate {
            opcode: P::OP,
            phases,
            checked: P::FILTER == identity::Filter::Checked,
        }
    }

    /// `body` as a request that `session` may make now. Its client is told if a module bars it.
    fn read<P: Body>(
        self,
        world: &mut World,
        session: SessionId,
        body: &[u8],
    ) -> Result<P, Reason> {
        let request = decode_exact_as(body).map_err(reason_of)?;
        let phase = world.phase(session);
        if !phase.is_some_and(|phase| self.phases.contain(phase)) {
            return Err(Reason::NotHandled);
        }
        let in_game = world.uid(session);
        if self.checked && in_game.is_ok_and(|uid| world.forbids(uid, self.opcode)) {
            return Err(Reason::Forbidden);
        }
        let barred = |uid| world.request_barred(uid, &request);
        if let Some(told) = in_game.ok().and_then(barred) {
            for packet in told {
                world.send(session, packet);
            }
            return Err(Reason::Barred);
        }
        Ok(request)
    }
}
