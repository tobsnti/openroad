//! The world: the single writer of all game state.
//!
//! Every request reaches it as a strictly decoded packet through
//! [`World::receive`], every answer leaves through the session's outbox, and
//! time moves only in [`World::step`]. Nothing else holds game state, so
//! nothing needs a lock, and a test can drive it frame by frame.

use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

use bytes::{Bytes, BytesMut};
use packets::agent::character_data::ItemClass;
use packets::agent::ingame::{GROUP_DESPAWN, GROUP_SPAWN};
use packets::agent::prelude::{
    ChatUpdate, GroupEntitySpawnBegin, GroupEntitySpawnData, GroupEntitySpawnEnd,
    MovementPositionUpdate, MovementResponse, SingleEntityDespawn,
};
use packets::judge::Verdict;
use packets::login::BanInfo;
use packets::Packet;

use crate::boosts::Boosts;
use crate::layer::Layer;
use crate::monster::{self, Monster};
use crate::outbox::{Clients, Frame};
use crate::persist::tables::Passed;
use crate::persist::{ask_content, Order, Question, Saving};
use crate::placed::{Gate, GroundItem, Npc};
use crate::players::Players;
use crate::refdata::RefData;
use crate::registrar::{Outcome, Registrar, States};
use crate::shown::Shown;
use crate::sight::{self, Region, Square};
use crate::store::{AccountId, Character, Item, Position, Storage, Store};
use crate::tick::{Part, Stage, STEPS_PER_SECOND};
use crate::ticket::{Ticket, Tickets};
use crate::transport::MAX_BODY;
use crate::walk::{self, Point, Walk};

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct SessionId(pub u32);

/// Why a client frame was not acted on.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Reason {
    /// No packet type exists for the opcode.
    UnknownOpcode,
    /// The body is not exactly one packet of its opcode: it does not decode,
    /// or it does not encode back to the same bytes (`packets::judge`).
    DecodeError,
    /// The packet is understood, but the server does not act on it in the
    /// session's phase.
    NotHandled,
    /// The state of the session's character forbids it ([`crate::filter`]).
    Forbidden,
    /// A module keeps the character from it, and its client was told
    /// ([`Registrar::bars_request`]).
    Barred,
}

/// What happened that the wire does not show.
#[derive(Debug, PartialEq, Eq)]
pub enum Event {
    Rejected {
        session: SessionId,
        opcode: u16,
        len: usize,
        reason: Reason,
    },
    /// The server closed the session: the transport sends what is queued,
    /// then disconnects.
    Closed(SessionId),
    /// The session fell too far behind and was cut off.
    Overflowed(SessionId),
    /// A frame for the session does not fit the wire
    /// ([`crate::transport::TooLong`]): its client would miss it, so it was
    /// cut off.
    TooLong {
        session: SessionId,
        opcode: u16,
        len: usize,
    },
    /// A character's model has no player row in the reference data; its
    /// join was refused.
    NoRefData { session: SessionId, ref_id: u32 },
    /// An item the character wears, carries or has in its storage has no row
    /// in the reference data: it stays there, and its client is not sent it.
    UnknownItem { session: SessionId, ref_id: u32 },
    /// The character record or the storage of the session cannot be written:
    /// the section, and the items in it whose data does not fit their class.
    Unwritable {
        session: SessionId,
        section: &'static str,
        items: Vec<(u32, ItemClass)>,
    },
    /// The client has loaded the world (0x3012): its character is in the game.
    Joined { session: SessionId, uid: u32 },
}

/// A character in the world.
#[derive(Clone, Debug, PartialEq)]
pub struct Player {
    pub session: SessionId,
    /// The character as it is now. What changes of it in an action is written
    /// when the action ends ([`crate::persist`]).
    pub character: Character,
    /// World units per second, the model's or its mount's.
    pub walk_speed: f32,
    pub run_speed: f32,
    pub walk: Option<Walk>,
    /// The character died and has not risen ([`crate::kill`]). The original
    /// keeps this apart from HP: a character enters the world alive, with HP
    /// 0 too (atlas 8.12b) [V original server].
    pub dead: bool,
    /// The step its own one-second timer started, the step it joined
    /// ([`World::beat_after`]).
    pub beat: u64,
}

/// Where a session stands.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Phase {
    /// Connected, not logged in.
    Title,
    /// Logged in; the store is asked for the account.
    Loading(AccountId),
    /// Choosing a character.
    Lobby(AccountId),
    /// The character record is sent; the client is loading the world.
    Joining { account: AccountId, uid: u32 },
    /// The client was told the character leaves for another place (0x34B5)
    /// and resets its world; the record follows its 0x34B6.
    Teleporting { account: AccountId, uid: u32 },
    /// In the world as the entity `uid`.
    Game { account: AccountId, uid: u32 },
    /// Closed by the server; nothing more is acted on.
    Closed,
}

/// Why an account is not let in ([`World::admit`]).
#[derive(Clone, Debug, PartialEq)]
pub enum NotAdmitted {
    /// It is in the world ([`World::connected`]).
    Connected,
    /// Why and until when a module keeps it out ([`Registrar::bars_login`]).
    Banned(BanInfo),
}

struct Session {
    phase: Phase,
    /// The step the session connected in.
    since: u64,
    /// Whether its client was sent the account's storage.
    storage_sent: bool,
    /// The entity its client selected last.
    selected: Option<u32>,
}

/// How long a client has for its login [S]: a ticket of the gateway is good for
/// 30 s, and a session that has not logged in 30 s after it connected is closed.
/// Of 264 logins of the original client half were done 0.04 s after the
/// gateway's answer. The slowest took 7.7 s, nearly all of it to connect
/// [V capture, original client]. That is close to the 10 s for which the
/// original's tickets are good [F OpenVSRO, e404152d5].
pub(crate) const LOGIN_STEPS: u64 = 30 * STEPS_PER_SECOND;

pub struct World {
    registrar: Arc<Registrar>,
    states: States,
    saving: Saving,
    refdata: RefData,
    sessions: BTreeMap<SessionId, Session>,
    /// What the client of each session is sent next.
    clients: Clients,
    /// The entities each session's client was shown and still knows, but for
    /// its own character.
    shown: Shown,
    /// Characters by unique id, from the join on.
    players: Players,
    /// NPCs by unique id, placed from the reference data at the start.
    npcs: BTreeMap<u32, Npc>,
    /// Gate buildings by unique id, placed from the reference data at the
    /// start, after the NPCs ([`crate::placed`]).
    gates: BTreeMap<u32, Gate>,
    /// Monsters by unique id. `features/monster` places those of the reference
    /// data; the bench's fixture places more.
    monsters: BTreeMap<u32, Monster>,
    /// Those that walk, so that a step looks at no other. One that was stopped
    /// is still in it until the next step.
    walking: BTreeSet<u32>,
    /// Items on the ground by unique id.
    ground: BTreeMap<u32, GroundItem>,
    /// The NPCs, monsters, companions, gate buildings and items on the ground of
    /// each square, for sight.
    placed_in: BTreeMap<Square, Vec<u32>>,
    tickets: Tickets,
    last_session: u32,
    last_uid: u32,
    step: u64,
    events: Vec<Event>,
    /// The world's chance: the monsters' wander steps and rests, the damage.
    chance: fastrand::Rng,
    /// The last action instance (0xB070), counted up per swing as the vSRO
    /// server does (5853 to 5899 over 47 swings) [V capture, peer vSRO].
    last_action: u32,
    /// The chance of a gold pile per kill in per mille, when the bench fixes
    /// it ([`World::fix_gold_drop`]).
    gold_drop: Option<u16>,
    /// The most record bytes one 0x3019 of a group carries ([`World::group`]).
    group_part: usize,
}

impl World {
    /// A world with what is registered in `registrar`. [`World::new`] has all
    /// of the server's.
    pub(crate) fn with(
        registrar: Registrar,
        store: Arc<dyn Store + Send + Sync>,
        refdata: RefData,
        seed: u64,
    ) -> World {
        let mut world = World {
            states: registrar.states(&*store).expect("the store can be read"),
            registrar: Arc::new(registrar),
            saving: Saving::new(store).expect("the store can be read"),
            refdata,
            sessions: BTreeMap::new(),
            clients: Clients::default(),
            shown: Shown::default(),
            players: Players::default(),
            npcs: BTreeMap::new(),
            gates: BTreeMap::new(),
            monsters: BTreeMap::new(),
            walking: BTreeSet::new(),
            ground: BTreeMap::new(),
            placed_in: BTreeMap::new(),
            tickets: Tickets::default(),
            last_session: 0,
            last_uid: 0,
            step: 0,
            events: Vec::new(),
            chance: fastrand::Rng::with_seed(seed),
            last_action: 0,
            gold_drop: None,
            group_part: MAX_BODY,
        };
        world.place_npcs(Layer::SHARED);
        world.place_gates(Layer::SHARED);
        world.started();
        world
    }

    /// The copy `layer` of a world, which is not there yet, gets its NPCs, its gate buildings
    /// and what the modules put in it ([`Registrar::on_open`]).
    pub(crate) fn open(&mut self, layer: Layer) {
        self.place_npcs(layer);
        self.place_gates(layer);
        self.opened(layer);
    }

    /// The copy `layer` of a world, which nobody is in any more, goes with everything in
    /// it ([`Registrar::on_close`]).
    pub(crate) fn close(&mut self, layer: Layer) {
        self.closed(layer);
        self.npcs.retain(|_, npc| npc.position.layer != layer);
        self.gates.retain(|_, gate| gate.position.layer != layer);
        self.ground.retain(|_, item| item.position.layer != layer);
        self.placed_in.retain(|square, _| square.layer() != layer);
        self.refdata.ground.close(layer);
    }

    /// An NPC of the model `ref_id` stands at `position` from now on, for whoever sees that
    /// place; its unique id.
    pub(crate) fn add_npc(&mut self, ref_id: u32, position: Position) -> u32 {
        let uid = self.place(sight::square(position));
        self.npcs.insert(uid, Npc { ref_id, position });
        sight::came_up(self, uid, position);
        uid
    }

    /// It is gone for everyone who saw it.
    pub(crate) fn remove_npc(&mut self, uid: u32) {
        if let Some(npc) = self.npcs.remove(&uid) {
            self.unplace(uid, sight::square(npc.position));
        }
        for session in self.observers(uid) {
            self.hide(session, uid);
        }
    }

    /// Places the NPCs of the nests in `layer` that are awake.
    fn place_npcs(&mut self, layer: Layer) {
        for nest in self.refdata.nests_in(layer).to_vec() {
            if !nest.asleep && self.refdata.is_npc(nest.ref_id) {
                let (ref_id, position) = (nest.ref_id, nest.position.in_layer(layer));
                let uid = self.place(sight::square(position));
                self.npcs.insert(uid, Npc { ref_id, position });
            }
        }
    }

    /// Places the gate buildings that `teleportbuilding.txt` places in `layer`, in the
    /// order of their ref ids, after the rows of `npcpos.txt`, so that the
    /// NPCs keep their unique ids: in a copy of a world those whose teleport point is in that
    /// world, in the layer that all share every one. The file names no heading; a building faces
    /// 0, as the Jangan gate in the vSRO server's records [V capture, peer
    /// vSRO].
    fn place_gates(&mut self, layer: Layer) {
        let table = self.refdata.teleports();
        let world_of = |owner: &i32| {
            let point = table.by_owner_ref.get(owner)?;
            Some(table.info.get(point)?.world)
        };
        let mut placed: Vec<(u32, Position)> = table
            .buildings
            .iter()
            .filter(|(owner, _)| layer == Layer::SHARED || world_of(owner) == layer.world())
            .filter_map(|(owner, building)| {
                let (region, at) = building.place?;
                let position = Position::at(region, at.x, at.y, at.z).in_layer(layer);
                Some((u32::try_from(*owner).ok()?, position))
            })
            .collect();
        placed.sort_by_key(|(ref_id, _)| *ref_id);
        for (ref_id, position) in placed {
            self.add_gate(Gate {
                ref_id,
                position,
                opened: None,
            });
        }
    }

    /// `gate` stands where it says it does, and whoever sees that place is shown it;
    /// its unique id.
    pub(crate) fn add_gate(&mut self, gate: Gate) -> u32 {
        let position = gate.position;
        let uid = self.place(sight::square(position));
        self.gates.insert(uid, gate);
        sight::came_up(self, uid, position);
        uid
    }

    /// It is gone for everyone who saw it.
    pub(crate) fn remove_gate(&mut self, uid: u32) {
        if let Some(gate) = self.gates.remove(&uid) {
            self.unplace(uid, sight::square(gate.position));
        }
        for session in self.observers(uid) {
            self.hide(session, uid);
        }
    }

    /// Places a monster of model `ref_id` at `position`, at its full HP (its
    /// row's times its rarity's factor), as the original does; its unique id,
    /// or `None` when `ref_id` is no monster model.
    pub fn place_monster(&mut self, ref_id: u32, position: Position) -> Option<u32> {
        let mut monster = Monster::new(ref_id, self.refdata.monster(ref_id)?, position);
        monster.new_until = self.step + monster::NEW_STEPS;
        monster.rest_until = monster.new_until + monster::rest(&mut self.chance);
        Some(self.put_monster(monster))
    }

    /// Puts `monster` where it says that it stands; its unique id.
    pub(crate) fn put_monster(&mut self, monster: Monster) -> u32 {
        let uid = self.place(sight::square(monster.position));
        self.monsters.insert(uid, monster);
        uid
    }

    /// Sends monster `uid` walking to `to`, a point in world coordinates, at
    /// `speed`, facing there; the clients that know it are told where (0xB021),
    /// as for a character (4417 of 18164 monster moves carry no start position)
    /// [V capture, peer vSRO]. False when there is no such monster, or if it is rooted.
    pub fn walk_monster(&mut self, uid: u32, to: Point, speed: f32) -> bool {
        if self.rooted(uid) {
            return false;
        }
        let Some(monster) = self.monsters.get_mut(&uid) else {
            return false;
        };
        let from = walk::in_world(monster.position);
        monster.position.heading = walk::heading(from, to);
        monster.walk = Some(Walk {
            from,
            to,
            goal: to,
            speed,
            steps: 0,
            onward: false,
        });
        self.walking.insert(uid);
        self.tell_way(uid, to);
        true
    }

    /// Who sees the monster or companion `uid` is told where it walks to (0xB021).
    pub(crate) fn tell_way(&mut self, uid: u32, to: Point) {
        let (region, local) = walk::in_region(to);
        let answer = MovementResponse {
            unique_id: uid,
            has_destination: true,
            region,
            x: local.x as i32,
            y: local.y as i32,
            z: local.z as i32,
            ..Default::default()
        };
        let observers = self.observers(uid);
        self.broadcast(&observers, Packet::MovementResponse(answer));
    }

    /// Monster `uid` stops where it is. If it was on its way, whoever sees it is
    /// told where that is (0xB023), right before its blow (14 of 14)
    /// [V capture, peer vSRO].
    pub fn halt_monster(&mut self, uid: u32) {
        let monster = self.monsters.get_mut(&uid);
        if let Some(monster) = monster.filter(|m| m.walk.is_some()) {
            monster.position = self.refdata.ground.place(monster.walk, monster.position);
            monster.walk = None;
            self.tell_stop(uid);
        }
    }

    /// Who sees the character, monster or companion `uid` is told where it stopped
    /// (0xB023), or the mount under it.
    pub(crate) fn tell_stop(&mut self, uid: u32) {
        let player = self.players.get(&uid).map(|p| p.character.position);
        let monster = self.monsters.get(&uid).map(|m| m.position);
        let companion = self.companion(uid).map(|c| c.position);
        let Some(at) = player.or(monster).or(companion) else {
            return;
        };
        let stopped = MovementPositionUpdate {
            unique_id: self.mover(uid),
            region: at.region,
            x: at.x,
            y: at.y,
            z: at.z,
            heading: at.heading,
        };
        let observers = self.observers(uid);
        self.broadcast(&observers, Packet::MovementPositionUpdate(stopped));
    }

    /// A unique id for an entity that comes to stand in `square`, for sight.
    pub(crate) fn place(&mut self, square: Square) -> u32 {
        let uid = self.next_uid();
        self.stand_in(square, uid);
        uid
    }

    /// The entity `uid` stands in `square` from here on, for sight.
    pub(crate) fn stand_in(&mut self, square: Square, uid: u32) {
        self.placed_in.entry(square).or_default().push(uid);
    }

    /// The entity `uid` stands in `square` no longer.
    pub(crate) fn unplace(&mut self, uid: u32, square: Square) {
        if let Some(uids) = self.placed_in.get_mut(&square) {
            uids.retain(|placed| *placed != uid);
        }
    }

    /// Moves what walks, `uid`, from the index of square `from` to that of
    /// square `to`.
    pub(crate) fn move_placed(&mut self, uid: u32, from: Square, to: Square) {
        self.unplace(uid, from);
        self.stand_in(to, uid);
    }

    /// How many rows of `npcpos.txt` name neither an NPC nor a monster.
    pub fn skipped_npc_rows(&self) -> usize {
        let known = |id| self.refdata.is_npc(id) || self.refdata.monster(id).is_some();
        let nests = self.refdata.nests.iter();
        nests.filter(|nest| !known(nest.ref_id)).count()
    }

    pub fn monster(&self, uid: u32) -> Option<&Monster> {
        self.monsters.get(&uid)
    }

    pub(crate) fn monster_mut(&mut self, uid: u32) -> Option<&mut Monster> {
        self.monsters.get_mut(&uid)
    }

    /// Puts `item` on the ground; its unique id.
    pub(crate) fn place_ground_item(&mut self, item: GroundItem) -> u32 {
        let uid = self.place(sight::square(item.position));
        self.ground.insert(uid, item);
        uid
    }

    pub(crate) fn remove_ground_item(&mut self, uid: u32) {
        if let Some(item) = self.ground.remove(&uid) {
            self.unplace(uid, sight::square(item.position));
        }
    }

    pub fn ground_items(&self) -> impl Iterator<Item = (u32, &GroundItem)> {
        self.ground.iter().map(|(uid, item)| (*uid, item))
    }

    pub fn ground_item(&self, uid: u32) -> Option<&GroundItem> {
        self.ground.get(&uid)
    }

    /// For the loot.
    pub(crate) fn ground_item_mut(&mut self, uid: u32) -> Option<&mut GroundItem> {
        self.ground.get_mut(&uid)
    }

    pub(crate) fn remove_monster(&mut self, uid: u32) {
        if let Some(m) = self.monsters.remove(&uid) {
            self.unplace(uid, sight::square(m.position));
        }
    }

    /// A kill drops one pile of gold with chance `permille` / 1000, instead
    /// of the measured rule (`features/loot`); the bench's test knob.
    pub fn fix_gold_drop(&mut self, permille: u16) {
        self.gold_drop = Some(permille);
    }

    pub(crate) fn gold_drop(&self) -> Option<u16> {
        self.gold_drop
    }

    /// One 0x3019 of a group carries at most `bytes` of records, so that a
    /// small world sends a group over several; the bench's test knob.
    pub fn limit_group_parts(&mut self, bytes: usize) {
        self.group_part = bytes;
    }

    pub(crate) fn chance(&mut self) -> &mut fastrand::Rng {
        &mut self.chance
    }

    pub(crate) fn next_action(&mut self) -> u32 {
        self.last_action += 1;
        self.last_action
    }

    /// `session`'s client selected `uid`.
    pub(crate) fn select(&mut self, session: SessionId, uid: u32) {
        if let Some(s) = self.sessions.get_mut(&session) {
            s.selected = Some(uid);
        }
    }

    /// What the client of `session` selected last. For the counters of NPCs.
    pub(crate) fn selected(&self, session: SessionId) -> Option<u32> {
        self.sessions.get(&session)?.selected
    }

    /// `session`'s client has nothing selected: its world was reset.
    pub(crate) fn deselect(&mut self, session: SessionId) {
        if let Some(s) = self.sessions.get_mut(&session) {
            s.selected = None;
        }
    }

    /// The sessions whose clients have `uid` selected.
    pub(crate) fn selecting(&self, uid: u32) -> Vec<SessionId> {
        let selects = |(_, s): &(&SessionId, &Session)| s.selected == Some(uid);
        self.sessions
            .iter()
            .filter(selects)
            .map(|(id, _)| *id)
            .collect()
    }

    pub fn monsters(&self) -> impl Iterator<Item = (u32, &Monster)> {
        self.monsters.iter().map(|(uid, monster)| (*uid, monster))
    }

    pub fn npc(&self, uid: u32) -> Option<&Npc> {
        self.npcs.get(&uid)
    }

    pub fn npcs(&self) -> impl Iterator<Item = (u32, &Npc)> {
        self.npcs.iter().map(|(uid, npc)| (*uid, npc))
    }

    pub fn gate(&self, uid: u32) -> Option<&Gate> {
        self.gates.get(&uid)
    }

    pub fn gates(&self) -> impl Iterator<Item = (u32, &Gate)> {
        self.gates.iter().map(|(uid, gate)| (*uid, gate))
    }

    /// The NPCs, monsters, gate buildings and items on the ground standing in
    /// `square`.
    pub(crate) fn placed_in(&self, square: Square) -> &[u32] {
        self.placed_in.get(&square).map_or(&[], Vec::as_slice)
    }

    /// Those in all the squares of `region`.
    pub(crate) fn placed_in_region(&self, region: Region) -> impl Iterator<Item = &u32> {
        let squares = self.placed_in.range(sight::squares(region));
        squares.flat_map(|(_, placed)| placed)
    }

    /// Let `account` in after the gateway checked its password: the returned
    /// token is good for one login as `username`, for [`LOGIN_STEPS`].
    pub fn admit(&mut self, account: AccountId, username: &str) -> Result<u32, NotAdmitted> {
        if let Some(ban) = self.login_barred(account) {
            return Err(NotAdmitted::Banned(ban));
        }
        if self.connected(account) {
            return Err(NotAdmitted::Connected);
        }
        let ticket = Ticket {
            account,
            username: username.to_owned(),
        };
        Ok(self.tickets.issue(ticket, self.step))
    }

    pub fn connect(&mut self) -> SessionId {
        self.last_session += 1;
        let id = SessionId(self.last_session);
        let session = Session {
            phase: Phase::Title,
            since: self.step,
            storage_sent: false,
            selected: None,
        };
        self.sessions.insert(id, session);
        self.clients.add(id);
        id
    }

    /// The client of `session` is gone. The session ends ([`World::disconnect`]), but not
    /// yet if its character is in the game and a module keeps it there
    /// ([`Registrar::on_hang_up`]).
    pub fn hang_up(&mut self, session: SessionId) {
        self.clients.remove(session);
        if self.uid(session).is_ok_and(|uid| self.keep(uid)) {
            self.settle();
        } else {
            self.disconnect(session);
        }
    }

    /// The session ends. The modules hear that its character leaves, it is
    /// written with what they did, whoever was shown it is told it left, and
    /// only then the account is free again.
    pub fn disconnect(&mut self, session: SessionId) {
        self.sessions.remove(&session);
        self.clients.remove(session);
        self.shown.forget(session);
        let gone: Vec<u32> = self
            .players
            .iter()
            .filter(|(_, player)| player.session == session)
            .map(|(uid, _)| *uid)
            .collect();
        for uid in &gone {
            self.players.set_in_game(*uid, false);
            self.leave(*uid);
            self.saving.touch_whole(*uid);
        }
        self.settle();
        for uid in gone {
            self.players.remove(&uid);
            for observer in self.observers(uid) {
                self.hide(observer, uid);
            }
        }
        self.saving.let_go(session);
    }

    /// What the modules registered. The registrar asks them for the world.
    pub(crate) fn registrar(&self) -> Arc<Registrar> {
        Arc::clone(&self.registrar)
    }

    /// Ends an action: what it changed of the characters goes to the store as
    /// one change set ([`crate::persist`]).
    fn settle(&mut self) {
        let rows = self.saving.rows();
        self.registrar.changed(&mut self.states, rows);
        self.saving.settle(&mut self.players);
        for answer in self.saving.work_off() {
            answer(self);
            self.settle();
        }
    }

    /// One action from outside the world's own requests, such as an answer of
    /// the store or an admin command.
    pub(crate) fn act(&mut self, action: impl FnOnce(&mut World)) {
        action(self);
        self.settle();
    }

    /// The orders for the store, in the order to do them. There are none while
    /// the world has the store itself.
    pub fn take_orders(&mut self) -> Vec<Order> {
        self.saving.take_orders()
    }

    /// Hands the store over to whoever does the orders from now on.
    pub fn take_store(&mut self) -> Arc<dyn Store + Send + Sync> {
        self.saving.take_store()
    }

    /// Asks the store, once everything before is written.
    pub(crate) fn ask(&mut self, question: Question) {
        self.saving.ask(question);
    }

    /// Loads `account` for `session`, which waits for it. Then the session is
    /// in the lobby, and `then` is called.
    pub(crate) fn load(
        &mut self,
        session: SessionId,
        account: AccountId,
        then: fn(&mut World, SessionId),
    ) {
        self.enter(session, Phase::Loading(account));
        self.ask(ask_content(account, move |world, characters, storage| {
            // Its client may have left meanwhile.
            if world.phase(session) == Some(Phase::Loading(account)) {
                world.saving.hold(session, account, characters, storage);
                world.enter(session, Phase::Lobby(account));
                then(world, session);
            }
        }));
    }

    /// One client frame, as the transport cut it out of the stream.
    pub fn receive(&mut self, session: SessionId, opcode: u16, body: Bytes) {
        let closed = matches!(self.phase(session), None | Some(Phase::Closed));
        if closed || !self.clients.sent(session, opcode, &body) {
            return;
        }
        let Outcome { answer, rejected } = self.registrar().run(self, session, opcode, &body);
        if let Some(reason) = rejected {
            self.events.push(Event::Rejected {
                session,
                opcode,
                len: body.len(),
                reason,
            });
        }
        if let Some(answer) = answer {
            self.send(session, answer);
        }
        self.settle();
    }

    /// Queue `packet` for `session`. A session that cannot take it any more is
    /// cut off and reported.
    pub fn send(&mut self, session: SessionId, packet: Packet) {
        let (opcode, body) = packet.into_serialize();
        self.push(session, opcode, body);
    }

    /// Queue `packet` for every session in `sessions`, encoded once: the
    /// sessions share its bytes.
    pub(crate) fn broadcast(&mut self, sessions: &[SessionId], packet: Packet) {
        let (opcode, body) = packet.into_serialize();
        for session in sessions {
            self.push(*session, opcode, body.clone());
        }
    }

    /// The NPC, monster or character `uid` says a text of the players' own files, by its `key`.
    /// Whoever sees the speaker reads it in the chat and over its head [F OpenVSRO, e404152d5:
    /// CGObjChar::SendProxyChat].
    pub(crate) fn says(&mut self, uid: u32, key: &str) {
        let hearers = self.observers(uid);
        let line = ChatUpdate::Npc {
            sender_id: uid,
            message: key.to_owned(),
        };
        self.broadcast(&hearers, Packet::ChatUpdate(line));
    }

    fn push(&mut self, session: SessionId, opcode: u16, body: Bytes) {
        if self.clients.push(session, Frame { opcode, body }).is_err() {
            self.events.push(Event::Overflowed(session));
        }
    }

    /// Shows the character `uid` to `session` with `spawn`, unless its client
    /// knows it already: a second spawn of an id it knows asserts in the
    /// original client, and so does any frame about one it does not
    /// [V original handler].
    pub(crate) fn show(&mut self, session: SessionId, uid: u32, spawn: Packet) {
        if self.sessions.contains_key(&session) && self.shown.show(session, uid) {
            self.send(session, spawn);
        }
    }

    /// Shows `session` the entities of `records` (uid and spawn record) that
    /// its client does not know yet, as one group (0x3017, 0x3019, 0x3018).
    pub(crate) fn show_group(&mut self, session: SessionId, records: Vec<(u32, Bytes)>) {
        if !self.sessions.contains_key(&session) {
            return;
        }
        let new: Vec<Bytes> = records
            .into_iter()
            .filter(|(uid, _)| self.shown.show(session, *uid))
            .map(|(_, record)| record)
            .collect();
        self.group(session, GROUP_SPAWN, new);
    }

    /// Takes the entities `uids` back from `session`, those it was shown, as
    /// one group.
    pub(crate) fn hide_group(&mut self, session: SessionId, uids: Vec<u32>) {
        let gone = uids.into_iter();
        let gone = gone.filter(|uid| self.shown.hide(session, *uid));
        let records = gone
            .map(|uid| Bytes::copy_from_slice(&uid.to_le_bytes()))
            .collect();
        self.group(session, GROUP_DESPAWN, records);
    }

    /// A group: its kind and count (0x3017), its records, and its end
    /// (0x3018). The vSRO server sent every group's records in one 0x3019
    /// (2161 of 2161 captured groups) [V capture, peer vSRO], and so does this
    /// server while they fit one frame. Past that it splits them at record
    /// boundaries over several 0x3019, which the original client joins
    /// [V original handler]; what the vSRO server does then, no capture shows
    /// [U]. Before, such a group ended the simulation thread at the frame's
    /// size limit.
    fn group(&mut self, session: SessionId, kind: u8, records: Vec<Bytes>) {
        if records.is_empty() {
            return;
        }
        let count = u16::try_from(records.len()).expect("a group counts in u16");
        let begin = GroupEntitySpawnBegin { kind, count };
        self.send(session, Packet::GroupEntitySpawnBegin(begin));
        let mut part = BytesMut::new();
        for record in records {
            if !part.is_empty() && part.len() + record.len() > self.group_part {
                let data = GroupEntitySpawnData {
                    raw: part.split().freeze(),
                };
                self.send(session, Packet::GroupEntitySpawnData(data));
            }
            part.extend_from_slice(&record);
        }
        let data = GroupEntitySpawnData { raw: part.freeze() };
        self.send(session, Packet::GroupEntitySpawnData(data));
        self.send(session, Packet::GroupEntitySpawnEnd(GroupEntitySpawnEnd));
    }

    /// The entities `session`'s client was shown that are NPCs, monsters,
    /// companions, gate buildings, doors, items or what skills left on the ground.
    pub(crate) fn shown_placed(&self, session: SessionId) -> Vec<u32> {
        let placed = |uid: &u32| {
            self.npcs.contains_key(uid)
                || self.monsters.contains_key(uid)
                || self.companion(*uid).is_some()
                || self.skill_object(*uid).is_some()
                || self.door(*uid).is_some()
                || self.gates.contains_key(uid)
                || self.ground.contains_key(uid)
        };
        self.shown.known(session).filter(placed).collect()
    }

    /// Whether `session`'s client was shown the character `uid`.
    pub(crate) fn knows(&self, session: SessionId, uid: u32) -> bool {
        self.shown.knows(session, uid)
    }

    /// Takes the character `uid` back from `session` (0x3016), if it was shown.
    pub(crate) fn hide(&mut self, session: SessionId, uid: u32) {
        if self.shown.hide(session, uid) {
            let gone = SingleEntityDespawn { unique_id: uid };
            self.send(session, Packet::SingleEntityDespawn(gone));
        }
    }

    /// The sessions whose clients know the character `uid`: its own and those
    /// it was shown to.
    pub(crate) fn observers(&self, uid: u32) -> Vec<SessionId> {
        let own = self.players.get(&uid).map(|p| p.session);
        let own = own.filter(|session| self.sessions.contains_key(session));
        own.into_iter().chain(self.shown.observers(uid)).collect()
    }

    /// Advance the world by one step of [`crate::tick::STEP`]: in each
    /// [`Stage`] first what is called here, then the modules' timers.
    pub fn step(&mut self) {
        self.step_in_parts(|_| ());
    }

    /// [`World::step`], which tells `done` after each part of the step which one it was:
    /// for whoever measures them.
    pub fn step_in_parts(&mut self, mut done: impl FnMut(Part)) {
        self.step += 1;
        let (mut crossed, mut stopped) = (Vec::new(), Vec::new());
        let mut entered = Vec::new();
        for (uid, going, at) in self.players.walks_mut() {
            let (walk, from) = (*going, *at);
            if walk::advance(going, at) {
                stopped.push(*uid);
            }
            let to = *at;
            if sight::square(to) != sight::square(from) {
                crossed.push(*uid);
            }
            let zone = walk.and_then(|walk| self.refdata.ground.entered(walk, from, to));
            entered.extend(zone.map(|zone| (*uid, zone.to_owned())));
        }
        done(Part::Own("characters walk"));
        sight::update(self, &crossed);
        done(Part::Own("sight of the characters"));
        let mut crossed = Vec::new();
        self.walking.retain(|uid| {
            let Some(monster) = self.monsters.get_mut(uid) else {
                return false;
            };
            let from = sight::square(monster.position);
            if walk::advance(&mut monster.walk, &mut monster.position) {
                stopped.push(*uid);
            }
            if sight::square(monster.position) != from {
                crossed.push((*uid, from));
            }
            monster.walk.is_some()
        });
        done(Part::Own("monsters walk"));
        sight::walkers_crossed(self, crossed);
        done(Part::Own("sight of the monsters"));
        for uid in stopped {
            self.tell_stop(uid);
        }
        for (uid, zone) in entered {
            self.walked_into(uid, &zone);
        }
        done(Part::Own("walks end"));
        self.run_timers(Stage::Movement, &mut done);
        self.run_timers(Stage::Combat, &mut done);
        self.run_timers(Stage::World, &mut done);
        self.run_timers(Stage::Timers, &mut done);
        self.run_timers(Stage::Ai, &mut done);
        let late = |s: &Session| s.phase == Phase::Title && self.step - s.since >= LOGIN_STEPS;
        let late: Vec<SessionId> = self
            .sessions
            .iter()
            .filter(|(_, s)| late(s))
            .map(|(id, _)| *id)
            .collect();
        for session in late {
            self.enter(session, Phase::Closed);
        }
        done(Part::Own("late logins"));
        self.run_timers(Stage::Deadlines, &mut done);
        self.saving.snapshot(self.step, &self.players);
        done(Part::Own("snapshot"));
        self.settle();
        done(Part::Own("settle"));
        self.end_sessions();
        done(Part::Own("sessions end"));
    }

    /// The sessions without a client end whose character is not in the game any more: its
    /// time there was up, or it went to a place that no client loads for it.
    fn end_sessions(&mut self) {
        let in_game = |s: &Session| matches!(s.phase, Phase::Game { .. });
        let over = |id: &SessionId, s: &Session| !in_game(s) && !self.clients.has(*id);
        let sessions = self.sessions.iter().filter(|(id, s)| over(id, s));
        let sessions: Vec<SessionId> = sessions.map(|(id, _)| *id).collect();
        for session in sessions {
            self.disconnect(session);
        }
    }

    /// The sessions with frames to send ([`World::take_frames`]).
    pub fn waiting(&self) -> Vec<SessionId> {
        self.clients.waiting()
    }

    /// The frames `session` has to send, oldest first.
    pub fn take_frames(&mut self, session: SessionId) -> Vec<Frame> {
        self.clients.take(session)
    }

    pub fn take_events(&mut self) -> Vec<Event> {
        std::mem::take(&mut self.events)
    }

    pub fn phase(&self, session: SessionId) -> Option<Phase> {
        self.sessions.get(&session).map(|s| s.phase)
    }

    /// What the module that registered `S` keeps ([`Registrar::state`]).
    pub(crate) fn state<S: 'static>(&self) -> &S {
        self.states.get()
    }

    pub(crate) fn state_mut<S: 'static>(&mut self) -> &mut S {
        self.states.get_mut()
    }

    /// The character `session` plays, if it is in the game. For every handler
    /// that acts for a character.
    pub(crate) fn uid(&self, session: SessionId) -> Result<u32, Reason> {
        match self.phase(session) {
            Some(Phase::Game { uid, .. }) => Ok(uid),
            _ => Err(Reason::NotHandled),
        }
    }

    /// The session that plays the character `uid`, if it is in the game: the
    /// way back from [`World::uid`]. A teleport loads the character anew under
    /// another uid, and no uid is given twice. For the logout.
    pub(crate) fn session_of(&self, uid: u32) -> Option<SessionId> {
        let session = self.players.get(&uid)?.session;
        self.uid(session).is_ok().then_some(session)
    }

    /// The JID of the character `uid`, in the game: its account's id, as its own
    /// record tells its client (`features/travel`). The captured JIDs are the
    /// peer's small account numbers [V capture, peer vSRO]. For the party and
    /// the loot.
    pub(crate) fn jid(&self, uid: u32) -> Option<u32> {
        match self.phase(self.session_of(uid)?)? {
            Phase::Game { account, .. } => Some(account.0),
            _ => None,
        }
    }

    /// The step on which the character `uid`'s own one-second timer fires for
    /// the `beats`th time from now. For the logout and the alchemy.
    pub(crate) fn beat_after(&self, uid: u32, beats: u8) -> u64 {
        let player = self.players.get(&uid);
        let started = player.expect("a character in the game has a player").beat;
        let last = self.step - (self.step - started) % STEPS_PER_SECOND;
        last + u64::from(beats) * STEPS_PER_SECOND
    }

    pub(crate) fn enter(&mut self, session: SessionId, phase: Phase) {
        let Some(s) = self.sessions.get_mut(&session) else {
            return;
        };
        let earlier = std::mem::replace(&mut s.phase, phase);
        for (phase, in_game) in [(earlier, false), (phase, true)] {
            if let Phase::Game { uid, .. } = phase {
                self.players.set_in_game(uid, in_game);
            }
        }
        if phase == Phase::Closed {
            self.events.push(Event::Closed(session));
        }
    }

    pub(crate) fn take_ticket(&mut self, token: u32) -> Option<Ticket> {
        self.tickets.take(token, self.step)
    }

    /// The characters of `session`'s account as the store has them, in the
    /// order the lobby lists them.
    pub(crate) fn characters(&self, session: SessionId) -> impl Iterator<Item = &Character> {
        self.saving.characters(session)
    }

    /// Gives the account of `session`, which is in the lobby, a new character.
    pub(crate) fn add_character(&mut self, session: SessionId, character: Character) {
        self.saving.add_character(session, character);
    }

    /// Takes `character` from `account` for good, after the modules are told
    /// ([`Registrar::on_erase`]). The account is not connected.
    pub(crate) fn erase_character(&mut self, account: AccountId, character: &Character) {
        self.erased(character);
        self.saving.erase_character(account, character);
    }

    /// The id of the character of that name, in the game or not. Capitals make
    /// no other name, and one that is deleted has its name until it is erased.
    pub(crate) fn character_named(&self, name: &str) -> Option<u32> {
        self.saving.character_named(name)
    }

    /// Whether the client of `session` was sent the storage of its account. For
    /// the operations on it.
    pub(crate) fn storage_sent(&self, session: SessionId) -> bool {
        self.sessions.get(&session).is_some_and(|s| s.storage_sent)
    }

    /// The storage of `session`'s account, if its client was not sent it yet
    /// in this session; from then on it counts as sent.
    pub(crate) fn storage_to_send(&mut self, session: SessionId) -> Option<Storage> {
        let s = self.sessions.get_mut(&session)?;
        if std::mem::replace(&mut s.storage_sent, true) {
            return None;
        }
        self.saving.storage(session).cloned()
    }

    /// The characters in the game, by unique id.
    pub fn players(&self) -> impl Iterator<Item = (u32, &Player)> {
        self.players.in_game()
    }

    /// The characters in the game that are in `square`, with their sessions.
    pub(crate) fn players_in(&self, square: Square) -> impl Iterator<Item = (u32, SessionId)> + '_ {
        self.players.in_square(square)
    }

    /// The square that others see the character `uid` in, if it is in the game.
    pub(crate) fn seen_in(&self, uid: u32) -> Option<Square> {
        self.players.seen_in(uid)
    }

    /// The characters in the game, each after its square and in the order of these.
    pub(crate) fn players_by_square(&self) -> impl Iterator<Item = (Square, u32)> + '_ {
        self.players.by_square()
    }

    /// The character `uid` is somewhere else, for those who look around. For sight.
    pub(crate) fn player_moved(&mut self, uid: u32) {
        self.players.moved(uid);
    }

    pub fn player(&self, uid: u32) -> Option<&Player> {
        self.players.get(&uid)
    }

    /// The character with the id `character` in the store, with its unique id, if it is in
    /// the game.
    pub(crate) fn player_of(&self, character: u32) -> Option<(u32, &Player)> {
        let found = self.players.of(character);
        found.filter(|(_, player)| self.uid(player.session).is_ok())
    }

    /// [`World::player_of`] the name `name`. Capitals make no other name.
    pub(crate) fn player_named(&self, name: &str) -> Option<(u32, &Player)> {
        self.player_of(self.character_named(name)?)
    }

    /// The characters in `layer`, by unique id, those too whose clients still load it.
    pub(crate) fn characters_in(&self, layer: Layer) -> Vec<u32> {
        let all = self.players.iter();
        let here = all.filter(|(_, p)| p.character.position.layer == layer);
        here.map(|(uid, _)| *uid).collect()
    }

    /// The one way to change a character: it is written when the action ends,
    /// if it changed ([`crate::persist`]).
    pub(crate) fn player_mut(&mut self, uid: u32) -> Option<&mut Player> {
        self.saving.touch(uid);
        self.players.get_mut(&uid)
    }

    /// The HP and MP of a character, to change these alone: that is cheaper than
    /// [`World::player_mut`], after which its boosts are counted anew.
    pub(crate) fn vitals_mut(&mut self, uid: u32) -> Option<(&mut u32, &mut u32)> {
        self.saving.touch(uid);
        self.players.vitals_mut(&uid)
    }

    /// [`Players::kept_boosts`]
    pub(crate) fn kept_boosts(
        &self,
        uid: u32,
        count: impl Fn(&Character) -> Boosts,
    ) -> Option<Boosts> {
        self.players.kept_boosts(uid, count)
    }

    /// The storage of the account that plays the character `uid`.
    pub(crate) fn storage(&self, uid: u32) -> Option<&Storage> {
        self.saving.storage(self.players.get(&uid)?.session)
    }

    /// The one way to change a storage. What changed of it goes into the same
    /// change set as what the action changed of characters.
    pub(crate) fn storage_mut(&mut self, uid: u32) -> Option<&mut Storage> {
        self.saving.storage_mut(self.players.get(&uid)?.session)
    }

    /// The next number of the kind `name`, from 1 on. None is given twice, by
    /// a later server on the same store neither.
    pub(crate) fn next_number(&mut self, name: &str) -> u32 {
        self.saving.next_number(name)
    }

    /// Gives `item` its serial number now, if it is new. One that a character or an
    /// account has gets it when the action ends, but nobody looks into what a module
    /// keeps.
    pub(crate) fn number(&mut self, item: &mut Item) {
        self.saving.number(item);
    }

    /// Writes into the item log that `item` goes from the first of the two
    /// characters to the second or the other way, `None` standing for the ground:
    /// `operation` is the original's number of the deed, which the first one did.
    /// The line is written with what the action changes. A new item gets its
    /// serial number here.
    pub(crate) fn log_item(&mut self, operation: u8, who: (u32, Option<u32>), item: &mut Item) {
        self.saving.number(item);
        let what = (item.serial, item.ref_id, item.count.into());
        self.log_passed(operation, who, 0, what);
    }

    /// [`World::log_item`] for gold.
    pub(crate) fn log_gold(&mut self, operation: u8, who: (u32, Option<u32>), gold: u64) {
        self.log_passed(operation, who, 0, (0, 0, gold));
    }

    /// [`World::log_item`] between the character `uid` and the guild `guild`, for a
    /// deed that can have a number of ours.
    pub(crate) fn log_item_of_guild(
        &mut self,
        operation: u8,
        (uid, guild): (u32, u32),
        item: &mut Item,
    ) {
        self.saving.number(item);
        let what = (item.serial, item.ref_id, item.count.into());
        self.log_passed(operation, (uid, None), guild, what);
    }

    /// [`World::log_item_of_guild`] for gold.
    pub(crate) fn log_gold_of_guild(&mut self, operation: u8, (uid, guild): (u32, u32), gold: u64) {
        self.log_passed(operation, (uid, None), guild, (0, 0, gold));
    }

    fn log_passed(
        &mut self,
        operation: u8,
        who: (u32, Option<u32>),
        guild: u32,
        (serial, ref_id, amount): (u64, u32, u64),
    ) {
        let id = |uid| self.players.get(&uid).expect("it is there").character.id;
        self.saving.log(Passed {
            operation,
            character: id(who.0),
            other: who.1.map_or(0, id),
            serial,
            ref_id,
            amount,
            guild,
        });
    }

    pub(crate) fn add_player(&mut self, uid: u32, player: Player) {
        self.saving.touch(uid);
        self.players.insert(uid, player);
    }

    pub(crate) fn remove_player(&mut self, uid: u32) -> Option<Player> {
        self.players.remove(&uid)
    }

    /// The ids `session`'s client was shown and still knows.
    pub(crate) fn known(&self, session: SessionId) -> Vec<u32> {
        self.shown.known(session).collect()
    }

    /// Characters in the game.
    pub fn online(&self) -> usize {
        let in_game = |s: &&Session| matches!(s.phase, Phase::Game { .. });
        self.sessions.values().filter(in_game).count()
    }

    /// Whether `account` is in the world: from its login on until its session
    /// has ended and its character is written. A session that lost its client
    /// or has logged out still has its character here until then.
    pub(crate) fn connected(&self, account: AccountId) -> bool {
        let loading = |s: &Session| s.phase == Phase::Loading(account);
        self.session_on(account).is_some() || self.sessions.values().any(loading)
    }

    /// The session that is logged in to `account`. For the penalties, the goods with the
    /// merchant and the loot.
    pub(crate) fn session_on(&self, account: AccountId) -> Option<SessionId> {
        self.saving.holder(account)
    }

    pub(crate) fn refdata(&self) -> &RefData {
        &self.refdata
    }

    /// Nobody comes onto the structure at the place `id` of a fortress any more, or everybody
    /// does again.
    pub(crate) fn shut_structure(&mut self, id: u32, is_shut: bool) {
        self.refdata.shut_structure(id, is_shut);
    }

    /// Nobody in `layer` comes onto the object `name` of the map any more, or everybody does
    /// again ([`Ground::shut`]).
    ///
    /// [`Ground::shut`]: crate::ground::Ground::shut
    pub(crate) fn shut_object(&mut self, layer: Layer, name: &str, is_shut: bool) {
        self.refdata.ground.shut(layer, name, is_shut);
    }

    /// Steps since the world started.
    pub fn steps(&self) -> u64 {
        self.step
    }

    /// A unique id for a new entity.
    pub(crate) fn next_uid(&mut self) -> u32 {
        self.last_uid += 1;
        self.last_uid
    }

    pub(crate) fn report(&mut self, event: Event) {
        self.events.push(event);
    }
}

pub(crate) fn reason_of(verdict: Verdict) -> Reason {
    match verdict {
        Verdict::Unwired => Reason::UnknownOpcode,
        _ => Reason::DecodeError,
    }
}
