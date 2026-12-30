//! "Will you destroy the selected transport?" — the confirm in front of letting
//! a transport go, which drops its goods on the ground.
//!
//! Idea: that is destructive and irreversible, and the original says so in its
//! own words first. The bar opens this box for every transport, loaded or not,
//! and only its Yes writes the command; a horse and a pet go at once
//! [F OpenVSRO, e404152d5: CIFCOSCommand::ExecuteCommand].
//!
//! The box is the one yes/no box of [`crate::plugins::hud::yes_no`]. The
//! sentences are the player's own rows of `textdata/textuisystem.txt`:
//! `UIIT_MSG_COS_CLEAN_CONFIRM1` **L531** and `UIIT_MSG_COS_CLEAN_CONFIRM2`
//! **L532**.

use bevy::prelude::*;

use crate::plugins::cos::{ActiveCosList, CosCommand};
use crate::plugins::hud::yes_no::{Answered, Asker, UiText, YesNo};

/// `(key, shipped English)`, a row of the box each. The English is what the key carries in the
/// player's own `textuisystem.txt`; a loaded row always wins.
const QUESTION: &[UiText] = &[
    (
        "UIIT_MSG_COS_CLEAN_CONFIRM1",
        "If transport is destroyed, all goods will be dropped on the ground.",
    ),
    (
        "UIIT_MSG_COS_CLEAN_CONFIRM2",
        "Will you destroy the selected transport?",
    ),
];

/// The pending destructive unsummon, or `None` when no question is up.
#[derive(Resource, Default)]
pub struct CosUnsummonConfirm {
    /// COS unique id a yes will dismiss.
    pub pending: Option<u32>,
}

/// Ask while an unsummon waits, and take the question back when it goes without an answer. A yes
/// is the only place the destructive command is written; a no keeps the transport.
pub fn sync_cos_unsummon_confirm(
    mut confirm: ResMut<CosUnsummonConfirm>,
    mut question: ResMut<YesNo>,
    mut answers: MessageReader<Answered>,
    mut commands_out: MessageWriter<CosCommand>,
) {
    if confirm.is_changed() {
        if confirm.pending.is_some() {
            question.ask(Asker::UnsummonTransport, QUESTION);
        } else {
            question.withdraw(Asker::UnsummonTransport);
        }
    }
    for answer in answers.read() {
        if answer.asker != Asker::UnsummonTransport {
            continue;
        }
        if let Some(uid) = confirm.pending.take().filter(|_| answer.yes) {
            info!("cos: unsummon of transport {uid} confirmed");
            commands_out.write(CosCommand::Unsummon(uid));
        }
    }
}

/// A summon that vanished on its own (server unsummon, zone change) takes its
/// pending question with it — otherwise Yes would name a COS that is gone.
pub fn drop_stale_unsummon_confirm(
    list: Res<ActiveCosList>,
    mut confirm: ResMut<CosUnsummonConfirm>,
) {
    if confirm.pending.is_some_and(|uid| list.get(uid).is_none()) {
        confirm.pending = None;
    }
}

/// Leaving the world drops the waiting unsummon; the box goes with the scene.
pub fn cleanup_cos_unsummon_confirm(mut confirm: ResMut<CosUnsummonConfirm>) {
    confirm.pending = None;
}

#[cfg(test)]
mod test {
    use bevy::ui_widgets::Activate;

    use super::*;
    use crate::plugins::cos::CosStatus;
    use crate::plugins::hud::message_box::testing::{box_app, control, text_on};
    use crate::plugins::hud::yes_no::testing::{file_comes, the_box, NO, WORDS, YES};
    use packets::agent::pet::CosKind;

    /// Transport 7 is out, its unsummon waits, and the box has its file.
    fn asked() -> App {
        let mut app = box_app();
        let transport = CosStatus {
            unique_id: 7,
            ref_id: 1,
            kind: CosKind::Transport,
            name: None,
            hp: 1,
            hp_max: 1,
            local_only: true,
        };
        app.init_resource::<CosUnsummonConfirm>()
            .insert_resource(ActiveCosList(vec![transport]))
            .add_message::<CosCommand>()
            .add_systems(
                Update,
                (drop_stale_unsummon_confirm, sync_cos_unsummon_confirm).chain(),
            );
        the_box(&mut app);
        app.world_mut().resource_mut::<CosUnsummonConfirm>().pending = Some(7);
        app.update();
        file_comes(&mut app);
        app
    }

    fn sent(app: &mut App) -> String {
        let mut sent = app.world_mut().resource_mut::<Messages<CosCommand>>();
        format!("{:?}", sent.drain().collect::<Vec<_>>())
    }

    #[test]
    fn only_a_yes_lets_the_transport_go() {
        for (answer, goes) in [(YES, "[Unsummon(7)]"), (NO, "[]")] {
            let mut app = asked();
            let words = text_on(app.world_mut(), WORDS).expect("the question");
            assert!(words.starts_with("If transport is destroyed"), "{words}");
            let entity = control(app.world_mut(), answer).expect("the box is drawn");
            app.world_mut().trigger(Activate { entity });
            app.update();
            assert_eq!(control(app.world_mut(), answer), None, "the box is gone");
            assert_eq!(app.world().resource::<CosUnsummonConfirm>().pending, None);
            assert_eq!(sent(&mut app), goes);
        }
    }

    /// A COS that vanished while the box was up takes it along, or Yes
    /// would destroy a transport that is already gone.
    #[test]
    fn a_vanished_summon_takes_its_question_with_it() {
        let mut app = asked();
        let is_up = control(app.world_mut(), YES).is_some();
        assert!(is_up, "still summoned: the box stays");

        app.world_mut().resource_mut::<ActiveCosList>().0.clear();
        // The box follows its question at most a frame later.
        app.update();
        app.update();
        assert_eq!(control(app.world_mut(), YES), None, "gone: so is the box");
        assert_eq!(app.world().resource::<CosUnsummonConfirm>().pending, None);
        assert_eq!(sent(&mut app), "[]");
    }
}
