//! What the player reads of a trade: that it began, whether the partner is a
//! stranger, that it should look at what it gets, and that the trade is done
//! `[F OpenVSRO, e404152d5: CIFExchange::SetVisible, CIFExchange::OnConfirmClicked,
//! CNetProcessIn::OnExchangeCompleted]`.

use bevy::prelude::*;

use packets::agent::exchange::ExchangeCompleted;
use packets::agent::spawn_reader::GuildTag;

use super::model::ExchangeState;
use crate::plugins::hud::system_message::model::{format_template, SystemMessageLog};
use crate::plugins::hud::toast::{ShowToast, ToastKind};
use crate::plugins::net::entities::{DisplayName, NetworkEntities};
use crate::plugins::net::friend::FriendRoster;
use crate::plugins::net::guild::GuildRoster;
use crate::plugins::textdata::Tables;

const BEGAN: (&str, &str) = (
    "UIIT_MSG_EXCHANGE_START",
    "You started to exchange with [%s].",
);
const STRANGER: (&str, &str) = (
    "UIIT_MSG_EXCHANGE_DECEPTION_COMPARE",
    "Opponent user is not listed in your Guild/Union/Friend",
);
const CHECK: (&str, &str) = (
    "UIIT_MSG_EXCHANGE_DECEPTION_REAFFIRM",
    "Please check opponet user's ID, Gold, and detail information about equipment",
);
const DONE: (&str, &str) = (
    "UIIT_MSG_EXCHANGE_END",
    "Exchanging with [%s] is completed.",
);
const DONE_TOAST: (&str, &str) = (
    "UIIT_MSG_STGRERR_ITEM_EXCHANGE_SUCCEED",
    "Exchange of the selected item(s) succeeded.",
);

/// Tells of the trade as [`ExchangeState`] has it. `partner` is whose trade was
/// told of last, by unique id and name.
pub fn tell_trade(
    state: Res<ExchangeState>,
    mut completed: MessageReader<ExchangeCompleted>,
    mut partner: Local<Option<(u32, String)>>,
    (entities, near): (
        Res<NetworkEntities>,
        Query<(&DisplayName, Option<&GuildTag>)>,
    ),
    (friends, guild): (Res<FriendRoster>, Res<GuildRoster>),
    tables: Res<Tables>,
    (mut log, mut toasts): (ResMut<SystemMessageLog>, MessageWriter<ShowToast>),
) {
    let text = |(key, english): (&str, &str)| tables.ui_strings.get_or(key, english).to_string();
    if completed.read().count() > 0 {
        if let Some((_, name)) = partner.take() {
            toasts.write(ShowToast::new(ToastKind::Warning, text(DONE_TOAST)));
            log.tell(format_template(&text(DONE), &[name.as_str()]));
        }
    }
    let session = state.session.as_ref();
    let now = session.map(|session| session.partner_unique_id);
    if now == partner.as_ref().map(|(id, _)| *id) {
        return;
    }
    let there = now.and_then(|id| entities.get(id));
    let there = there.and_then(|entity| near.get(entity).ok());
    let called = || there.map_or_else(String::new, |(name, _)| name.0.clone());
    *partner = now.map(|id| (id, called()));
    let Some((_, name)) = partner.as_ref() else {
        return;
    };
    let tag = there.and_then(|(_, tag)| tag);
    log.tell(format_template(&text(BEGAN), &[name.as_str()]));
    if !is_known((name, tag), &friends, &guild) {
        toasts.write(ShowToast::new(ToastKind::Warning, text(STRANGER)));
        log.tell(text(STRANGER));
    }
}

/// Who confirms first reads that it should look at the other and what it gives.
pub fn tell_to_check(
    state: Res<ExchangeState>,
    mut confirmed: Local<bool>,
    tables: Res<Tables>,
    (mut log, mut toasts): (ResMut<SystemMessageLog>, MessageWriter<ShowToast>),
) {
    let session = state.session.as_ref();
    let before = *confirmed;
    *confirmed = session.is_some_and(|session| session.own_confirmed);
    let is_first = session.is_some_and(|session| !session.partner_confirmed);
    if *confirmed && !before && is_first {
        let text = tables.ui_strings.get_or(CHECK.0, CHECK.1).to_string();
        toasts.write(ShowToast::new(ToastKind::Warning, text.clone()));
        log.tell(text);
    }
}

/// Whether the player has somebody of this name and guild for a friend, or in its
/// guild or union `[F OpenVSRO, e404152d5: CIFExchange::IsTrustedPartner]`.
fn is_known(
    (name, tag): (&str, Option<&GuildTag>),
    friends: &FriendRoster,
    guild: &GuildRoster,
) -> bool {
    let mut union = guild.union.iter().flat_map(|union| &union.guilds);
    friends.friends.iter().any(|friend| friend.name == name)
        || guild.member(name).is_some()
        || tag.is_some_and(|tag| union.any(|guild| guild.name == tag.name))
}

#[cfg(test)]
mod test {
    use packets::agent::friend::FriendEntry;
    use packets::agent::guild_union::{UnionData, UnionGuild};

    use super::*;
    use crate::plugins::hud::exchange::model::ExchangeSession;
    use crate::plugins::net::entities::NetworkId;

    const PARTNER: u32 = 7;

    fn lines(app: &App) -> Vec<String> {
        let log = app.world().resource::<SystemMessageLog>();
        log.iter().map(|line| line.text.clone()).collect()
    }

    fn toasts(app: &mut App) -> Vec<String> {
        let mut toasts = app.world_mut().resource_mut::<Messages<ShowToast>>();
        toasts.drain().map(|toast| toast.text).collect()
    }

    /// Gilgamesh is of the guild Uruk. The player has one friend, and its union one
    /// guild.
    #[test]
    fn the_player_reads_that_a_trade_began_and_that_it_is_done() {
        for (friend, ally, warns) in [
            ("Gilgamesh", "Kish", false),
            ("Humbaba", "Uruk", false),
            ("Humbaba", "Kish", true),
        ] {
            let mut app = App::new();
            app.init_resource::<ExchangeState>()
                .init_resource::<NetworkEntities>()
                .init_resource::<GuildRoster>()
                .init_resource::<SystemMessageLog>()
                .init_resource::<Tables>()
                .insert_resource(FriendRoster {
                    friends: vec![FriendEntry {
                        char_id: 1,
                        name: friend.into(),
                        char_model: 1907,
                        is_offline: false,
                    }],
                })
                .add_message::<ExchangeCompleted>()
                .add_message::<ShowToast>()
                .add_systems(Update, tell_trade);
            app.world_mut().resource_mut::<GuildRoster>().union = Some(UnionData {
                union_id: 1,
                crest: 0,
                master_guild: 2,
                guilds: vec![UnionGuild {
                    guild_id: 2,
                    name: ally.into(),
                    level: 1,
                    master: "Enki".into(),
                    master_ref_id: 1907,
                    member_count: 1,
                }],
            });
            let tag = GuildTag {
                name: "Uruk".into(),
                granted_nick: String::new(),
            };
            let name = DisplayName("Gilgamesh".into());
            app.world_mut().spawn((NetworkId(PARTNER), name, tag));

            let trade = |app: &mut App, session| {
                app.world_mut().resource_mut::<ExchangeState>().session = session;
                app.update();
                app.update();
            };
            trade(&mut app, Some(ExchangeSession::new(PARTNER)));
            let warning = warns.then_some(STRANGER.1);
            let mut told = vec!["You started to exchange with [Gilgamesh]."];
            told.extend(warning);
            assert_eq!(lines(&app), told);
            assert_eq!(toasts(&mut app), Vec::from_iter(warning));

            app.world_mut().write_message(ExchangeCompleted);
            trade(&mut app, None);
            told.push("Exchanging with [Gilgamesh] is completed.");
            assert_eq!(lines(&app), told);
            assert_eq!(toasts(&mut app), [DONE_TOAST.1]);

            trade(&mut app, Some(ExchangeSession::new(PARTNER)));
            trade(&mut app, None);
            assert_eq!(lines(&app).len(), told.len() + 1 + warning.iter().count());
        }
    }

    #[test]
    fn who_confirms_first_reads_to_check_the_other() {
        for partner_confirmed in [false, true] {
            let mut app = App::new();
            app.init_resource::<ExchangeState>()
                .init_resource::<SystemMessageLog>()
                .init_resource::<Tables>()
                .add_message::<ShowToast>()
                .add_systems(Update, tell_to_check);
            let session = ExchangeSession {
                partner_confirmed,
                ..ExchangeSession::new(PARTNER)
            };
            app.world_mut().resource_mut::<ExchangeState>().session = Some(session);
            app.update();
            assert_eq!(toasts(&mut app).len(), 0);

            let mut state = app.world_mut().resource_mut::<ExchangeState>();
            state.session.as_mut().unwrap().own_confirmed = true;
            app.update();
            app.update();
            let told = Vec::from_iter((!partner_confirmed).then_some(CHECK.1));
            assert_eq!(lines(&app), told);
            assert_eq!(toasts(&mut app), told);
        }
    }
}
