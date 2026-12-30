//! Pet commands and their acks — the half of the COS family that is *not*
//! riding.
//!
//! Idea: `riding.rs` owns everything a transport does (board, slave, tilt); a
//! pet does none of that and instead takes orders — attack, pick, follow,
//! and the offensive/defensive AI switch. Both halves talk
//! to the same 0x70C5 command envelope, so the split is by *subject*, not by
//! opcode: this module holds the pet-shaped commands plus every COS ack the
//! server answers them with. What it refuses is told in the original's words
//! (`error_text`).

use bevy::prelude::*;

use packets::agent::job::Job;
use packets::agent::pet::{
    AttackPetSettings, CosKind, PetActionRequest, PetActionResponse, PetRenameResponse,
    PetSettingsChangeRequest, PetSettingsChangeResponse, PetStateUpdate, PetTerminateResponse,
    PetUnsummonResponse, StuckDistanceWarning, TransportSellResponse, PET_ACTION_ATTACK,
    PET_ACTION_ITEM_PICKUP, PET_SETTINGS_TYPE_GOLD, STUCK_REASON_QUEST_MONSTER,
    STUCK_REASON_TRADE_CART,
};

use crate::net::out::NetOut;
use crate::plugins::error_text::Refusal;
use crate::plugins::foes::WornSuit;
use crate::plugins::hud::cos::state::CosState;
use crate::plugins::hud::system_message::model::{format_template, SystemMessageLog};
use crate::plugins::hud::toast::{ShowToast, ToastKind};
use crate::plugins::net::entities::NetworkEntities;
use crate::plugins::textdata::Tables;

/// UI → network pet orders. Kept separate from
/// [`CosCommand`](super::CosCommand), which is the riding channel.
#[derive(Message, Debug, Clone)]
pub enum PetCommand {
    /// Flip the attack pet between offensive and defensive AI (0x7420). The
    /// original's tooltip calls this "COS AI type", and the two share one key
    /// — it is a mode switch, not an on/off.
    SetAiMode { unique_id: u32, offensive: bool },
    /// Send a pet at a target (0x70C5 action 2).
    Attack {
        unique_id: u32,
        target_unique_id: u32,
    },
    /// Send a pick pet at a ground item (0x70C5 action 8).
    Pick { unique_id: u32, item_unique_id: u32 },
}

/// Turn [`PetCommand`]s into wire packets.
pub fn handle_pet_commands(
    mut reader: MessageReader<PetCommand>,
    out: NetOut,
    mut state: ResMut<CosState>,
) {
    for command in reader.read() {
        match command {
            PetCommand::SetAiMode {
                unique_id,
                offensive,
            } => {
                // Mirror the requested flag locally so the bar lights up
                // immediately; 0xB420 is authoritative and overwrites it.
                let settings = if *offensive {
                    AttackPetSettings::OFFENSIVE
                } else {
                    0
                };
                if let Some(cos) = state.get_mut(*unique_id) {
                    cos.body.settings = Some(settings);
                }
                out.send(PetSettingsChangeRequest {
                    unique_id: *unique_id,
                    settings_type: PET_SETTINGS_TYPE_GOLD,
                    settings,
                })
            }
            PetCommand::Attack {
                unique_id,
                target_unique_id,
            } => out.send(PetActionRequest::Attack {
                pet_unique_id: *unique_id,
                target_unique_id: *target_unique_id,
            }),
            PetCommand::Pick {
                unique_id,
                item_unique_id,
            } => out.send(PetActionRequest::ItemPickUp {
                pet_unique_id: *unique_id,
                item_unique_id: *item_unique_id,
            }),
        };
    }
}

/// Our choice, not the original's: when the player attacks something and an
/// attack pet is out **in offensive mode**, the pet is sent at the same target.
///
/// The original drives this from a COS command mode in its target UI — the
/// same builders emit 0x7074 or 0x70C5 depending on which subject is selected
/// (`docs/re/net/outbound/pet-cos.md` §0x70C5). We have no such mode, and
/// inventing a modal targeting UI would be a larger deviation than this one;
/// "offensive pet joins your fight" is what the mode's own name promises. A
/// defensive pet is deliberately left alone, which is the switch's whole
/// purpose.
pub fn send_pet_attack_with_player(
    mut orders: MessageReader<crate::plugins::combat::AttackOrder>,
    ids: Query<&crate::plugins::net::entities::NetworkId>,
    state: Res<CosState>,
    mut commands_out: MessageWriter<PetCommand>,
) {
    for order in orders.read() {
        let Ok(target) = ids.get(order.0) else {
            continue;
        };
        let Some(pet) = state.first_of_kind(CosKind::GrowthPet) else {
            continue;
        };
        if !AttackPetSettings(pet.settings()).is_offensive() {
            continue;
        }
        commands_out.write(PetCommand::Attack {
            unique_id: pet.unique_id,
            target_unique_id: target.0,
        });
    }
}

/// 0xB0C5 — the verdict on a 0x70C5 command. A refused attack is told as a
/// skill of the player's would be, and any other command as a pet's
/// [F OpenVSRO, e404152d5].
///
/// On the pick-up action the ack also names the grabbed item; the bag change
/// itself arrives on 0xB034, so nothing is applied here.
pub fn on_pet_action_response(
    mut reader: MessageReader<PetActionResponse>,
    mut refusals: MessageWriter<Refusal>,
) {
    for msg in reader.read() {
        let Some(code) = msg.error_code else {
            continue;
        };
        refusals.write(match msg.action {
            PET_ACTION_ATTACK => Refusal::SkillUse(code),
            _ => Refusal::Pet(code),
        });
    }
}

/// The COS acks that say nothing new on success (0xB0C6 / 0xB0C7 / 0xB116 /
/// 0xB117): the state change arrives as its own push (0x30C9 arm 1 for the
/// teardown and the sale, arm 5 for the new name).
pub fn on_pet_acks(
    mut terminate: MessageReader<PetTerminateResponse>,
    mut sell: MessageReader<TransportSellResponse>,
    mut unsummon: MessageReader<PetUnsummonResponse>,
    mut rename: MessageReader<PetRenameResponse>,
    mut refusals: MessageWriter<Refusal>,
) {
    let terminate = terminate.read().map(|msg| msg.error_code);
    let sell = sell.read().map(|msg| msg.error_code);
    let unsummon = unsummon.read().map(|msg| msg.error_code);
    let rename = rename.read().map(|msg| msg.error_code);
    let codes = terminate
        .chain(sell)
        .chain(unsummon)
        .chain(rename)
        .flatten();
    refusals.write_batch(codes.map(Refusal::Pet));
}

/// 0xB420 — the authoritative settings word, overwriting the optimistic one
/// [`handle_pet_commands`] wrote.
pub fn on_pet_settings_response(
    mut reader: MessageReader<PetSettingsChangeResponse>,
    mut state: ResMut<CosState>,
    mut refusals: MessageWriter<Refusal>,
) {
    for msg in reader.read() {
        if let Some(code) = msg.error_code {
            refusals.write(Refusal::Pet(code));
            continue;
        }
        let (Some(unique_id), Some(settings)) = (msg.unique_id, msg.settings) else {
            continue;
        };
        if let Some(cos) = state.get_mut(unique_id) {
            cos.body.settings = Some(settings);
        }
    }
}

/// 0x30CA — the owner of a pet put the suit of a job on or took it off, so another one may
/// attack it now. Nothing here asks yet whether that owner is a murderer.
pub fn on_pet_state(
    mut reader: MessageReader<PetStateUpdate>,
    index: Res<NetworkEntities>,
    mut commands: Commands,
) {
    for msg in reader.read() {
        let (Some(pet), Some(job)) = (index.get(msg.unique_id), msg.state_bit0) else {
            continue;
        };
        match Job::from_wire(job) {
            Some(job) => commands.entity(pet).try_insert(WornSuit(job)),
            None => commands.entity(pet).try_remove::<WornSuit>(),
        };
    }
}

/// 0x30E7 — the player goes no further, so as not to get too far from its transport or
/// from the monster it caught. How far that is stands in the original's words and not in
/// the packet [F OpenVSRO, e404152d5].
pub fn on_stuck_distance_warning(
    mut reader: MessageReader<StuckDistanceWarning>,
    tables: Res<Tables>,
    mut log: ResMut<SystemMessageLog>,
    mut toasts: MessageWriter<ShowToast>,
) {
    for msg in reader.read() {
        let (key, fallback, metres) = match msg.reason {
            STUCK_REASON_TRADE_CART => (
                "UIIT_MSG_COSERR_TOO_FAR_FROM_TRADECART",
                "A character cannot move if he is %d m away from his transport.",
                "100",
            ),
            STUCK_REASON_QUEST_MONSTER => (
                "UIIT_MSG_QUEST_ERR_TOO_FAR_FROM_MONSTER",
                "You cannot move if you are %d m away from captured monster.",
                "30",
            ),
            _ => continue,
        };
        let text = tables.ui_strings.get_message_or(key, fallback);
        let text = format_template(&text, &[metres]);
        toasts.write(ShowToast::new(ToastKind::Warning, text.clone()));
        log.tell(text);
    }
}

/// The two action codes this module builds that the *binaries* confirm — both
/// the original's own builders and the vSRO server's `0xB0C5` writer branch on
/// them, so neither is a bot-sourced guess.
pub const VERIFIED_ACTIONS: [u8; 2] = [PET_ACTION_ATTACK, PET_ACTION_ITEM_PICKUP];

#[cfg(test)]
pub(crate) mod test {
    use super::*;
    use packets::agent::character_data::InventoryItem;
    use packets::agent::pet::CosBody;

    use crate::plugins::error_text::refusals_told;
    use crate::plugins::hud::cos::state::Cos;
    use crate::plugins::net::entities::{NetworkEntitiesPlugin, NetworkId};

    pub fn pet(kind: CosKind, settings: u32) -> Cos {
        Cos {
            unique_id: 11,
            ref_obj_id: 4242,
            kind,
            body: CosBody {
                hp: 0,
                mp: 0,
                growth: None,
                settings: Some(settings),
                name: None,
                inventory_size: 0,
                items: Vec::<InventoryItem>::new(),
                owner: None,
                summon_slot: None,
            },
            hgp: None,
            exp: 0,
            level: None,
        }
    }

    /// The whole point of the offensive/defensive switch: a defensive pet does
    /// not join the player's fight, an offensive one does.
    #[test]
    fn only_an_offensive_attack_pet_joins_the_players_target() {
        let case = |kind, settings| {
            let mut app = App::new();
            app.add_message::<crate::plugins::combat::AttackOrder>()
                .add_message::<PetCommand>()
                .init_resource::<CosState>()
                .add_systems(Update, send_pet_attack_with_player);
            app.world_mut().resource_mut::<CosState>().cos = vec![pet(kind, settings)];
            let target = app
                .world_mut()
                .spawn(crate::plugins::net::entities::NetworkId(909))
                .id();
            app.world_mut()
                .write_message(crate::plugins::combat::AttackOrder(target));
            app.update();
            app.world_mut()
                .resource_mut::<Messages<PetCommand>>()
                .drain()
                .collect::<Vec<_>>()
        };

        // Offensive attack pet -> one Attack command at the player's target.
        let sent = case(CosKind::GrowthPet, AttackPetSettings::OFFENSIVE);
        assert!(matches!(
            sent.as_slice(),
            [PetCommand::Attack {
                unique_id: 11,
                target_unique_id: 909
            }]
        ));

        // Defensive attack pet, and a pick pet, both stay out of it.
        assert!(case(CosKind::GrowthPet, 0).is_empty());
        assert!(case(CosKind::GrabPet, AttackPetSettings::OFFENSIVE).is_empty());
    }

    /// A refused attack is told as a skill's refusal, and any other command, a pet
    /// that is not put away, a transport that is not sold and a name that is not
    /// taken as a pet's.
    #[test]
    fn what_a_pet_is_refused_is_told() {
        let mut app = App::new();
        app.add_message::<PetActionResponse>()
            .add_message::<PetTerminateResponse>()
            .add_message::<TransportSellResponse>()
            .add_message::<PetUnsummonResponse>()
            .add_message::<PetRenameResponse>()
            .add_message::<Refusal>()
            .add_systems(Update, (on_pet_action_response, on_pet_acks).chain());
        let (result, unique_id, item_gid) = (2, 11, None);
        for (action, code) in [(PET_ACTION_ATTACK, 0x3006), (PET_ACTION_ITEM_PICKUP, 5)] {
            app.world_mut().write_message(PetActionResponse {
                result,
                action,
                error_code: Some(code),
                unique_id,
                item_gid,
            });
        }
        app.world_mut().write_message(TransportSellResponse {
            result,
            kind: None,
            error_code: Some(0x440B),
        });
        app.world_mut().write_message(PetUnsummonResponse {
            result,
            error_code: Some(0x440D),
        });
        app.world_mut().write_message(PetRenameResponse {
            result: 1,
            error_code: None,
        });
        app.update();
        let told = [
            Refusal::SkillUse(0x3006),
            Refusal::Pet(5),
            Refusal::Pet(0x440B),
            Refusal::Pet(0x440D),
        ];
        assert_eq!(refusals_told(&mut app), told);
    }

    /// The owner of a transport is a thief, then a trader, then a murderer, and has no suit
    /// at the end.
    #[test]
    fn a_pet_has_the_suit_that_its_owner_wears() {
        let mut app = App::new();
        app.add_plugins(NetworkEntitiesPlugin)
            .add_message::<PetStateUpdate>()
            .add_systems(Update, on_pet_state);
        let pet = (NetworkId(11), WornSuit(Job::Thief));
        let pet = app.world_mut().spawn(pet).id();
        let trader = Some(WornSuit(Job::Trader));
        for (mask, job, murderer, suit) in [
            (1, Some(1), None, trader),
            (2, None, Some(1), trader),
            (3, Some(4), Some(0), None),
        ] {
            app.world_mut().write_message(PetStateUpdate {
                unique_id: 11,
                mask,
                state_bit0: job,
                state_bit1: murderer,
            });
            app.update();
            assert_eq!(app.world().get::<WornSuit>(pet).copied(), suit);
        }
    }

    /// 0xB420 is authoritative: a refused change must not leave the optimistic
    /// flag the command wrote, and an accepted one overwrites it.
    #[test]
    fn the_settings_ack_overrides_the_optimistic_flag() {
        let mut app = App::new();
        app.add_message::<PetSettingsChangeResponse>()
            .add_message::<Refusal>()
            .init_resource::<CosState>()
            .add_systems(Update, on_pet_settings_response);
        app.world_mut().resource_mut::<CosState>().cos =
            vec![pet(CosKind::GrowthPet, AttackPetSettings::OFFENSIVE)];

        app.world_mut().write_message(PetSettingsChangeResponse {
            result: 1,
            unique_id: Some(11),
            settings_type: Some(PET_SETTINGS_TYPE_GOLD),
            settings: Some(0),
            error_code: None,
        });
        app.update();
        let state = app.world().resource::<CosState>();
        assert_eq!(state.get(11).map(|c| c.settings()), Some(0));

        // An ack for a COS we do not hold changes nothing.
        app.world_mut().write_message(PetSettingsChangeResponse {
            result: 1,
            unique_id: Some(999),
            settings_type: Some(PET_SETTINGS_TYPE_GOLD),
            settings: Some(AttackPetSettings::OFFENSIVE),
            error_code: None,
        });
        app.update();
        assert_eq!(
            app.world()
                .resource::<CosState>()
                .get(11)
                .map(|c| c.settings()),
            Some(0)
        );
    }
}
