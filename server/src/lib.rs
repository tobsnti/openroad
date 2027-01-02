//! The OpenRoad game server (ADR 0013).
//!
//! Idea: one owner for the whole world. A connection only frames bytes and
//! judges them strictly (`packets::judge`); the [`world`] turns the requests it
//! accepts into answers, as the single writer of all game state; and every
//! session drains its answers from a bounded queue ([`outbox`]), so a peer
//! that cannot keep up is cut off instead of buffered without end. A module
//! registers the client's requests it acts on with the [`registrar`], and
//! [`features`] lists the modules. Tests drive the same world in-process,
//! without sockets, one step at a time ([`tick`]).

mod ammo;
mod arena;
pub mod blue;
mod boosts;
pub mod budget;
mod busy;
mod casting;
pub mod clock;
mod companion;
mod door;
pub mod drops;
mod durability;
mod features;
mod filter;
mod gameworld;
pub mod gateway;
pub mod ground;
mod held;
pub mod layer;
pub mod monster;
mod mount;
mod names;
pub mod nest;
pub mod original;
pub mod outbox;
mod outfit;
pub mod output;
pub mod persist;
pub mod pg_store;
pub mod placed;
mod players;
mod question;
pub mod quests;
pub mod refdata;
mod registrar;
pub mod runtime;
mod sets;
mod shown;
mod sight;
mod skill_object;
mod spirit;
pub mod store;
mod talk;
pub mod tick;
mod ticket;
mod timetable;
pub mod transport;
mod trigger;
mod tsv;
mod values;
mod waits;
pub mod walk;
mod watchdog;
pub mod wirelog;
pub mod world;

/// What the program needs of the features for its database, its admin commands
/// and fixtures.
pub use features::arena::api::{
    hurry_arena, hurry_flag_war, open_arena, open_flag_war, team_in_match,
};
pub use features::berserk::api::set_level as set_berserk_level;
pub use features::chat::api::{announce, have_say};
pub use features::combat::api::{kill, play_scene};
pub use features::festival::api::{festivals, hold as hold_festival, Held};
pub use features::gm::api::set_level as set_gm_level;
pub use features::hunt::api::fulfil as fulfil_mission;
pub use features::mall::api::grant as grant_silk;
pub use features::migrations;
pub use features::penalty::api::{punish, Penalty};
pub use features::progress::api::grant_exp;
pub use features::siege::api::{
    apply as apply_for_war, begin as begin_war, end as end_war, forbid_greeting,
    give as give_fortress, set_plan as set_war_plan, take_applications, take_taxes,
    Plan as WarPlan,
};
pub use features::travel::api::start_teleport;
