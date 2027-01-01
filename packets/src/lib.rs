use std::io::Error;
use std::string::{FromUtf16Error, FromUtf8Error};

#[cfg(feature = "bevy")]
use bevy::prelude::{Commands, MessageReader, PreUpdate};
use bytes::Bytes;
use thiserror::Error;

use sro_macro::error::SerializationError;

use crate::agent::prelude::*;
use crate::gateway::*;
use crate::global::*;
use crate::login::*;

pub mod agent;
pub mod date;
pub mod gateway;
pub mod global;
#[macro_use]
pub mod identity;
pub mod judge;
pub mod login;
pub mod region;

pub use identity::{C2s, S2c, SubKind};

/// The derive every packet type carries. With the `bevy` feature (the default,
/// what the client builds) it is bevy's `Message`, so each type is an ECS
/// message; without it, a derive that emits nothing — a server or a tool gets
/// the same types without pulling in bevy.
#[cfg(feature = "bevy")]
pub use bevy::prelude::Message;
#[cfg(not(feature = "bevy"))]
pub use sro_macro_derive::NoMessage as Message;

#[cfg(feature = "bevy")]
use bevy::log::trace;
#[cfg(not(feature = "bevy"))]
macro_rules! trace {
    ($($arg:tt)*) => {};
}

#[derive(Error, Debug)]
pub enum PacketError {
    #[error("The opcode '{0:#X}' was not recognized")]
    UnknownOpcode(u16),
    #[error("Could not (de)serialize a packet because of: {0}")]
    SerializationError(#[from] SerializationError),
}

impl From<Error> for PacketError {
    fn from(io_err: Error) -> Self {
        PacketError::SerializationError(SerializationError::from(io_err))
    }
}

impl From<FromUtf8Error> for PacketError {
    fn from(utf8_error: FromUtf8Error) -> Self {
        PacketError::SerializationError(SerializationError::from(utf8_error))
    }
}

impl From<FromUtf16Error> for PacketError {
    fn from(utf16_error: FromUtf16Error) -> Self {
        PacketError::SerializationError(SerializationError::from(utf16_error))
    }
}

/// Builds the `Packet` enum and its wiring from three lists: every type that is
/// a packet, the opcodes that can be **decoded** into one, and the opcodes a
/// packet is **encoded** onto. For almost every opcode the three agree; the
/// exception is below in [`packets`].
macro_rules! packets_impl {
    (
        all: [ $($name:ident),* $(,)? ],
        decode: [ $($de_opcode:literal => $de_name:ident),* $(,)? ],
        encode: [ $($en_opcode:literal => $en_name:ident),* $(,)? ]
    ) => {
        #[derive(Message, Clone)]
        pub enum Packet {
            $($name($name)),*
        }

        impl Packet {
            pub fn deserialize(opcode: u16, data: Bytes) -> Result<Packet, PacketError> {
                match opcode {
                    $($de_opcode => Ok(Packet::$de_name(data.try_into()?)),)*
                    _ => {
                        trace!("unparsable packet body: {:X}", data);
                        Err(PacketError::UnknownOpcode(opcode))
                    }
                }
            }

            pub fn into_serialize(self) -> (u16, Bytes) {
                match self {
                    $(Packet::$en_name(data) => ($en_opcode, data.into()),)*
                }
            }
        }

        $(
            impl From<$name> for Packet {
                fn from(other: $name) -> Self {
                    Packet::$name(other)
                }
            }
        )*

        #[cfg(feature = "bevy")]
        /// Re-sends every received [`Packet`] as its own typed message, the
        /// one handlers read. A single system for all opcodes: one per opcode
        /// (~250) each re-read the whole packet stream every frame, ~0.4 ms
        /// per frame plus the scheduling of ~250 mostly idle systems (chrome
        /// trace of 2026-10-05). The typed messages land when `PreUpdate`'s
        /// commands apply, before any `Update` handler runs.
        pub fn dispatch_net_events(mut r: MessageReader<Packet>, mut commands: Commands) {
            for packet in r.read() {
                match packet {
                    $(Packet::$name(data) => {
                        commands.write_message(data.clone());
                    })*
                }
            }
        }

        #[cfg(feature = "bevy")]
        pub trait NetworkExt {
            fn add_network_events(&mut self) -> &mut Self;
        }

        #[cfg(feature = "bevy")]
        impl NetworkExt for bevy::app::App {
            fn add_network_events(&mut self) -> &mut Self {
                self.add_message::<Packet>();
                $(
                    self.add_message::<$name>();
                )*
                self.add_systems(PreUpdate, dispatch_net_events);
                self
            }
        }

    }
}

/// The opcode registry. `0x…  => Type` binds one type to one opcode and travels
/// both ways through it, which is what almost every opcode does — including the
/// ones that travel in both directions with the **same** body (such as `0x2001`,
/// `0x2113`) and the ones whose direction contradicts their range (such as
/// `0x6005`).
///
/// A row carries columns, `0x…  => Type { c2s, rate: Chat }`: which side sends
/// the packet, and what else holds for its opcode. They become a trait of the
/// type ([`identity`]) and change nothing about decoding or encoding. A row
/// without columns is valid, but its type has no direction.
///
/// Two optional sections carry the one case that cannot work that way — an
/// opcode whose two directions have **different bodies**:
///
/// The registry below then reads, after its ordinary entries:
///
/// ```text
///     ;
///     inbound  { 0x3091 => EmoteUpdate { s2c } }       // decoded and encoded
///     outbound { 0x3091 => EmoteRequest { c2s, … } }   // encoded only
/// ```
///
/// `inbound` is what arrives, so it must be decodable; `outbound` is only ever
/// built by us, so binding it for decoding too is what would make the client
/// read an incoming frame with the wrong body. The same opcode may appear in
/// both sections, once per direction. Their rows carry columns, too.
///
/// The two sections are **one** optional group behind a single `;`, and they
/// come in this order. A direction with nothing in it is written as an empty
/// `inbound { }` rather than left out — macro_rules matches the rule as a
/// whole, and two separately-optional sections would each have needed their
/// own `;`, which is not how the registry below reads.
macro_rules! packets {
    (
        $($opcode:literal => $name:ident $({ $($columns:tt)* })?),* $(,)?
        $(; inbound { $($in_opcode:literal => $in_name:ident $({ $($in_columns:tt)* })?),* $(,)? }
           outbound { $($out_opcode:literal => $out_name:ident $({ $($out_columns:tt)* })?),* $(,)? })?
    ) => {
        packets_impl! {
            all: [
                $($name,)*
                $($($in_name,)* $($out_name,)*)?
            ],
            decode: [
                $($opcode => $name,)*
                $($($in_opcode => $in_name,)*)?
            ],
            encode: [
                $($opcode => $name,)*
                $($($in_opcode => $in_name,)* $($out_opcode => $out_name,)*)?
            ]
        }

        $($(identity! { $opcode => $name { $($columns)* } })?)*
        $(
            $($(identity! { $in_opcode => $in_name { $($in_columns)* } })?)*
            $($(identity! { $out_opcode => $out_name { $($out_columns)* } })?)*
        )?
    }
}

// COUNTING RULE for this table — four planning docs once quoted four different
// "wired opcodes" numbers (85 / 67 / 171 / 176). They were not four measures but
// four undated snapshots of ONE number, the **distinct opcodes**. State the date
// with it, or the next reader re-derives the same confusion.
//
// `python3 scripts/check_opcode_ledger.py` prints the number and is the authority
// a doc should cite. Do not write the total into prose anywhere: since #638 the
// ledger deliberately carries no hand-maintained count and the gate rejects one
// coming back. A grep for the rows miscounts: an opcode whose two directions
// carry different bodies has TWO entries and is still ONE wired opcode.
//
// It counts BOTH directions. The first column of a row says which one it is. An
// opcode that carries traffic both ways counts for each, so the two directions
// add up to more than the total.

packets! {
    // First packet on every connection, both directions: a u16-length-prefixed
    // module name (docs/protocol/opcodes.md). The client announces "SR_Client"
    // (sro_client.exe 004ce8c0:16-27); the server answers with its own name,
    // which the original matches against GatewayServer/AgentServer/
    // DownloadServer (004ce9d0:62,91,138) -> ModuleIdentification::peer_kind().
    0x2001 => ModuleIdentification {
        both, evidence: "captured: 176 c2s, 243 s2c", service: All, rate: Rare, filter: Free
    },
    0x2002 => KeepAlive { c2s, service: All, rate: Rare, filter: Free },
    // The client's installation GUID, sent once after the world join. Named by
    // us; see the type — no dispatch table on either side carries this opcode.
    0x4000 => ClientIdentity { c2s, evidence: "captured: 201 frames, all c2s", rate: Rare },
    // XTrap anti-cheat challenge/response — one opcode, both directions, 1026
    // bytes each way: u8 kind, u8 sub, u8[0x400] (sro_client.exe 00842ff0:44-89,
    // docs/net-misc-0x2113.md). The original parses that framing inline in its
    // receive loop; the 1024-byte blob stays opaque, so the body is kept whole and
    // kind()/sub() expose the two header bytes. XTrapIdentification::stub_reply()
    // builds the one outbound shape we have. Nothing sends it — an auto-reply is
    // non-original behaviour and needs a config flag plus a live-session test.
    0x2113 => XTrapIdentification {
        both, evidence: "built by the original client, captured s2c", rate: Rare
    },
    // vSRO sends these two only as a 0x600D multi-part, 170 of 170 frames each
    // [V capture, peer vSRO]; the local test servers send them bare.
    0x2005 => GlobalStateUpdate {
        s2c, evidence: "captured: over 2,000 frames, all s2c", service: All, massive: true
    },
    0x6005 => GlobalStateRequest {
        s2c, evidence: "captured: over 2,000 frames, all s2c", service: All, massive: true
    },
    0x6102 => LoginRequest { c2s, service: Gateway, rate: Rare },
    0xA102 => LoginResponse { s2c, service: Gateway },
    0x6323 => LoginCaptchaConfirmRequest { c2s, service: Gateway, rate: Rare },
    0xA323 => LoginCaptchaConfirmResponse { s2c, service: Gateway },
    0x2322 => LoginCaptchaChallenge {
        s2c, evidence: "captured: over 500 frames, all s2c", service: Gateway
    },

    // The original launcher's version check and news request, which OpenRoad's
    // own client does not send (it uses an SV.T preflight). Modelled so a proxy
    // or test peer can read a real client's request and answer it. The launcher
    // blocks on 0xA104: with a dead notice service it never offers Start.
    0x6100 => PatchRequest { c2s, service: Gateway, rate: Rare },
    0xA100 => PatchResponse { s2c, service: Gateway, massive: true },
    0x6104 => NoticeRequest { c2s, service: Gateway, rate: Rare },
    0xA104 => NoticeResponse { s2c, service: Gateway, massive: true },

    0x6101 => ShardListRequest { c2s, service: Gateway, rate: Rare },
    0xA101 => ShardListResponse { s2c, service: Gateway },
    0x6106 => ShardListPingRequest { c2s, service: Gateway, rate: Rare },
    0xA106 => ShardListPingResponse { s2c, service: Gateway },


    0x6103 => AgentLoginRequest { c2s, rate: Rare },
    0xA103 => AgentLoginResponse { s2c },
    0x7007 => CharacterSelectionActionRequest { c2s, rate: Rare },
    0xB007 => CharacterSelectionActionResponse { s2c },
    0x7001 => CharacterJoinRequest { c2s, rate: Rare },
    0xB001 => CharacterJoinResponse { s2c },

    // Post-join ingame packets (see agent/ingame.rs).
    0x34A5 => CharacterDataBegin { s2c },
    0x3013 => CharacterDataBody { s2c },
    0x34A6 => CharacterDataEnd { s2c },
    0x3020 => CelestialPosition { s2c },
    0x3027 => CelestialUpdate { s2c },
    // The real-world server clock (packed u32), pushed every ~10 min — a
    // different thing from the in-game time-of-day above.
    0x34BE => ServerTime { s2c },
    0x3012 => GameReady { c2s, evidence: "captured from the original client", rate: Rare },

    // Group entity spawn/despawn (remote players, NPCs, monsters, item drops).
    // Note: 0x3018 is the (empty) End marker and 0x3019 carries the data — the
    // opposite of some server docs, confirmed against a live capture.
    0x3017 => GroupEntitySpawnBegin { s2c },
    0x3018 => GroupEntitySpawnEnd { s2c },
    0x3019 => GroupEntitySpawnData { s2c },
    0x3015 => SingleEntitySpawn { s2c },
    0x3016 => SingleEntityDespawn { s2c },

    // Movement.
    0x7021 => MovementRequest { c2s, rate: Movement },
    0xB021 => MovementResponse { s2c },
    0xB023 => MovementPositionUpdate { s2c },
    0x3028 => EntityPositionUpdate { s2c },
    0x7023 => MovementStopRequest { c2s, rate: Movement },
    // Turn-in-place, both halves. 0xB024 comes from the original's parser
    // (u32 uid + u16 angle); 0x7024 is the bare heading the client reports
    // while it turns, measured on 80 original-client frames.
    0xB024 => MovementAngleResponse { s2c },
    0x7024 => MovementAngleRequest { c2s, rate: Movement },
    // The client's own settings sent back to the server after GameReady —
    // quickslot bar and auto-potion. Kind-discriminated; kind 2 stays raw.
    0x7158 => ClientSettingsSave { c2s, rate: Action },
    0x30D0 => EntitySpeedUpdate { s2c },
    0x3200 => EntityHwanSpeedUpdate { s2c },
    0x3201 => AmmoLeft { s2c },
    0x30BF => EntityStateUpdate { s2c },
    0x3054 => EntityLevelUp { s2c },

    // Server notice push (unique spawned/killed). Subtype 5 is capture-verified
    // from packet_dump/0x300c.log; other subtypes keep their bytes.
    0x300C => NoticeUpdate { s2c },

    // Entity events (docs/net-entity-events-0x3011.md). Only the two with
    // evidence are wired: 0x3011 is source- and capture-verified, 0x304D is
    // capture-verified. Their sibling 0x305C names an item and is wired with
    // item use below. 0x3091 EMOTE_USE is wired below in the inbound/outbound
    // sections: it is aliased in both directions AND carries a different body
    // each way, which is exactly what those sections are for.
    0x3011 => CharacterDied { s2c },
    0x30D1 => FalconStrike { s2c },
    0x30D2 => StateBoard { s2c },
    0x304D => DropUnlocked { s2c },

    // Death / resurrect: the death window's "Return" button (0x3053 CLIENT_GETUP,
    // empty body). C→S despite the 0x3xxx range — the documented exception; see
    // agent/ingame.rs and docs/re/notes/death-resurrect.md.
    0x3053 => GetUpRequest { c2s, evidence: "built by the original client", rate: Action },

    // Character posture/gait, the action window's two toggle slots (1000
    // sit/stand, 1001 walk/run). One byte: 4 toggles sitting [V, 7 original-
    // client frames], 2/3 ask for walk/run and reuse the movement-state
    // encoding — see CharacterActionRequest for which value is measured and
    // which is not.
    0x704F => CharacterActionRequest { c2s, rate: Action },

    // Hwan / berserk (mini-info jahwan button). The 0x70A7 action byte's enum
    // is [U] — see HwanActionRequest.
    0x70A7 => HwanActionRequest { c2s, rate: Action },
    0xB0A7 => HwanActionResponse { s2c },
    0x30DF => HwanLevelUpdate { s2c },

    // Vitals / points / stats (player mini-info HUD).
    0x3056 => ReceiveExperience { s2c },
    0x3057 => EntityBarsUpdate { s2c },
    0x3058 => AilmentDamage { s2c },
    0x304E => CharacterPointsUpdate { s2c },
    0x303D => CharacterStatsUpdate { s2c },

    // Misc captured world-join server pushes (EXPERIMENTAL — decoded from a live
    // vSRO 1.188 capture, see docs/net-captured-opcodes.md + PR #179; typed here
    // so the fan-out exists, client-side handling lands per-epic later).
    // 0x3153 own/gift/point silks are capture-VERIFIED; 0x3809 body is 2 bytes
    // capture-VERIFIED; 0x3077 was captured empty, so its list entry shapes are
    // UNVERIFIED (see the struct docs).
    0x3153 => SilkUpdate { s2c },
    0x3809 => WeatherUpdate { s2c },
    0x34BA => ServerEventUpdate { s2c },
    0x34F2 => ServerMission { s2c },
    0x3077 => CharacterFinished { s2c },
    0x3078 => DevilSpiritUpdate { s2c },
    // The fortresses and the war for them (agent/siege.rs, agent/siege_request.rs).
    0x385F => SiegeUpdate { s2c },
    0x705E => SiegeRequest { c2s, rate: Rare },
    0xB05E => SiegeResponse { s2c },
    0x705D => SiegeReturnRequest { c2s, rate: Action },
    0xB05D => SiegeReturnResponse { s2c },

    // Invites (docs/net-invite-0x3080.md). The four funnel requests all carry a
    // bare target uid; the server raises the 0x3080 popup on that target. It
    // and its answer are in the sections below.
    0x7062 => PartyInviteRequest { c2s, rate: Action },
    0x7081 => ExchangeInviteRequest { c2s, rate: Action },
    0x70F3 => GuildInviteRequest { c2s, rate: Rare },
    0x7472 => AcademyInviteRequest { c2s, rate: Rare },
    0xB081 => ExchangeInviteResponse { s2c },
    // 0xB060 is the party-CREATE ack, wired with the party family below (#760):
    // the wiki pairs 0x7060/0xB060 and 0x7062/0xB062, and the invite ack this
    // comment was reaching for is 0xB062.
    // 0x70B3 is NOT a 0x3080 arm - it pairs with 0xB0B3 stall-talk-response -
    // and party-match 0x706D/0x306E has its own richer popup.

    // The academy (agent/academy.rs).
    0x3C80 => AcademyUpdate { s2c },
    0x3C81 => AcademyData { s2c },
    0x7470 => AcademyCreationRequest { c2s, rate: Rare },
    0x7471 => AcademyDisbandRequest { c2s, rate: Rare },
    0x7473 => AcademyExpelRequest { c2s, rate: Rare },
    0x7474 => AcademyLeaveRequest { c2s, rate: Rare },
    0x7475 => AcademyGraduateRequest { c2s, rate: Rare },
    0x7476 => AcademyForcedGraduationRequest { c2s, rate: Rare },
    0x7477 => AcademyNoticeEditRequest { c2s, rate: Rare },
    0x7478 => AcademyRankingRequest { c2s, rate: Rare },
    0xB470 => AcademyCreationResponse { s2c },
    0xB471 => AcademyDisbandAck { s2c },
    0xB472 => AcademyInviteAck { s2c },
    0xB473 => AcademyExpelAck { s2c },
    0xB474 => AcademyLeaveAck { s2c },
    0xB475 => AcademyGraduateAck { s2c },
    0xB476 => AcademyForcedGraduationAck { s2c },
    0xB477 => AcademyNoticeEditAck { s2c },
    0xB478 => AcademyRankingResponse { s2c },

    // What an apprentice puts by (agent/academy_savings.rs).
    0x3C82 => AcademySavings { s2c },
    0x3C86 => AcademySavingsTime { s2c },
    0x3C87 => AcademyGiftTime { s2c },
    0x3CA2 => QuestScene { s2c },
    0x7483 => AcademyPassRequest { c2s, rate: Action },
    0xB483 => AcademyGifts { s2c },

    // The matching board of the academies (agent/academy_match.rs). 0x747E has
    // a body for each direction, in the sections below.
    0x347F => AcademyMatchJoinResponse {
        c2s, evidence: "built by the original client", rate: Action
    },
    0x747A => AcademyMatchCreationRequest { c2s, rate: Action },
    0x747B => AcademyMatchEditedRequest { c2s, rate: Action },
    0x747C => AcademyMatchDeleteRequest { c2s, rate: Action },
    0x747D => AcademyMatchListRequest { c2s, rate: Action },
    0xB47A => AcademyMatchCreationResponse { s2c },
    0xB47B => AcademyMatchEditedResponse { s2c },
    0xB47C => AcademyMatchDeleteResponse { s2c },
    0xB47D => AcademyMatchListResponse { s2c },
    0xB47E => AcademyMatchJoinAck { s2c },

    // Entity selection (target window).
    0x7045 => SelectEntityRequest { c2s, rate: Action },
    0xB045 => SelectEntityResponse { s2c },

    // NPC talk (EXPERIMENTAL, per SilkroadDoc: 0x7046 = CLIENT_NPC_TALK,
    // 0x704B = CLIENT_NPC_CLOSE).
    0x7046 => TalkRequest { c2s, rate: Action },
    0xB046 => TalkResponse { s2c },
    0x704B => CloseTalkRequest { c2s, rate: Action },
    0xB04B => CloseTalkResponse { s2c },
    0x705A => TeleportRequest { c2s, rate: Action },
    0xB05A => TeleportResponse { s2c },
    // Cast/transition cancel — the cast gauge's own button. [V] from the
    // original's builder; vSRO never writes the 0xB05B reply, so expect silence
    // rather than an ack on a go-sro-derived server.
    0x705B => TransitionCastingCancelRequest { c2s, rate: Action },
    0xB05B => TransitionCastingCancelResponse { s2c },
    // Teleport completion handshake: the server resets the world and WAITS
    // for the client's complete ack before replaying CHARACTER_DATA.
    0x34B5 => GameReset { s2c },
    0x34B6 => GameResetComplete { c2s, evidence: "built by the original client", rate: Rare },
    // A guild's leader calls the guild to it (agent/recall.rs).
    0x7030 => RecallQuestion { s2c, evidence: "read by the original client" },
    0x7031 => RecallAnswer { c2s, rate: Action },
    0xB030 => RecallFailure { s2c },
    0xB031 => RecallAnswerAck { s2c },
    // Item repair at an NPC (EXPERIMENTAL body — opcode names triple-sourced,
    // layout undocumented; see agent/inventory.rs).
    0x703E => ItemRepairRequest { c2s, rate: Action },
    0xB03E => ItemRepairResponse { s2c },
    // Buying back what the shop took. The answer to one that went through is
    // op 34 of 0xB034.
    0x7168 => StoreBuyBackRequest { c2s, rate: Action },
    0xB168 => StoreBuyBackResponse { s2c },

    // Object action: attacks (combat) + skill casting (underbar quickslots).
    0x7074 => ObjectActionRequest { c2s, rate: Action },
    0xB074 => ObjectActionResponse { s2c },
    0xB070 => ObjectActionUpdate { s2c },
    0xB071 => SkillEnd { s2c },

    // Skill/mastery learning — VERIFIED (#125, 2026-08-15). Requests read off
    // the original's builders (`sro_client.exe@0081dc60` writes one u32 for
    // 0x70A1; `@0081dd20` writes u32 + u8 for 0x70A2); acks capture-dated
    // 2026-08-05 in docs/net-skills-learn-buffs.md.
    0x70A1 => SkillLearnRequest { c2s, rate: Action },
    0xB0A1 => SkillLearnResponse { s2c },
    0x70A2 => MasteryLearnRequest { c2s, rate: Action },
    0xB0A2 => MasteryLearnResponse { s2c },

    // Skill/mastery level-DOWN — the mirror of the four above, with the potion that
    // each request uses up in front, and what opens the window for it at a dealer.
    0x3204 => SkillWithdrawalOffer { s2c },
    0x7202 => SkillLevelDownRequest { c2s, rate: Action },
    0xB202 => MasterySkillLevelDownResponse { s2c },
    0x7203 => MasteryLevelDownRequest { c2s, rate: Action },
    0xB203 => MasteryLevelDownResponse { s2c },

    // The way out of a part of the Forgotten World (agent/world_exit.rs).
    0x751D => WorldExitRequest { c2s, rate: Action },
    0xB51D => WorldExitResponse { s2c },

    // A party is called into it (agent/party_call.rs). The call of a member, 0x751A, travels
    // both ways and is in the sections below.
    0x7519 => PartyCallListRequest { c2s, rate: Action },
    0xB519 => PartyCallListResponse { s2c },
    0xB51A => PartyCallFailure { s2c },
    0x751C => PartyCallAnswer { c2s, rate: Action },
    0xB51C => PartyCallAnswerAck { s2c },

    // Teleport recall point (0x7059 verified from the original's builder,
    // 0xB059 from the original's reader).
    0x7059 => TeleportRecallRequest { c2s, rate: Action },
    0xB059 => TeleportRecallResponse { s2c },

    // Stat point spending (EXPERIMENTAL, per SilkroadDoc:
    // 0x7050 = CLIENT_INC_STR, 0x7051 = CLIENT_INC_INT).
    0x7050 => IncreaseStrRequest { c2s, rate: Action },
    0xB050 => IncreaseStrResponse { s2c },
    0x7051 => IncreaseIntRequest { c2s, rate: Action },
    0xB051 => IncreaseIntResponse { s2c },

    // Buffs (server → client). Both VERIFIED (#125): 0xB0BD capture-verified
    // 2026-08-06; 0xB072 is a count-prefixed LIST read off the original's
    // handler `sro_client.exe@008a4de0` (captures only ever showed one id and
    // could not separate that from a result byte).
    0xB0BD => BuffAdd { s2c },
    0xB072 => BuffRemove { s2c },
    // A link's end on its caster, and a skill's damage to who was not its target.
    0xB0BE => LinkAdd { s2c },
    0xB0BC => SkillEvent { s2c },
    // The remaining-time refresh for a running buff. A u8 sub-type selects the
    // body; an unknown one is kept whole (see BuffRemainTime).
    0x3206 => BuffRemainTime { s2c },
    // How long until a penalty is over, or until the next visit to a world
    // that allows one every few hours (agent/wait.rs).
    0x320C => WaitUpdate { s2c },

    // A door of the Forgotten World opens or shuts (agent/structure.rs).
    0x351E => StructureUpdate { s2c },

    // GM commands (e.g. /invisible).
    0x7010 => GmCommand { c2s, rate: Action },
    0xB010 => GmResponse { s2c },
    // What a penalty of the operator bars (agent/penalty.rs).
    0x3405 => PenaltyNotice { s2c },

    // Logout (Esc system window Quit/Restart).
    0x7005 => LogoutRequest { c2s, rate: Rare },
    0xB005 => LogoutResponse { s2c },
    0x7006 => LogoutCancelRequest { c2s, rate: Rare },
    0xB006 => LogoutCancelResponse { s2c },
    0x300A => LogoutSuccess { s2c },

    // Chat (see agent/chat.rs).
    0x7025 => ChatRequest { c2s, rate: Chat },
    0xB025 => ChatResponse { s2c },
    0x3026 => ChatUpdate { s2c },
    0x302D => ChatRestriction { s2c },
    0x730D => WhisperBlockRequest { c2s, rate: Rare },
    0xB30D => WhisperBlockResponse { s2c },

    // Quests (agent/quest.rs). The talk with the NPC, 0x30D4, travels both ways
    // and is in the sections below.
    0x30D5 => QuestJournalUpdate { s2c },
    0x30D6 => QuestMarkAdd { s2c },
    0x30D7 => QuestMarkRemove { s2c },
    0x30EC => QuestNotice { s2c },
    0x3514 => QuestRewardOffer { s2c },
    0x7515 => QuestRewardRequest { c2s, rate: Action },
    0xB515 => QuestRewardResponse { s2c },
    0x70D9 => QuestAbandonRequest { c2s, rate: Action },
    0xB0D9 => QuestAbandonResponse { s2c },
    0x30DA => QuestGatheringBegin { s2c },
    0x30DC => QuestCatchResult { s2c },
    0x70DB => QuestGatheringCancelRequest { c2s, rate: Action },
    0xB0DB => QuestGatheringCancelResponse { s2c },

    // Free battle (agent/cape.rs).
    0x7516 => CapeRequest { c2s, rate: Action },
    0xB516 => CapeResponse { s2c },
    0x3041 => OutfitChangeBegin { s2c },
    0x3042 => OutfitChangeCancel { s2c },

    // Murder (agent/murder.rs).
    0x30CD => PenaltyPointsUpdate { s2c },
    0x30CE => MurdersTodayUpdate { s2c },
    0x30D3 => MurdersUpdate { s2c },

    // Characters that look like somebody else (agent/disguise.rs).
    0x3207 => DisguiseStarted { s2c },
    0x3208 => DisguiseEnded { s2c },

    // The marks by a character's name (agent/name_flags.rs).
    0x7402 => NameFlagsRequest { c2s, rate: Action },
    0xB402 => NameFlagsUpdate { s2c },

    // What an item sets for a time, such as an EXP scroll (agent/item_param.rs).
    0x325F => ItemParamStarted { s2c },
    0x3261 => ItemParamEnded { s2c },

    // Party wire family (see agent/party.rs, docs/net-party-0x3065.md).
    // Spec-derived: no packet_dump exists for any of these yet.
    0x3065 => PartyData { s2c },
    0x3864 => PartyUpdate { s2c },
    0x306E => PartyMatchJoinResponse {
        c2s, evidence: "built by the original client", rate: Action
    },
    0x7060 => PartyCreationRequest { c2s, rate: Action },
    0x7061 => PartyLeave { c2s, rate: Action },
    0x7063 => PartyKickRequest { c2s, rate: Action },
    0x7069 => PartyMatchCreationRequest { c2s, rate: Action },
    0x706A => PartyMatchEditedRequest { c2s, rate: Action },
    0x706B => PartyMatchDeleteRequest { c2s, rate: Action },
    0x706C => PartyMatchListRequest { c2s, rate: Action },
    0xB069 => PartyMatchCreationResponse { s2c },
    0xB06A => PartyMatchEditedResponse { s2c },
    0xB06B => PartyMatchDeleteResponse { s2c },
    0xB06C => PartyMatchListResponse { s2c },
    // The family remainder (#760): four of the five the seed never carried.
    0xB067 => PartyJoinResponse { s2c },
    0x3068 => PartyDistribution { s2c },
    0xB060 => PartyCreateResponse { s2c },
    0xB062 => PartyInviteResponse { s2c },
    0xB06D => PartyMatchJoinAck { s2c },

    // Player exchange / trade (see agent/exchange.rs). Staging an item or gold
    // rides 0x7034/0xB034, sub-ops 4, 5 and 13.
    0x3085 => ExchangeStarted { s2c },
    0x3086 => ExchangePlayerConfirmed { s2c },
    0x3087 => ExchangeCompleted { s2c },
    0x3088 => ExchangeCanceled { s2c },
    0x3089 => ExchangeGoldUpdate { s2c },
    0x308C => ExchangeItemsUpdate { s2c },
    0x7082 => ExchangeConfirmRequest { c2s, rate: Action },
    0x7083 => ExchangeApproveRequest { c2s, rate: Action },
    0x7084 => ExchangeExitRequest { c2s, rate: Action },
    0xB082 => ExchangeConfirmResponse { s2c },
    0xB083 => ExchangeApproveResponse { s2c },
    0xB084 => ExchangeExitResponse { s2c },

    // Guild data / tag / notice (see agent/guild.rs).
    0x34B3 => GuildDataBegin { s2c },
    0x3101 => GuildDataBody { s2c },
    0x34B4 => GuildDataEnd { s2c },
    0x30FF => EntityGuild { s2c },
    0x38F5 => GuildUpdate { s2c },
    0xB0F0 => GuildCreatedData { s2c },
    0x70F9 => GuildNoticeEditRequest { c2s, rate: Rare },

    // Guild lifecycle & membership acks (see agent/guild.rs,
    // docs/net-guild-lifecycle.md). One shared body form for the whole
    // 00881820-00881e70 handler cluster; 0xB258 is the only one with a
    // success payload. Still not wired here, deliberately: the union acks
    // 0xB0FB/0xB0FC/0xB0FD (guild union, #809) and the leadership acks
    // 0xB103/0xB105/0xB106/0xB107 (#811) — same cluster, different tickets.
    0x3100 => EntityGuildRemove { s2c },
    0xB0F1 => GuildDisbandAck { s2c },
    0xB0F2 => GuildLeaveAck { s2c },
    0xB0F3 => GuildInviteAck { s2c },
    0xB0F4 => GuildKickAck { s2c },
    0xB0F8 => GuildJoinAck { s2c },
    0xB0F9 => GuildNoticeEditAck { s2c },
    0xB0FA => GuildPromoteAck { s2c },
    0xB104 => GuildPermissionUpdateAck { s2c },
    0xB258 => GuildDonateAck { s2c },

    // The C->S half of the same family (builders in
    // docs/re/net/outbound/guild-union.md, all [V]). Deliberately absent:
    // 0x70F6 and its answer 0xB0F6. The client can still build the one and read
    // the other, but no UI path in v1.188 sends it and the server has neither;
    // points are given with 0x7258 [F OpenVSRO, 3fd41c714].
    0x70F0 => GuildCreateRequest { c2s, rate: Rare },
    0x70F1 => GuildDisbandRequest { c2s, rate: Rare },
    0x70F2 => GuildLeaveRequest { c2s, rate: Rare },
    0x70F4 => GuildKickRequest { c2s, rate: Rare },
    0x70FA => GuildPromoteRequest { c2s, rate: Rare },
    0x7104 => GuildPermissionUpdateRequest { c2s, rate: Rare },
    0x7258 => GuildDonateRequest { c2s, rate: Rare },

    // Guild unions (see agent/guild_union.rs). The acks are the same body form as
    // the guild cluster above.
    0x3102 => UnionData { s2c },
    0x70FB => UnionInviteRequest { c2s, rate: Rare },
    0x70FC => UnionLeaveRequest { c2s, rate: Rare },
    0x70FD => UnionExpelRequest { c2s, rate: Rare },
    0xB0FB => UnionInviteAck { s2c },
    0xB0FC => UnionLeaveAck { s2c },
    0xB0FD => UnionExpelAck { s2c },

    // Guild leadership: master transfer, nicknames, the election of a master and
    // what the guild spends its points on (see agent/guild_leadership.rs).
    0x7103 => GuildMasterTransferRequest { c2s, rate: Rare },
    0x7256 => GuildNicknameRequest { c2s, rate: Rare },
    0x7105 => GuildElectionStartRequest { c2s, rate: Rare },
    0x7106 => GuildElectionParticipateRequest { c2s, rate: Rare },
    0x7107 => GuildElectionVoteRequest { c2s, rate: Rare },
    0x7501 => GuildGpHistoryRequest { c2s, rate: Rare },
    0xB103 => GuildMasterTransferAck { s2c },
    0xB256 => GuildNicknameAck { s2c },
    0x3256 => GuildNicknameUpdate { s2c },
    // What a guild's mercenaries are good at (see agent/guild_mercenary.rs).
    0x7259 => GuildMercenaryAbilityRequest { c2s, rate: Rare },
    0xB259 => GuildMercenaryAbilityAck { s2c },
    // The crests of guilds and unions (see agent/guild_crest.rs).
    0x3257 => CrestUpdate { s2c },
    0xB105 => GuildElectionStartAck { s2c },
    0xB106 => GuildElectionRoster { s2c },
    0xB107 => GuildElectionVoteAck { s2c },
    0x3908 => GuildElectionUpdate { s2c },
    0xB501 => GuildGpHistoryResponse { s2c },

    // Guild war & siege authority (see agent/guild_war.rs). 0x7110 travels both
    // ways: the original also reads it, as another guild's declaration.
    0x3109 => GuildWarInfo { s2c },
    0x30EF => GuildRelationUpdate { s2c },
    0x70FF => SiegeAuthorityUpdateRequest { c2s, rate: Rare },
    0xB0FF => SiegeAuthorityUpdateAck { s2c },
    0x3103 => SiegeAuthorityUpdate { s2c },
    0x7110 => GuildWarStartRequest {
        both, evidence: "built and read by the original client", rate: Rare
    },
    0x7112 => GuildWarEndRequest { c2s, rate: Rare },
    0x7113 => GuildWarPrizeRequest { c2s, rate: Rare },
    0x7114 => GuildWarRewardRequest { c2s, rate: Rare },
    0xB110 => GuildWarStartAck { s2c },
    0xB112 => GuildWarEndAck { s2c },
    0xB113 => GuildWarPrizeAck { s2c },
    0xB114 => GuildWarRewardAck { s2c },

    // Inventory (see agent/inventory.rs).
    0x7034 => InventoryOperationRequest { c2s, rate: Action },
    0xB034 => InventoryOperationResponse { s2c },
    0x3036 => PlayerPickupAnimation { s2c },
    0x3038 => EntityEquip { s2c },
    0x3039 => EntityUnequip { s2c },
    0x3040 => InventoryItemUpdate { s2c },
    0x3052 => InventoryItemDurabilityUpdate { s2c },
    0x3092 => InventoryCapacityUpdate { s2c },

    // The item mall (agent/mall.rs). A buy there is op 24 of 0x7034, and the
    // silk that is left comes with 0x3153.
    0x3154 => SilkNotice { s2c },
    0x711A => SilkHistoryRequest { c2s, rate: Rare },
    0xB11A => SilkHistoryResponse { s2c },

    // Item use (0x704C = CLIENT_ITEM_USE per SilkroadDoc). The request body is
    // switched on the item's class — three variants read off the original's two
    // builders (#454). The 0xB04C response and the 0x305C effect after it have
    // the shape of the vSRO server's answers. See agent/inventory.rs.
    0x704C => ItemUseRequest { c2s, rate: Action },
    0xB04C => ItemUseResponse { s2c },
    0x305C => ItemUseEffect { s2c },

    // Storage (capture-verified 2026-08-08/10 — layouts from xBot-WinForms;
    // see agent/storage.rs and docs/net-storage-0x3047-0x3049.md). The push
    // is begin/data/end like CHARACTER_DATA, with the data possibly split
    // across several 0x3049 packets — and it arrives only ONCE per character
    // session; repeat 0x703C requests are refused with a 0xB03C error ack.
    0x703C => StorageDataRequest { c2s, rate: Rare },
    0xB03C => StorageDataResponse { s2c },
    0x3047 => StorageDataBegin { s2c },
    0x3049 => StorageDataChunk { s2c },
    0x3048 => StorageDataEnd { s2c },

    // Guild storage (guild warehouse) — the same begin/data/end push one
    // family over (agent/guild_storage.rs, docs/net-guild-storage-0x7250.md),
    // with one structural difference: the stream is the REPLY to 0x7252,
    // which the original sends itself from the 0xB250 success arm. Bodies are
    // read from the original's builders/handlers (#266); no dump exists for
    // any of the nine, so nothing here is capture-verified.
    0x7250 => GuildStorageOpenRequest { c2s, rate: Rare },
    0x7251 => GuildStorageCloseRequest { c2s, rate: Rare },
    0x7252 => GuildStorageListRequest { c2s, rate: Rare },
    0xB250 => GuildStorageResponse { s2c },
    0xB251 => GuildStorageCloseResponse { s2c },
    0xB252 => GuildStorageListResponse { s2c },
    0x3253 => GuildStorageDataBegin { s2c },
    0x3255 => GuildStorageDataChunk { s2c },
    0x3254 => GuildStorageDataEnd { s2c },

    // Alchemy (agent/alchemy.rs). Twenty opcodes in this block, and ONE
    // grammar across the request half: `{u8 action, u8 type, u8 count,
    // count x u8 slot}`, with `action = 1` (cancel) carrying nothing after it.
    // Read off the builders themselves, which write the discriminators as
    // literals: action 2 = fuse and action 1 = cancel
    // (`sro_client.exe@008210f0` writes the bare `01` for BOTH 0x7150 and
    // 0x7151); type 4 = magic stone / 5 = attribute stone (`@00825dc0`),
    // 1 = disjoin (`@00821250`) and 2 = manufacture (`@008213b0`). The slot
    // bytes go on the wire as `stored + 13`, i.e. the client holds bag-relative
    // indices and sends absolute inventory slots — the same numbering
    // `net::inventory` uses, so our send path passes absolute slots and adds
    // nothing.
    //
    // So "fuse" is the action byte, not an opcode: the TYPE picks the opcode,
    // which is why the alchemy box's Fuse button lands on 0x7150 (elixir) or
    // 0x7151 (stone) depending on the material, while the four-tab window's
    // Disjoint/Manufacture send the same action on 0x7155.
    //
    // `0x7150`'s type byte has NO literal in any builder we hold —
    // `@00825c50` takes it from its caller — so `3` was inferred from the
    // `AlchemyType` enum. Two recorded frames now show it on the wire, so the
    // value is [V]. Advanced elixir is type 8 on the same opcode.
    //
    // Three builders write `0x7150`, and their recorded write counts are
    // 1 / 2 / 4 — which is three CALL SITES of one variable-length body, not
    // three bodies. `@008210f0` writes the bare `01` (cancel). `@008214f0`
    // writes `{u8 n, n x slot+13}`, `@00825c50` writes `{u8 2, u8 type, u8 n,
    // n x slot+13}`; in both the slots come from a loop over `n`, so the last
    // write counts once however many slots go out. Counting a loop body as one
    // field is the same trap that once made a count byte look like a result
    // byte, and it is why "four writes" is a five-byte frame for two slots.
    //
    // The wire settles which form the fuse button reaches: a recorded elixir
    // fuse is `02 03 02 32 34`, and the retry with Lucky Powder is
    // `02 03 03 32 35 34` — `@00825c50`'s form, which is what we implement,
    // with Lucky Powder as the third entry of the counted list rather than an
    // optional trailing field. `@008214f0`'s short form has never been seen.
    //
    // `0x7157 {u8 count, u8[] slots}` -> `0xB157 {u8 result, if result == 2
    // u16 code}` stays the one externally published body. The acks
    // `0xB150`/`0xB151` are wired, but ONLY their refusal arm has wire
    // evidence — the success and breakdown arms are read off the client that
    // answers them, which is why the presenter diffs the item instead of
    // trusting a delta field. `0x7155` is the four-tab window's half of the
    // same grammar; its answer `0xB155` and the abort `0x3156` are read off the
    // server's source alone. Socket 0x716A/0xB16A and the six unnamed neighbours
    // stay unwired (#757).
    0x7150 => AlchemyReinforceRequest { c2s, rate: Action },
    0xB150 => AlchemyReinforceResponse { s2c },
    0x7151 => AlchemyStoneRequest { c2s, rate: Action },
    0xB151 => AlchemyStoneResponse { s2c },
    0x7155 => Alchemy7155Request { c2s, rate: Action },
    0xB155 => Alchemy7155Response { s2c },
    0x3156 => Alchemy7155Stopped { s2c },
    0x7157 => AlchemyDismantleRequest { c2s, rate: Action },
    0xB157 => AlchemyDismantleResponse { s2c },
    0x34A9 => MagicOptionGrantRequest {
        c2s, evidence: "built by the original client", rate: Action
    },
    0x34AA => MagicOptionGrantResponse { s2c },

    // Battle Arena (agent/barena.rs).
    0x34D2 => ArenaUpdate { s2c },
    0x74D3 => ArenaRequest { c2s, evidence: "built by the original client", rate: Action },

    // Capture the Flag (agent/flagwar.rs).
    0x34B1 => FlagWarUpdate { s2c },
    0x74B2 => FlagWarRequest { c2s, evidence: "built by the original client", rate: Action },

    // Pet / COS wire family (see agent/pet.rs, docs/re/net/{inbound,outbound}/
    // pet-cos.md). Layouts come from the original client's own handlers and
    // builders, cross-checked against the vSRO server's writers where one
    // exists; the older xBot-derived docs/net-pet-0x30C8.md is superseded.
    //
    // 0x30C8's tail layout and 0x30C9 arm 2's item records are selected by
    // loaded refdata (the model's tid4 / the item's itemdata row), which is not
    // in the body, so those parts are read through resolver-taking accessors
    // rather than typed by the derive.
    //
    // CLIENT_PET_DESTROY (0x706C) stays unwired: it collides with
    // PartyMatchListRequest, which already owns that number.
    0x30C8 => PetData { s2c },
    0x30C9 => PetUpdate { s2c },
    0x30CA => PetStateUpdate { s2c },
    0x30E7 => StuckDistanceWarning { s2c },
    0x330F => MonsterCaught { s2c },
    0xB0C5 => PetActionResponse { s2c },
    0xB0C6 => PetTerminateResponse { s2c },
    0xB0C7 => TransportSellResponse { s2c },
    0xB0CB => PetPlayerMounted { s2c },
    0xB116 => PetUnsummonResponse { s2c },
    0xB117 => PetRenameResponse { s2c },
    0xB420 => PetSettingsChangeResponse { s2c },
    0x70C5 => PetActionRequest { c2s, rate: Movement },
    0x70C6 => PetTerminateRequest { c2s, rate: Action },
    0x70C7 => TransportSellRequest { c2s, rate: Action },
    0x70CB => PetMountRequest { c2s, rate: Action },
    0x7116 => PetUnsummonRequest { c2s, rate: Action },
    0x7117 => PetRenameRequest { c2s, rate: Action },
    0x7420 => PetSettingsChangeRequest { c2s, rate: Action },
    0x725A => MercenariesReleaseRequest { c2s, rate: Action },

    // The guilds of the jobs (agent/job.rs).
    0x70E1 => JobJoinRequest { c2s, rate: Action },
    0x70E2 => JobLeaveRequest { c2s, rate: Action },
    0x70E3 => JobAliasRequest { c2s, rate: Action },
    0x70E4 => JobRankingRequest { c2s, rate: Action },
    0x70E5 => JobRewardRequest { c2s, rate: Action },
    0x70E6 => JobHistoryRequest { c2s, rate: Action },
    0xB0E1 => JobJoinResponse { s2c },
    0xB0E2 => JobLeaveResponse { s2c },
    0xB0E3 => JobAliasResponse { s2c },
    0xB0E4 => JobRankingResponse { s2c },
    0xB0E5 => JobRewardResponse { s2c },
    0xB0E6 => JobHistoryResponse { s2c },
    0x30E6 => JobProgressUpdate { s2c },
    0x30E8 => TradeStageUpdate { s2c },
    0x34D5 => SafeTradeUpdate { s2c },

    // The shrines of Egypt, for which those guilds are at war (agent/shrine.rs).
    0x74DF => ShrineWarRequest { c2s, rate: Action },
    0x74E0 => ShrinePointsRequest { c2s, rate: Action },
    0xB4DF => ShrineWarResponse { s2c },
    0xB4E0 => ShrinePointsResponse { s2c },
    0x34E1 => ShrineSignUpdate { s2c },

    // The trade between the towns (agent/market.rs).
    0x30E0 => GoodsPricesUpdate { s2c },
    0x74D4 => GoodsRatesRequest { c2s, rate: Action },
    0xB4D4 => GoodsRatesResponse { s2c },

    0x70EA => GameGuideFlagRequest { c2s, rate: Action },
    0xB0EA => GameGuideFlagResponse { s2c },

    // Consignment (see agent/consignment.rs).
    0x7506 => ConsignmentItemRequest { c2s, rate: Action },
    0x7507 => ConsignmentCloseRequest { c2s, rate: Action },
    0x7508 => ConsignmentRegisterRequest { c2s, rate: Action },
    0x7509 => ConsignmentUnregisterRequest { c2s, rate: Action },
    0x750A => ConsignmentBuyRequest { c2s, rate: Action },
    0x750B => ConsignmentSettleRequest { c2s, rate: Action },
    0x750C => ConsignmentSearchRequest { c2s, rate: Action },
    0x750E => ConsignmentListRequest { c2s, rate: Action },
    0x350D => ConsignmentUpdate { s2c },
    0x3530 => ConsignmentTicketStart { s2c },
    0x3531 => ConsignmentTicketExtend { s2c },
    0x3532 => ConsignmentTicketEnd { s2c },
    0xB506 => ConsignmentItemResponse { s2c },
    0xB507 => ConsignmentCloseResponse { s2c },
    0xB508 => ConsignmentRegisterResponse { s2c },
    0xB509 => ConsignmentUnregisterResponse { s2c },
    0xB50A => ConsignmentBuyResponse { s2c },
    0xB50B => ConsignmentSettleResponse { s2c },
    0xB50C => ConsignmentSearchResponse { s2c },
    0xB50E => ConsignmentListResponse { s2c },

    // Letters (agent/letter.rs). Of a new one tells 0x3B07, by the friends.
    0x730B => LetterListRequest { c2s, rate: Rare },
    0xB30B => LetterListResponse { s2c },
    0x7308 => LetterReadRequest { c2s, rate: Rare },
    0xB308 => LetterReadResponse { s2c },
    0x730A => LetterDeleteRequest { c2s, rate: Rare },
    0xB30A => LetterDeleteResponse { s2c },
    0x7309 => LetterSendRequest { c2s, rate: Rare },
    0xB309 => LetterSendResponse { s2c },
    0x730C => LetterGroupRequest { c2s, rate: Rare },
    0xB30C => LetterGroupResponse { s2c },

    // Friends (agent/friend.rs). The question itself, 0x7302, travels both ways
    // and is in the sections below.
    0x3305 => FriendListInfo { s2c },
    0x3B07 => FriendUpdate { s2c },
    0xB302 => FriendAddResponse { s2c },
    0x3303 => FriendAnswerRequest {
        c2s, evidence: "built by the original client", rate: Rare
    },
    0x7304 => FriendRemoveRequest { c2s, rate: Rare },
    0xB304 => FriendRemoveResponse { s2c },

    // Player stall / private shop (see agent/stall.rs). No packet_dump exists for
    // any of these. The stall listing streams as a 0xFF-sentinel-terminated row
    // list whose rows embed the shared item body, so 0x30B7, 0xB0B3 and 0xB0BA
    // keep their rows raw behind resolver-taking accessors — no derive list mode
    // can express either half.
    0x70B1 => StallCreateRequest { c2s, rate: Action },
    0x70B2 => StallDestroyRequest { c2s, rate: Action },
    0x70B3 => StallTalkRequest { c2s, rate: Action },
    0x70B4 => StallBuyRequest { c2s, rate: Action },
    0x70B5 => StallLeaveRequest { c2s, rate: Action },
    0x70BA => StallUpdateRequest { c2s, rate: Action },
    0xB0B1 => StallCreateResponse { s2c },
    0xB0B2 => StallDestroyResponse { s2c },
    0xB0B3 => StallTalkResponse { s2c },
    0xB0B4 => StallBuyResponse { s2c },
    0xB0B5 => StallLeaveResponse { s2c },
    0xB0BA => StallUpdateResponse { s2c },
    0x30B7 => StallEntityAction { s2c },
    0x30B8 => EntityStallCreate { s2c },
    0x30B9 => EntityStallDestroy { s2c },
    0x30BB => EntityStallTitleUpdate { s2c },

    // The stall network (agent/stall_network.rs). The original client reads the one
    // byte of 0xB462 and does nothing with it.
    0x7461 => StallNetworkSearchRequest { c2s, rate: Action },
    0x7462 => StallNetworkLeaveRequest { c2s, rate: Action },
    0x7463 => StallNetworkBuyRequest { c2s, rate: Action },
    0xB461 => StallNetworkSearchResponse { s2c },
    0xB463 => StallNetworkBuyResponse { s2c }

    // --- opcodes whose two directions carry different bodies ---------------
    //
    // Not "opcodes that travel both ways" — the `both` rows do that with ONE
    // body and stay ordinary entries above. These are the ones where the two
    // directions disagree about the body, so one type cannot serve both:
    //
    // 0x3080 is the invite popup one way and its answer the other.
    // 0x3091 is an emote. We send the bare code; what arrives names the
    // character first. EmoteRequest/EmoteUpdate say which half is measured.
    // 0x30D4 is what an NPC says in the talk of a quest, and the answer to it.
    // 0x706D is the request to join an advertised party, and the applicant's
    // record for that party's master.
    // 0x7302 asks a character to become a friend, by its name. What arrives is
    // that question, for the one that is asked.
    // 0x747E is for the matching board of the academies what 0x706D is for
    // that of the parties.
    // 0x751A is the leader's call of a member of its party, and the question to
    // that member.
    ;
    inbound {
        0x3080 => InvitePetition { s2c },
        0x3091 => EmoteUpdate { s2c },
        0x30D4 => TalkMenu { s2c },
        0x706D => PartyMatchJoinNotify { s2c, evidence: "read by the original client" },
        0x7302 => FriendQuestion { s2c, evidence: "read by the original client" },
        0x747E => AcademyMatchJoinNotify { s2c, evidence: "read by the original client" },
        0x751A => PartyCallQuestion { s2c, evidence: "read by the original client" },
    }
    outbound {
        0x3080 => InviteResponse { c2s, evidence: "built by the original client", rate: Action },
        0x3091 => EmoteRequest { c2s, evidence: "built by the original client", rate: Action },
        0x30D4 => TalkMenuAnswer { c2s, evidence: "built by the original client", rate: Action },
        0x706D => PartyMatchJoinRequest { c2s, rate: Action },
        0x7302 => FriendAddRequest { c2s, rate: Rare },
        0x747E => AcademyMatchJoinRequest { c2s, rate: Action },
        0x751A => PartyCallRequest { c2s, rate: Action },
    }
}

/// A compact hex preview of a packet body, for validating layouts against live
/// captures (used by the client's network diagnostics).
pub fn hexdump(raw: &[u8], max: usize) -> String {
    raw.iter()
        .take(max)
        .map(|b| format!("{b:02X}"))
        .collect::<Vec<_>>()
        .join(" ")
}
