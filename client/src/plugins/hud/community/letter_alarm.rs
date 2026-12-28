//! The mark of a new letter (`GDR_LETTER_ALARM_GUIDE:CIFLetterAlarmGuide`,
//! `ginterface.txt:1054`). A letter that comes while its page does not show
//! lights it, and it stands under the minimap until the page does. A press on it
//! opens the page [F OpenVSRO, e404152d5].
//!
//! The original has a row of such marks there, for events and quests too. This is
//! the first one here, so it has the first place of that row.

use bevy::picking::hover::Hovered;
use bevy::prelude::*;
use bevy::ui::UiTargetCamera;
use bevy::ui_widgets::{Activate, Button};

use crate::plugins::hud::community::mailbox::Letters;
use crate::plugins::hud::community::model::{CommunityPage, CommunityState};
use crate::plugins::hud::community::page::image;
use crate::plugins::hud::game_window::abs_node;
use crate::plugins::hud::layer;
use crate::plugins::hud::scale::hud_scale;

/// The first place of the row, from the top right corner of the screen
/// [F OpenVSRO, e404152d5].
const LEFT: f32 = -48.0;
const TOP: f32 = 180.0;
const SIDE: f32 = 40.0;

const MARK_DDJ: &str = "media://icon/etc/letteralarm_1.ddj";
/// Lies over the mark, and comes and goes.
const GLOW_DDJ: &str = "media://icon/etc/letteralarm_2.ddj";

#[derive(Component)]
pub struct LetterAlarm;

#[derive(Component)]
pub struct LetterAlarmGlow;

/// Light the mark, or put it out.
pub fn apply_letter_alarm(
    mut commands: Commands,
    asset_server: Res<AssetServer>,
    state: Res<CommunityState>,
    mut letters: ResMut<Letters>,
    marks: Query<Entity, With<LetterAlarm>>,
    cameras: Query<Entity, With<Camera2d>>,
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
    let Some(camera) = cameras.iter().next().filter(|_| marks.is_empty()) else {
        return;
    };
    let s = hud_scale();
    let picture = |path: &str| image(&asset_server, (0.0, 0.0, SIDE, SIDE), s, path.into());
    commands
        .spawn((
            LetterAlarm,
            Name::from("Letter Alarm"),
            Node {
                position_type: PositionType::Absolute,
                right: Val::ZERO,
                top: Val::ZERO,
                ..default()
            },
            layer::STANDING,
            UiTargetCamera(camera),
        ))
        .with_children(|corner| {
            corner
                .spawn((
                    Button,
                    Hovered::default(),
                    abs_node((LEFT, TOP, SIDE, SIDE), s),
                    children![picture(MARK_DDJ), (LetterAlarmGlow, picture(GLOW_DDJ))],
                ))
                .observe(|_: On<Activate>, mut state: ResMut<CommunityState>| {
                    state.open = true;
                    state.page = CommunityPage::Letter;
                });
        });
}

pub fn pulse_letter_alarm(
    time: Res<Time>,
    mut glows: Query<&mut ImageNode, With<LetterAlarmGlow>>,
) {
    for mut glow in &mut glows {
        glow.color.set_alpha(pulse(time.elapsed_secs()));
    }
}

/// The glow comes within half a second and goes within another
/// [F OpenVSRO, e404152d5].
pub(in crate::plugins::hud) fn pulse(seconds: f32) -> f32 {
    1.0 - (seconds.fract() * 2.0 - 1.0).abs()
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

        let button = app.world().get::<Children>(lit[0]).unwrap()[0];
        app.world_mut().trigger(Activate { entity: button });
        assert!(marks_after(&mut app, 0).is_empty());
        let state = app.world().resource::<CommunityState>();
        assert!(state.shows(CommunityPage::Letter));
        assert!(marks_after(&mut app, 1).is_empty());
    }

    #[test]
    fn the_glow_comes_and_goes_within_a_second() {
        let glow = [0.0, 0.25, 0.5, 0.75, 7.0].map(pulse);
        assert_eq!(glow, [0.0, 0.5, 1.0, 0.5, 0.0]);
    }
}
