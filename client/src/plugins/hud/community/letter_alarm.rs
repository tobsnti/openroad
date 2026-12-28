//! The mark of a new letter (`GDR_LETTER_ALARM_GUIDE:CIFLetterAlarmGuide`,
//! `ginterface.txt:1054`). A letter that comes while its page does not show
//! lights it, and it stands at the edge of the screen until the page does. A
//! press on it opens the page [F OpenVSRO, e404152d5].

use bevy::prelude::*;
use bevy::ui_widgets::Activate;

use crate::plugins::hud::community::mailbox::Letters;
use crate::plugins::hud::community::model::{CommunityPage, CommunityState};
use crate::plugins::hud::edge_marks::{mark, EdgeMarks};

const ART: [&str; 2] = [
    "media://icon/etc/letteralarm_1.ddj",
    "media://icon/etc/letteralarm_2.ddj",
];

#[derive(Component)]
pub struct LetterAlarm;

/// Light the mark, or put it out.
pub fn apply_letter_alarm(
    mut commands: Commands,
    asset_server: Res<AssetServer>,
    state: Res<CommunityState>,
    mut letters: ResMut<Letters>,
    marks: Query<Entity, With<LetterAlarm>>,
    rows: Query<Entity, With<EdgeMarks>>,
) {
    if letters.unseen && state.shows(CommunityPage::Letter) {
        letters.unseen = false;
    }
    if !letters.unseen {
        for mark in &marks {
            commands.entity(mark).despawn();
        }
        return;
    }
    let Some(row) = rows.iter().next().filter(|_| marks.is_empty()) else {
        return;
    };
    commands
        .spawn((
            LetterAlarm,
            Name::from("Letter Alarm"),
            mark(&asset_server, ART),
            ChildOf(row),
        ))
        .observe(|_: On<Activate>, mut state: ResMut<CommunityState>| {
            state.open = true;
            state.page = CommunityPage::Letter;
        });
}

#[cfg(test)]
mod tests {
    use packets::agent::friend::FriendUpdate;
    use packets::agent::ingame::ServerTime;

    use super::*;
    use crate::plugins::hud::window_smoke::hud_app;

    /// Through the whole HUD.
    #[test]
    fn a_new_letter_lights_a_mark_until_its_page_shows() {
        let mut app = hud_app();
        let marks_after = |app: &mut App, letters: usize| {
            for _ in 0..letters {
                app.world_mut().write_message(FriendUpdate::Letter {
                    sender: "Devi".into(),
                    char_model: 1907,
                    sent: ServerTime { packed: 0 },
                });
            }
            app.update();
            app.update();
            let mut marks = app
                .world_mut()
                .query_filtered::<Entity, With<LetterAlarm>>();
            marks.iter(app.world()).collect::<Vec<_>>()
        };
        assert!(marks_after(&mut app, 0).is_empty());
        let lit = marks_after(&mut app, 2);
        assert_eq!(lit.len(), 1);
        assert_eq!(marks_after(&mut app, 1), lit);

        app.world_mut().trigger(Activate { entity: lit[0] });
        assert!(marks_after(&mut app, 0).is_empty());
        let state = app.world().resource::<CommunityState>();
        assert!(state.shows(CommunityPage::Letter));
        assert!(marks_after(&mut app, 1).is_empty());
    }
}
