//! The academy of the player, as the server tells it: all of it in 0x3C81, and in the answer to a
//! founding or an invitation, and what changes in 0x3C80 ([`update`]). [`savings`] has the points
//! that it brings, and [`news`] what the player reads of it.

mod news;
pub mod savings;
mod update;

use bevy::prelude::*;

use packets::agent::academy::{
    Academy, AcademyCreationRequest, AcademyCreationResponse, AcademyData, AcademyDisbandAck,
    AcademyDisbandRequest, AcademyExpelAck, AcademyExpelRequest, AcademyForcedGraduationAck,
    AcademyForcedGraduationRequest, AcademyGraduateAck, AcademyGraduateRequest, AcademyInviteAck,
    AcademyLeaveAck, AcademyLeaveRequest, AcademyMember, AcademyNoticeEditAck,
    AcademyNoticeEditRequest, ACADEMY_LEADER,
};
use packets::agent::academy_savings::AcademyPassRequest;
use packets::agent::ingame::AcademyInviteRequest;

use self::news::{ASKED, FOUNDED};
use crate::net::out::NetOut;
use crate::plugins::error_text::Refusal;
use crate::plugins::net::entities::{DisplayName, NetworkEntities};
use crate::plugins::net::news::{News, NewsTeller};

/// The academy of the player; `None` while it is in none.
#[derive(Resource, Default, Debug)]
pub struct AcademyRoster(pub Option<Academy>);

impl AcademyRoster {
    /// The member of this name. No packet says which one the player is.
    pub fn member(&self, name: &str) -> Option<&AcademyMember> {
        let members = &self.0.as_ref()?.members;
        members.iter().find(|member| member.name == name)
    }

    pub fn by_id(&self, member_id: u32) -> Option<&AcademyMember> {
        let members = &self.0.as_ref()?.members;
        members.iter().find(|member| member.member_id == member_id)
    }

    pub fn is_led_by(&self, name: &str) -> bool {
        let member = self.member(name);
        member.is_some_and(|member| member.role == ACADEMY_LEADER)
    }
}

/// The player has come into an academy, or is in it no more.
#[derive(Message, Clone, Copy, Debug, PartialEq, Eq)]
pub enum Membership {
    Founded,
    Entered,
    Over,
}

/// What the player wants of an academy.
#[derive(Message, Clone, Debug, PartialEq, Eq)]
pub enum AcademyAction {
    /// 0x7470, of the keeper of a warehouse with this unique id.
    Found { npc: u32 },
    /// 0x7471, the leader's alone.
    Disband,
    /// 0x7472, to the player with this unique id.
    Invite(u32),
    /// 0x7473, the leader's alone. It names the member.
    Expel(String),
    /// 0x7474, for everybody but the leader.
    Leave,
    /// 0x7475, for everybody but the leader, with what an apprentice thinks of the academy: 0 to
    /// 4, for the best.
    Graduate(u8),
    /// 0x7476, the leader's alone. It names the member.
    HaveGraduate(String),
    /// 0x7477, the leader's alone.
    EditNotice { title: String, notice: String },
    /// 0x7483, of an apprentice, with the leader.
    ShareSavings,
}

fn send_academy_actions(
    mut reader: MessageReader<AcademyAction>,
    out: NetOut,
    (entities, names): (Res<NetworkEntities>, Query<&DisplayName>),
    mut news: NewsTeller,
) {
    for action in reader.read() {
        info!("academy: sending {action:?}");
        match action.clone() {
            AcademyAction::Found { npc } => out.send(AcademyCreationRequest { npc_unique_id: npc }),
            AcademyAction::Disband => out.send(AcademyDisbandRequest),
            AcademyAction::Invite(unique_id) => {
                let player = entities.get(unique_id);
                if let Some(name) = player.and_then(|player| names.get(player).ok()) {
                    news.tell(News(ASKED, vec![name.0.clone()]));
                }
                out.send(AcademyInviteRequest { unique_id })
            }
            AcademyAction::Expel(member_name) => out.send(AcademyExpelRequest { member_name }),
            AcademyAction::Leave => out.send(AcademyLeaveRequest),
            AcademyAction::Graduate(rating) => out.send(AcademyGraduateRequest { rating }),
            AcademyAction::HaveGraduate(member_name) => {
                out.send(AcademyForcedGraduationRequest { member_name })
            }
            AcademyAction::EditNotice { title, notice } => {
                out.send(AcademyNoticeEditRequest { title, notice })
            }
            AcademyAction::ShareSavings => out.send(AcademyPassRequest),
        };
    }
}

/// 0x3C81: the whole academy, at every entry into the world.
fn on_academy_data(mut reader: MessageReader<AcademyData>, mut roster: ResMut<AcademyRoster>) {
    for data in reader.read() {
        roster.0 = Some(data.academy.clone());
    }
}

/// 0xB470: the academy that the player founded, or why it did not.
fn on_academy_created(
    mut reader: MessageReader<AcademyCreationResponse>,
    mut roster: ResMut<AcademyRoster>,
    mut memberships: MessageWriter<Membership>,
    mut refusals: MessageWriter<Refusal>,
    mut news: NewsTeller,
) {
    for answer in reader.read() {
        if let Some(academy) = &answer.academy {
            roster.0 = Some(academy.clone());
            memberships.write(Membership::Founded);
            news.tell(News(FOUNDED, Vec::new()));
        }
        if let Some(code) = answer.error_code {
            refuse("found", code, &mut refusals);
        }
    }
}

/// The answers to the other actions. Only a refusal is news: what a success changes comes in
/// 0x3C80 [F OpenVSRO, e404152d5].
fn on_academy_acks(
    mut ends: MessageReader<AcademyDisbandAck>,
    mut invites: MessageReader<AcademyInviteAck>,
    mut expels: MessageReader<AcademyExpelAck>,
    mut leaves: MessageReader<AcademyLeaveAck>,
    mut graduations: MessageReader<AcademyGraduateAck>,
    mut forced: MessageReader<AcademyForcedGraduationAck>,
    mut notices: MessageReader<AcademyNoticeEditAck>,
    mut refusals: MessageWriter<Refusal>,
) {
    for code in ends.read().filter_map(|ack| ack.error_code) {
        refuse("disband", code, &mut refusals);
    }
    for code in invites.read().filter_map(|ack| ack.error_code) {
        refuse("invite", code, &mut refusals);
    }
    for code in expels.read().filter_map(|ack| ack.error_code) {
        refuse("expel", code, &mut refusals);
    }
    for code in leaves.read().filter_map(|ack| ack.error_code) {
        refuse("leave", code, &mut refusals);
    }
    for code in graduations.read().filter_map(|ack| ack.error_code) {
        refuse("graduate", code, &mut refusals);
    }
    for code in forced.read().filter_map(|ack| ack.error_code) {
        refuse("have a member graduate", code, &mut refusals);
    }
    for code in notices.read().filter_map(|ack| ack.error_code) {
        refuse("change the notice", code, &mut refusals);
    }
}

/// A refusal goes to the player by its code; the log keeps one that has no text.
pub fn refuse(what: &str, code: u16, refusals: &mut MessageWriter<Refusal>) {
    warn!("academy: could not {what} (error {code:#06x})");
    refusals.write(Refusal::Academy(code));
}

pub struct AcademyPlugin;

impl Plugin for AcademyPlugin {
    fn build(&self, app: &mut App) {
        // What changes comes after the record it changes.
        let records = (
            on_academy_data,
            on_academy_created,
            update::on_academy_update,
            savings::end_with_members.run_if(resource_changed::<AcademyRoster>),
            savings::on_academy_points,
        )
            .chain();
        app.init_resource::<AcademyRoster>()
            .init_resource::<savings::AcademyPoints>()
            .add_message::<AcademyAction>()
            .add_message::<Membership>()
            .add_message::<Refusal>()
            .add_systems(Update, (records, on_academy_acks, send_academy_actions));
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use packets::agent::academy::{AcademyDate, AcademyPlace, AcademyUpdate};
    use packets::agent::academy_savings::{
        AcademyGiftTime, AcademyGifts, AcademySavings, AcademySavingsTime,
    };
    use packets::agent::ingame::ReceiveExperience;

    use super::*;
    use crate::plugins::hud::system_message::model::SystemMessageLog;
    use crate::plugins::net::entities::NetworkId;

    pub(crate) fn member(member_id: u32, name: &str, role: u8) -> AcademyMember {
        AcademyMember {
            academy_id: 3,
            member_id,
            ref_id: 1907,
            name: name.into(),
            role,
            joined_at_level: 40,
            joined: AcademyDate::default(),
            level: 40,
            highest_level: 40,
            honor_points: 0,
            offline: false,
            place: AcademyPlace::default(),
            shown_name: name.into(),
        }
    }

    pub(crate) fn academy(members: Vec<AcademyMember>) -> Academy {
        Academy {
            academy_id: 3,
            founded: AcademyDate::default(),
            honor_rank: 0,
            notice_title: String::new(),
            notice: String::new(),
            members,
        }
    }

    /// A client that knows an academy and nothing else.
    pub(super) fn academy_app() -> App {
        let mut app = App::new();
        app.add_plugins(AcademyPlugin)
            .init_resource::<Time>()
            .init_resource::<NetworkEntities>()
            .init_resource::<SystemMessageLog>()
            .add_message::<AcademyData>()
            .add_message::<AcademyCreationResponse>()
            .add_message::<AcademyDisbandAck>()
            .add_message::<AcademyInviteAck>()
            .add_message::<AcademyExpelAck>()
            .add_message::<AcademyLeaveAck>()
            .add_message::<AcademyGraduateAck>()
            .add_message::<AcademyForcedGraduationAck>()
            .add_message::<AcademyNoticeEditAck>()
            .add_message::<AcademyUpdate>()
            .add_message::<AcademySavings>()
            .add_message::<AcademySavingsTime>()
            .add_message::<AcademyGifts>()
            .add_message::<AcademyGiftTime>()
            .add_message::<ReceiveExperience>();
        app
    }

    pub(super) fn told(app: &App) -> Vec<&str> {
        let log = app.world().resource::<SystemMessageLog>();
        log.iter().map(|line| line.text.as_str()).collect()
    }

    /// The answer to a founding is the only one that carries the record.
    #[test]
    fn a_founding_fills_the_record_and_a_refusal_reaches_the_player() {
        let mut app = academy_app();
        app.world_mut().write_message(AcademyCreationResponse {
            result: 1,
            academy: Some(academy(vec![member(7, "Me", ACADEMY_LEADER)])),
            error_code: None,
            seconds_left: None,
        });
        app.world_mut()
            .write_message(AcademyLeaveAck::of(Err(0x6821)));
        app.update();
        assert!(app.world().resource::<AcademyRoster>().is_led_by("Me"));
        assert_eq!(told(&app), ["An Academy has been established."]);
        let mut refusals = app.world_mut().resource_mut::<Messages<Refusal>>();
        assert!(refusals
            .drain()
            .any(|refusal| matches!(refusal, Refusal::Academy(0x6821))));
    }

    #[test]
    fn the_player_reads_who_is_asked_in() {
        let mut app = academy_app();
        let who = (NetworkId(9), DisplayName("Grunt".into()));
        app.world_mut().spawn(who);
        app.world_mut().write_message(AcademyAction::Invite(9));
        app.update();
        let line = "Request for Academy registration to [Grunt] is in process.";
        assert_eq!(told(&app), [line]);
    }
}
