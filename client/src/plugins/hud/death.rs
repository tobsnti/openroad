//! The death of the own character: the box with its ways up, and the lock of the
//! world while it is dead.
//!
//! `combat` sets [`PlayerDeath`] when the server tells of the death (0x3011, and
//! the life state in 0x30BF) and clears it when the character lives again.
//! [`player_is_dead`] keeps the world from being clicked until then.
//!
//! The box is one of the original's message boxes, with its places, pictures and
//! words [F OpenVSRO, e404152d5: CIFMessageBox]. Any answer closes it, and a click
//! on the own corpse brings it back (#236).

use std::time::Duration;

use bevy::camera::primitives::Aabb;
use bevy::ecs::system::SystemParam;
use bevy::prelude::*;
use bevy::text::LineHeight;
use bevy::ui::InteractionDisabled;
use bevy::ui_widgets::Activate;

use packets::agent::prelude::{CharacterDied, GetUpRequest};

use crate::assets::resinfo::interface_text::Value;
use crate::net::out::NetOut;
use crate::plugins::combat::DamagePopup;
use crate::plugins::config::ClientConfig;
use crate::plugins::cursor::interactions::{ray_intersects_aabb, transform_aabb_to_world};
use crate::plugins::cursor::{pointer_over_ui, GameCursorCamera};
use crate::plugins::error_text::Shown;
use crate::plugins::hud::hints::{Ask, Kind};
use crate::plugins::hud::message_box::{change, MessageBoxes};
use crate::plugins::hud::modal_dialog::plate_node;
use crate::plugins::hud::player_mini_info::PlayerVitals;
use crate::plugins::hud::scale::{hud_scale, text_px};
use crate::plugins::net::character_info::CharacterInfo;
use crate::plugins::net::entities::DisplayName;
use crate::plugins::net::guild::GuildRoster;
use crate::plugins::net::news::{News, NewsTeller, Row};
use crate::plugins::net::siege::{FortressHolders, FortressWar};
use crate::plugins::player::Player;
use crate::plugins::teams::Team;
use crate::scenes::intro_v2::fill_placeholders;

/// The section of `ifmessagebox.txt`, and the `ID`s of the controls in it.
const SECTION: &str = "MsgBoxINIF";
const PICTURE: i32 = 1;
const FALLEN: i32 = 9;
const CHOOSE: i32 = 2;
const LEFT: i32 = 200;
const RIGHT: i32 = 201;
const SHOWN: [i32; 5] = [PICTURE, FALLEN, CHOOSE, LEFT, RIGHT];

/// The original draws this box larger than the file has it, and moves the
/// controls.
const SIZE: (f32, f32) = (400.0, 210.0);
const PLACES: [(i32, [i32; 4]); 5] = [
    (PICTURE, [128, 43, 148, 52]),
    (FALLEN, [0, 117, 400, 16]),
    (CHOOSE, [0, 134, 400, 20]),
    (LEFT, [22, 168, 176, 24]),
    (RIGHT, [202, 168, 176, 24]),
];

const PICTURE_DDJ: &str = "media://interface/messagebox/msgbox_rebirth.ddj";
const BUTTON_ART: &str = "messagebox/msgbox_rebirth_button";
/// The original writes the captions of the buttons with 12 px. Our letters are
/// wider, and the longest caption would lie on the frame.
const CAPTION_PX: f32 = 11.0;

const FALLEN_LINE: (&str, &str) = (
    "UIIT_MSG_MSGBOX_ASK_SELF_REBIRTH_1",
    "Your character can't move now.",
);
const CHOOSE_LINE: (&str, &str) = (
    "UIIT_MSG_MSGBOX_ASK_SELF_REBIRTH_2",
    "How do you want to come back to life?",
);
const PRESENT_POINT_LABEL: (&str, &str) = (
    "UIIT_MSG_MSGBOX_REBIRTH_STANDING_BUTTON",
    "Resurrect right here",
);
const WAIT_FOR_HELP_LABEL: (&str, &str) = (
    "UIIT_MSG_MSGBOX_REBIRTH_HELP_BUTTON",
    "Wait for someone's help",
);
const SPECIFIED_POINT_LABEL: (&str, &str) = (
    "UIIT_MSG_MSGBOX_REBIRTH_POINT_BUTTON",
    "Resurrect at your return point",
);
const CAMP_LABEL: (&str, &str) = ("UIIT_MSG_FLAGWAR_GO_TO_REVIVAL", "Resurrect at your camp.");

/// Who falls in the war for a fortress cannot come back for so long [F OpenVSRO, e404152d5].
const WAR_WAIT: Duration = Duration::from_secs(15);
const WAR_WAIT_NOTICE: Row = Row(
    Shown::Notice,
    "UIIT_MSG_FORT_REVIVE_COUNT",
    "%d seconds till resurrection.",
);
/// The box is higher then, by the words for that war. The original gives each of them a line that
/// they do not fit in; ours are one text that wraps.
const WAR_EXTRA: i32 = 64;
const WAR_LINES: [(&str, &str); 2] = [
    (
        "UIIT_MSG_FORT_REVIVE_PENALTY_TEXT_01",
        "You can resurrect 15 seconds after your death, ",
    ),
    (
        "UIIT_MSG_FORT_REVIVE_PENALTY_TEXT_02",
        "and after three minutes it happens by itself.",
    ),
];
const HOLDER_LINE: (&str, &str) = (
    "UIIT_MSG_FORT_REVIVE_TEXT_03",
    "The point takes you to the Gate of Resurrection inside the fortress.",
);
const DEFENDER_LINE: (&str, &str) = (
    "UIIT_MSG_FORT_REVIVE_TEXT_04",
    "The point takes you to the Gate of Fortress inside the fortress.",
);
const ATTACKER_LINE: (&str, &str) = (
    "UIIT_MSG_FORT_REVIVE_TEXT_NEW_01",
    "You come back at the command post tent. If you pick no tent, you come back before the Gate of Fortress.",
);

/// Local-player death flag. Set by `combat::on_entity_state_update` on a 0x30BF
/// life→Dead for the player's own uid; cleared on life→Alive (revive).
#[derive(Resource, Default)]
pub struct PlayerDeath {
    pub dead: bool,
    /// The kind of the death by 0x3011, 0 until that comes.
    pub cause: u8,
    /// The box has its answer: still dead and still input-locked, but the box is
    /// out of the way until the corpse is clicked again (#236). Reset by
    /// [`Self::set_dead`] on a fresh death.
    pub window_hidden: bool,
}

impl PlayerDeath {
    /// Enter the death state. Only an alive→dead transition un-hides the
    /// window, so the repeated death pushes (0x3011 *and* 0x30BF both raise
    /// the flag for one death) cannot pop a box the player dismissed.
    pub fn set_dead(&mut self) {
        if !self.dead {
            self.window_hidden = false;
        }
        self.dead = true;
    }

    /// Revive: leave the death state and re-arm the window for the next death.
    pub fn set_alive(&mut self) {
        *self = Self::default();
    }

    /// The window is on screen: dead, and not dismissed to wait for help.
    fn window_visible(&self) -> bool {
        self.dead && !self.window_hidden
    }
}

/// What the two buttons say, and what each asks of the server. The left one always
/// asks for the return point: after a death in free battle the server raises the
/// character on the spot all the same, and in a team in the camp of that.
fn ways_up(
    cause: u8,
    highest_level: u8,
    in_team: bool,
) -> [((&'static str, &'static str), Option<GetUpRequest>); 2] {
    let left = match cause {
        _ if in_team => CAMP_LABEL,
        CharacterDied::FREE_BATTLE => PRESENT_POINT_LABEL,
        _ => SPECIFIED_POINT_LABEL,
    };
    let right = if highest_level <= GetUpRequest::PRESENT_POINT_UP_TO {
        (PRESENT_POINT_LABEL, Some(GetUpRequest::present_point()))
    } else {
        (WAIT_FOR_HELP_LABEL, None)
    };
    [(left, Some(GetUpRequest::return_to_town())), right]
}

/// The side of the player's guild in the war for a fortress.
#[derive(SystemParam)]
pub struct WarSide<'w> {
    guild: Res<'w, GuildRoster>,
    holders: Res<'w, FortressHolders>,
    war: Res<'w, FortressWar>,
}

impl WarSide<'_> {
    /// Where the fallen of that side come back to [F OpenVSRO, e404152d5].
    fn line(&self) -> (&'static str, &'static str) {
        match &self.guild.data {
            Some(guild) if self.holders.held_by(&guild.name).is_some() => HOLDER_LINE,
            Some(guild) if self.war.is_defended_by(guild.guild_id) => DEFENDER_LINE,
            _ => ATTACKER_LINE,
        }
    }
}

/// A button of the box that has to wait for [`WAR_WAIT`], and what it says after that.
#[derive(Component)]
pub struct WayUp {
    caption: Entity,
    words: String,
}

/// Run condition: the local player is dead, so world input (move/select) is
/// locked. Gates the click-to-move and click-to-select systems.
pub fn player_is_dead(death: Res<PlayerDeath>) -> bool {
    death.dead
}

#[derive(Component)]
pub struct DeathWindowRoot;

/// The line of the box with the last hit ([`tell_last_hit`]).
#[derive(Component)]
pub struct LastHitLine;

/// Draw the box while the character is dead and has not answered. The kind of the
/// death may come after the death, and the file of the layout may still be loading.
pub fn sync_death_window(
    death: Res<PlayerDeath>,
    open: Query<Entity, With<DeathWindowRoot>>,
    vitals: Res<PlayerVitals>,
    records: Query<&CharacterInfo, With<Player>>,
    in_team: Query<(), (With<Player>, With<Team>)>,
    (side, config): (WarSide, Res<ClientConfig>),
    mut boxes: MessageBoxes,
) {
    if death.is_changed() {
        for entity in &open {
            boxes.commands.entity(entity).despawn();
        }
    } else if !open.is_empty() {
        return;
    }
    if !death.window_visible() {
        return;
    }
    let Some(mut controls) = boxes.controls(SECTION, &SHOWN) else {
        return;
    };
    let root = (DeathWindowRoot, Name::from("Death Window"));
    let title = ("UIIT_STT_CONFIRM_BOX", "Confirmation window");
    let at_war = death.cause == CharacterDied::FORTRESS_WAR;
    let extra = if at_war { WAR_EXTRA } else { 0 };
    let size = (SIZE.0, SIZE.1 + extra as f32);
    let Some(asked) = boxes.open(root, size, title) else {
        return;
    };

    for (id, [x, y, width, height]) in PLACES {
        let (y, height) = match id {
            CHOOSE => (y, height + extra),
            LEFT | RIGHT => (y + extra, height),
            _ => (y, height),
        };
        let place = Value::Rect {
            x,
            y,
            width,
            height,
        };
        change(&mut controls, id, "Rect", place);
    }
    let drawn = boxes.draw(&asked, 0.0, &controls, |id| SHOWN.contains(&id));
    boxes.picture(drawn.by_id[&PICTURE], PICTURE_DDJ.into());

    let record = records.single().ok().and_then(|info| info.stats);
    let highest_level = record.map_or(0, |stats| stats.max_level).max(vitals.level);
    let [left, right] = ways_up(death.cause, highest_level, !in_team.is_empty());
    let word = |(key, english): (&str, &str)| boxes.tables.ui_strings.get_plain_or(key, english);
    let choose = if at_war {
        let [wait, itself] = WAR_LINES.map(word);
        format!("{} {wait}{itself}", word(side.line()))
    } else {
        word(CHOOSE_LINE)
    };
    let [fallen, left_words, right_words] = [FALLEN_LINE, left.0, right.0].map(word);
    boxes.write(&drawn, FALLEN, fallen);
    boxes.write(&drawn, CHOOSE, choose);
    if let (true, Some(&text)) = (at_war, drawn.text_by_id.get(&CHOOSE)) {
        let wraps = (TextLayout::justify(Justify::Center), LineHeight::default());
        boxes.commands.entity(text).insert(wraps);
    }
    if config.hud.last_hit_told {
        let line = boxes.line(String::new());
        // Ours: over the first line, which is right under the picture
        let [x, y, width, height] = PLACES[1].1.map(|place| place as f32);
        let place = plate_node((x, y - height, width, height));
        let place = (place, ChildOf(asked.plate));
        let mut line = boxes.commands.spawn((LastHitLine, line, place));
        line.insert((TextLayout::justify(Justify::Center), Pickable::IGNORE));
    }
    for (id, words, request) in [(LEFT, left_words, left.1), (RIGHT, right_words, right.1)] {
        boxes.write(&drawn, id, words.clone());
        let caption = drawn.text_by_id.get(&id).copied();
        if let Some(caption) = caption {
            let size = FontSize::Px(text_px(CAPTION_PX, hud_scale()));
            let mut caption = boxes.commands.entity(caption);
            let mut font = caption.entry::<TextFont>();
            font.and_modify(move |mut font| font.font_size = size);
        }
        let mut button = boxes.button(drawn.by_id[&id], BUTTON_ART);
        if let (true, true, Some(caption)) = (at_war, request.is_some(), caption) {
            button.insert((InteractionDisabled, WayUp { caption, words }));
        }
        button.observe(
            move |_: On<Activate>, out: NetOut, mut ask: Ask, mut death: ResMut<PlayerDeath>| {
                if let Some(request) = &request {
                    out.send(request.clone());
                }
                if id == LEFT {
                    ask.hint(Kind::Other, "4");
                }
                death.window_hidden = true;
            },
        );
    }
    // Enter too gives the answer on the right, not the one on the left
    // [F OpenVSRO, e404152d5: CIFMessageBox::HandleMessageBoxKey].
    let right = drawn.by_id[&RIGHT];
    boxes.answers(&asked, right, right);
}

/// Writes the last hit on the character into the box. The hit that kills may be shown after
/// the server told of the death, for it waits for the swing; no later one takes its place.
pub fn tell_last_hit(
    mut hits: MessageReader<DamagePopup>,
    death: Res<PlayerDeath>,
    player: Query<(), With<Player>>,
    names: Query<&DisplayName>,
    mut last: Local<Option<(bool, String)>>,
    mut lines: Query<&mut Text, With<LastHitLine>>,
) {
    if death.is_changed() && !death.dead {
        *last = None;
    }
    for hit in hits.read() {
        let killed = last.as_ref().is_some_and(|(killing, _)| *killing);
        if killed || hit.amount == 0 || !player.contains(hit.anchor) {
            continue;
        }
        // an ailment has no blow, and who struck may be out of sight
        let name = hit.blow.and_then(|blow| names.get(blow.attacker).ok());
        let from = name.map_or(String::new(), |name| format!("{}, ", name.0));
        let words = format!("Last hit: {from}{} damage", hit.amount);
        *last = Some((hit.killing_blow, words));
    }
    if let Some((_, words)) = &*last {
        for mut line in &mut lines {
            if line.0 != *words {
                line.0.clone_from(words);
            }
        }
    }
}

/// The server takes no answer from who has just fallen in the war for a fortress. A notice says how
/// long that is, once for each second, and so do the buttons that have to wait for it.
pub fn count_to_the_return(
    mut deaths: MessageReader<CharacterDied>,
    death: Res<PlayerDeath>,
    time: Res<Time>,
    mut until: Local<Duration>,
    mut told: Local<u32>,
    waiting: Query<(Entity, &WayUp), With<InteractionDisabled>>,
    mut captions: Query<&mut Text>,
    mut news: NewsTeller,
    mut commands: Commands,
) {
    if death.is_changed() && !death.dead {
        *until = Duration::ZERO;
    }
    let in_war = |died: &CharacterDied| died.death_cause == CharacterDied::FORTRESS_WAR;
    if deaths.read().any(in_war) {
        *until = time.elapsed() + WAR_WAIT;
    }
    let left = until.saturating_sub(time.elapsed());
    let left = left.as_secs_f32().ceil() as u32;
    if std::mem::replace(&mut *told, left) != left && left > 0 {
        news.tell(News(WAR_WAIT_NOTICE, vec![left.to_string()]));
    }
    for (button, way_up) in &waiting {
        let mut words = way_up.words.clone();
        if left > 0 {
            let Row(_, key, english) = WAR_WAIT_NOTICE;
            words = fill_placeholders(news.text(key, english), &[left]);
        } else {
            commands.entity(button).remove::<InteractionDisabled>();
        }
        if let Ok(mut caption) = captions.get_mut(way_up.caption) {
            caption.set_if_neq(Text(words));
        }
    }
}

/// Does the cursor ray hit any of the corpse's parts?
///
/// The player root carries no `Aabb` of its own — only the streamed-in body and
/// equipment meshes do — so the shared `check_cursor_aabb_intersection` sweep
/// never sees the local player (its `GameCursorTarget` stays `None` forever).
/// Testing the descendants' world AABBs directly is the same maths the sweep
/// does, without needing a picking proxy on a player that is not a
/// `RemoteEntity`.
fn corpse_is_under_ray<'a>(
    ray: &Ray3d,
    parts: impl Iterator<Item = (&'a Aabb, &'a GlobalTransform)>,
) -> bool {
    parts.into_iter().any(|(aabb, gt)| {
        let (_scale, rotation, translation) = gt.to_scale_rotation_translation();
        let world = transform_aabb_to_world(aabb, translation, rotation);
        ray_intersects_aabb(ray, &world).is_some()
    })
}

/// Clicking your own corpse re-opens the death box after "waiting for help"
/// dismissed it (#236, user-reported original behaviour). Only runs while the
/// box is hidden, so it costs one AABB walk per click in that state and
/// nothing otherwise.
pub fn reopen_death_window_on_corpse_click(
    buttons: Res<ButtonInput<MouseButton>>,
    mut death: ResMut<PlayerDeath>,
    cameras: Query<&GameCursorCamera>,
    players: Query<Entity, With<Player>>,
    children: Query<&Children>,
    aabbs: Query<(&Aabb, &GlobalTransform)>,
) {
    if !death.dead || !death.window_hidden || !buttons.just_pressed(MouseButton::Left) {
        return;
    }
    let Some(ray) = cameras.iter().find_map(|camera| camera.cursor_ray) else {
        return;
    };
    let Ok(root) = players.single() else {
        return;
    };
    let parts = children
        .iter_descendants(root)
        .filter_map(|part| aabbs.get(part).ok());
    if corpse_is_under_ray(&ray, parts) {
        death.window_hidden = false;
    }
}

/// OnExit(GameWorld): drop the window and reset the flag so a re-entry
/// starts alive.
pub fn cleanup_death_window(
    existing: Query<Entity, With<DeathWindowRoot>>,
    mut death: ResMut<PlayerDeath>,
    mut commands: Commands,
) {
    for entity in existing.iter() {
        commands.entity(entity).despawn();
    }
    death.set_alive();
}

#[cfg(test)]
mod tests {
    use packets::agent::barena::ArenaSide;
    use packets::agent::guild::GuildData;

    use super::*;
    use crate::net::connection::{AgentConnection, SilkroadConnection};
    use crate::net::out::queued;
    use crate::plugins::combat::hit_sounds::tests::hit;
    use crate::plugins::hud::community::guild::test::record;
    use crate::plugins::hud::focus::{HudDialog, HudWindow};
    use crate::plugins::hud::hints::Hints;
    use crate::plugins::hud::message_box::testing::{box_app, control, file_comes, text_on};
    use crate::plugins::textdata::ClientUiStrings;

    /// The ids the buttons render must stay the ones that actually exist in the
    /// v1.188 `textuisystem.txt`. The bug this replaces shipped two invented
    /// ids (`UIIT_MSG_DIE_TITLE`, `UIIT_MSG_RETURN_TO_TOWN`) whose fallbacks
    /// therefore always rendered — and described the wrong action (#236).
    #[test]
    fn option_labels_use_the_real_textuisystem_ids() {
        assert_eq!(
            PRESENT_POINT_LABEL.0,
            "UIIT_MSG_MSGBOX_REBIRTH_STANDING_BUTTON"
        );
        assert_eq!(WAIT_FOR_HELP_LABEL.0, "UIIT_MSG_MSGBOX_REBIRTH_HELP_BUTTON");
        assert_eq!(
            SPECIFIED_POINT_LABEL.0,
            "UIIT_MSG_MSGBOX_REBIRTH_POINT_BUTTON"
        );
        // No table loaded -> the fallbacks are what a user without the string
        // file sees, so they must read as the original's captions do.
        let strings = ClientUiStrings::default();
        assert_eq!(
            strings.get_or(PRESENT_POINT_LABEL.0, PRESENT_POINT_LABEL.1),
            "Resurrect right here"
        );
        assert_eq!(
            strings.get_or(WAIT_FOR_HELP_LABEL.0, WAIT_FOR_HELP_LABEL.1),
            "Wait for someone's help"
        );
        assert_eq!(
            strings.get_or(SPECIFIED_POINT_LABEL.0, SPECIFIED_POINT_LABEL.1),
            "Resurrect at your return point"
        );
    }

    /// The box of a character that was `highest_level` at most and died of `cause`.
    fn dead(cause: u8, highest_level: u8) -> App {
        let example = concat!(env!("CARGO_MANIFEST_DIR"), "/../config.example");
        let config = ClientConfig::from_file(example).expect("the example loads");
        let mut app = box_app();
        app.insert_resource(PlayerVitals {
            level: highest_level,
            ..default()
        })
        .insert_resource(PlayerDeath {
            dead: true,
            cause,
            ..default()
        })
        .init_resource::<Hints>()
        .init_resource::<Time>()
        .init_resource::<GuildRoster>()
        .init_resource::<FortressHolders>()
        .init_resource::<FortressWar>()
        .add_message::<CharacterDied>()
        .insert_resource(config)
        .add_message::<DamagePopup>()
        .add_systems(
            Update,
            (sync_death_window, tell_last_hit, count_to_the_return).chain(),
        );
        app.update();
        file_comes(&mut app, SECTION, SHOWN);
        app
    }

    /// [F OpenVSRO, e404152d5: CIFMessageBox, CGInterface::OnMessageBoxResult]
    #[test]
    fn an_answer_closes_the_box_and_a_way_up_goes_to_the_server() {
        let specified = "Resurrect at your return point";
        let present = "Resurrect right here";
        let help = "Wait for someone's help";
        let get_up = |option: u8| vec![(0x3053u16, vec![option])];
        for (cause, highest_level, button, caption, want) in [
            (CharacterDied::MONSTER, 11, LEFT, specified, get_up(1)),
            (CharacterDied::MONSTER, 11, RIGHT, help, Vec::new()),
            (CharacterDied::MONSTER, 10, LEFT, specified, get_up(1)),
            (CharacterDied::MONSTER, 10, RIGHT, present, get_up(2)),
            (CharacterDied::FREE_BATTLE, 11, LEFT, present, get_up(1)),
        ] {
            let mut app = dead(cause, highest_level);
            let (connection, _peer) = SilkroadConnection::loopback();
            let world = app.world_mut();
            world.spawn((connection, AgentConnection));
            assert_eq!(text_on(world, button).as_deref(), Some(caption));

            let entity = control(world, button).expect("the box is drawn");
            world.trigger(Activate { entity });
            assert_eq!(queued::<AgentConnection>(world), want, "{caption}");
            app.update();
            let world = app.world_mut();
            let mut boxes = world.query::<&DeathWindowRoot>();
            assert_eq!(boxes.iter(world).count(), 0, "{caption}");
            assert!(world.resource::<PlayerDeath>().dead, "still locked");
        }
    }

    /// The hit that kills comes after the word of the death, and stays.
    #[test]
    fn the_box_says_what_struck_last() {
        let mut app = dead(CharacterDied::MONSTER, 90);
        let world = app.world_mut();
        let player = world.spawn(Player).id();
        let tiger = world.spawn(DisplayName("Tiger".into())).id();
        let mut said = |victim: Entity, amount: u32, killing_blow: bool, by: Entity| {
            app.world_mut().write_message(DamagePopup {
                amount,
                killing_blow,
                ..hit(by, 1, victim)
            });
            app.update();
            let world = app.world_mut();
            let mut lines = world.query_filtered::<&Text, With<LastHitLine>>();
            lines.single(world).expect("the box has the line").0.clone()
        };
        assert_eq!(said(tiger, 50, false, player), "", "not on the character");
        assert_eq!(said(player, 9, false, player), "Last hit: 9 damage");
        let words = "Last hit: Tiger, 145 damage";
        assert_eq!(said(player, 145, true, tiger), words);
        assert_eq!(said(player, 3, false, tiger), words);

        app.world_mut().resource_mut::<PlayerDeath>().set_alive();
        app.update();
        app.world_mut().resource_mut::<PlayerDeath>().set_dead();
        app.update();
        let world = app.world_mut();
        let mut lines = world.query_filtered::<&Text, With<LastHitLine>>();
        assert_eq!(lines.single(world).unwrap().0, "", "a new death");

        let mut config = world.resource_mut::<ClientConfig>();
        config.hud.last_hit_told = false;
        world.resource_mut::<PlayerDeath>().set_changed();
        app.update();
        let world = app.world_mut();
        assert!(lines.single(world).is_err());
    }

    /// Also after a death by a foe, which else ends on the spot.
    #[test]
    fn who_fights_in_a_team_comes_back_in_its_camp() {
        let mut app = dead(CharacterDied::FREE_BATTLE, 90);
        app.world_mut().spawn((Player, Team(ArenaSide::A)));
        app.world_mut().resource_mut::<PlayerDeath>().set_changed();
        app.update();
        let caption = text_on(app.world_mut(), LEFT);
        assert_eq!(caption.as_deref(), Some("Resurrect at your camp."));
    }

    /// The Reds hold the fortress, the Greens defend it with them, and the Blues attack.
    #[test]
    fn in_the_war_the_box_says_where_the_side_comes_back_to() {
        for (guild_id, name, place) in [
            (1, "Reds", "the Gate of Resurrection inside"),
            (2, "Greens", "the Gate of Fortress inside"),
            (3, "Blues", "at the command post tent"),
        ] {
            let mut app = dead(CharacterDied::FORTRESS_WAR, 90);
            app.insert_resource(FortressHolders::with(6, "Reds", "Hero"))
                .insert_resource(FortressWar::default().with_defenders([1, 2]));
            app.world_mut().resource_mut::<GuildRoster>().data = Some(GuildData {
                guild_id,
                name: name.into(),
                ..record()
            });
            app.world_mut().resource_mut::<PlayerDeath>().set_changed();
            app.update();
            let said = text_on(app.world_mut(), CHOOSE).expect("the box is drawn");
            assert!(said.contains(place), "{name}: {said}");
            assert!(said.ends_with("it happens by itself."), "{said}");
        }
    }

    #[test]
    fn who_falls_in_the_war_waits_for_the_way_back() {
        let mut app = dead(CharacterDied::FORTRESS_WAR, 90);
        app.world_mut().write_message(CharacterDied {
            death_cause: CharacterDied::FORTRESS_WAR,
        });
        // The kind of the death comes with that, and the box is drawn anew.
        app.world_mut().resource_mut::<PlayerDeath>().set_changed();
        let button = |app: &mut App, passed: u64| {
            let mut time = app.world_mut().resource_mut::<Time>();
            time.advance_by(Duration::from_secs(passed));
            app.update();
            let world = app.world_mut();
            let button = control(world, LEFT).expect("the box is drawn");
            let waits = world.get::<InteractionDisabled>(button).is_some();
            (waits, text_on(world, LEFT).unwrap())
        };
        let counts = |left: u32| (true, format!("{left} seconds till resurrection."));
        assert_eq!(button(&mut app, 0), counts(15));
        assert_eq!(button(&mut app, 14), counts(1));
        let specified = "Resurrect at your return point".to_string();
        assert_eq!(button(&mut app, 1).1, specified);
        assert_eq!(button(&mut app, 0), (false, specified));
    }

    #[test]
    fn enter_and_escape_press_the_button_on_the_right() {
        let mut app = dead(CharacterDied::MONSTER, 11);
        let world = app.world_mut();
        let mut boxes = world.query::<(&HudDialog, &HudWindow)>();
        let (enter, escape) = boxes.single(world).expect("one box");
        let pressed = [enter.confirm_button, escape.close_button].map(Some);
        assert_eq!(pressed, [control(world, RIGHT); 2]);
    }

    /// "Waiting for help" hides the box but must not end the death state: the
    /// input lock keys off `dead`, so a dismissed window may never unlock the
    /// world. And a repeat death push (0x3011 and 0x30BF both fire for one
    /// death) must not pop the dismissed box back up.
    #[test]
    fn waiting_for_help_hides_the_window_without_leaving_the_death_state() {
        let mut death = PlayerDeath::default();
        death.set_dead();
        assert!(death.window_visible());

        death.window_hidden = true;
        assert!(!death.window_visible());
        assert!(death.dead, "still dead -> world input stays locked");
        death.set_dead(); // the second push for the same death
        assert!(!death.window_visible(), "a repeat push must not re-open it");

        death.set_alive();
        assert!(!death.dead && !death.window_hidden);
        death.set_dead(); // the next death re-arms the window
        assert!(death.window_visible());
    }

    /// Clicking the corpse re-opens the box, clicking past it does not. The
    /// player root has no `Aabb`, so the hit test walks the streamed-in mesh
    /// children — a ray that misses every one of them is a miss.
    #[test]
    fn only_a_ray_through_a_corpse_part_counts_as_a_corpse_click() {
        let part = Aabb::from_min_max(Vec3::splat(-1.0), Vec3::splat(1.0));
        let at_origin = GlobalTransform::from_translation(Vec3::ZERO);
        let far_away = GlobalTransform::from_translation(Vec3::new(50.0, 0.0, 0.0));

        let hit = Ray3d::new(Vec3::new(0.0, 0.0, 10.0), Dir3::NEG_Z);
        let miss = Ray3d::new(Vec3::new(0.0, 20.0, 10.0), Dir3::NEG_Z);

        assert!(corpse_is_under_ray(&hit, [(&part, &at_origin)].into_iter()));
        assert!(!corpse_is_under_ray(
            &miss,
            [(&part, &at_origin)].into_iter()
        ));
        // Only the part the ray passes through matters, not the first one.
        assert!(corpse_is_under_ray(
            &hit,
            [(&part, &far_away), (&part, &at_origin)].into_iter()
        ));
        assert!(!corpse_is_under_ray(&hit, [(&part, &far_away)].into_iter()));
        // No parts streamed in yet -> nothing to click.
        assert!(!corpse_is_under_ray(&hit, [].into_iter()));
    }

    /// The reopen system reads three overlapping component queries; Bevy only
    /// proves those disjoint at system-init time, so a missing filter is a
    /// B0001 panic on the first frame in `GameWorld` and no helper test would
    /// catch it.
    #[test]
    fn the_reopen_system_has_no_conflicting_queries() {
        let mut app = App::new();
        app.init_resource::<PlayerDeath>()
            .init_resource::<ButtonInput<MouseButton>>()
            .add_systems(Update, reopen_death_window_on_corpse_click);
        app.update();
    }
}

/// Self-registration for the death window (#141-#143) (#558). The HUD registry holds one line per
/// window, so two windows landing in the same lap no longer collide on it.
pub struct DeathPlugin;

impl Plugin for DeathPlugin {
    fn build(&self, app: &mut App) {
        use crate::scenes::SceneState;

        app.init_resource::<PlayerDeath>()
            .add_systems(OnExit(SceneState::GameWorld), cleanup_death_window)
            .add_systems(
                Update,
                (
                    (sync_death_window, tell_last_hit).chain(),
                    count_to_the_return,
                    reopen_death_window_on_corpse_click.run_if(not(pointer_over_ui)),
                )
                    .run_if(in_state(SceneState::GameWorld)),
            );
    }
}
