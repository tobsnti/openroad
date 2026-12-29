//! `ifguildnotifywrite.txt` — the window in which the notice of a guild is written, and that
//! of an academy.
//!
//! The notice section of the guild page (`guild.rs`) shows the notice, and its
//! `GDR_GUILD_NOTIFY_EDIT_BTN` opens this window. `ginterface.txt:911` declares it as
//! `GDR_GUILD_NOTIFY_WRITE:CIFGuildNotifyWrite`, a `0,0,439,307` host of its own on the
//! shared `msgbox2_window_` plate, and its contents are in `resinfo/ifguildnotifywrite.txt`
//! (14 controls, transcribed verbatim below). "Completed" sends the title and the text in
//! 0x70F9 or 0x7477; `net::guild` says what the answer 0xB0F9 does.
//!
//! The game goes on around the window. Its head says "Notice" for both, the title has room
//! for 127 characters and the text for 1023, the line over the text counts them, and a
//! notice without a title or a text is not sent
//! [F OpenVSRO, e404152d5: CIFGuildNotifyWrite].
//!
//! **Stated deviations (ADR 0009).** The fields begin with the notice that stands, where the
//! original begins with empty ones. Characters are counted, where the original counts the
//! bytes of its code page. The window cannot be dragged.
//!
//! The right to write is asked here as well as on the server: `GuildPermissions::NOTICE` is
//! known for each member, and refusing here saves a round trip that comes back as
//! `UIIT_MSG_GUILDERR_PERMISSION_DENIED` anyway.

use bevy::input_focus::tab_navigation::TabGroup;
use bevy::input_focus::{AutoFocus, InputFocus};
use bevy::prelude::*;
use bevy::text::EditableText;
use bevy::ui::UiTargetCamera;
use bevy::ui_widgets::Activate;

use crate::assets::FontAssets;
use crate::plugins::error_text::{
    Refusal, ACADEMY_NO_NOTICE, GUILD_NOT_PERMITTED, GUILD_NO_NOTICE_TEXT, GUILD_NO_NOTICE_TITLE,
};
use crate::plugins::hud::academy::AcademyWindowState;
use crate::plugins::hud::community::guild::NOTICE_OK_COLOR;
use crate::plugins::hud::community::letter_sub::spawn_input;
use crate::plugins::hud::community::model::CommunityState;
use crate::plugins::hud::community::page::{self, label_static, spawn_button, LABEL_COLOR};
use crate::plugins::hud::focus::{EnterConsumed, FocusKeys, HudWindow};
use crate::plugins::hud::game_window::{spawn_blacksquare, tiles};
use crate::plugins::hud::layer;
use crate::plugins::hud::modal_dialog::{spawn_modal_frame, Area};
use crate::plugins::hud::scale::hud_scale;
use crate::plugins::hud::system_message::model::format_template;
use crate::plugins::net::academy::{AcademyAction, AcademyRoster};
use crate::plugins::net::character_info::CharacterInfo;
use crate::plugins::net::guild::{GuildAction, GuildRoster};
use crate::plugins::player::Player;
use crate::plugins::textdata::Tables;

// --- Layout (ginterface.txt §GuildNotifyWrite + ifguildnotifywrite.txt) ------

/// `GDR_GUILD_NOTIFY_WRITE:CIFGuildNotifyWrite` (`ginterface.txt:913`,
/// `Rect="0,0,439,307"`, `DDJ="interface\messagebox\msgbox2_window_"`) — the
/// same modal plate the mail sub-windows use, 36 units taller.
const PLATE_SIZE: (f32, f32) = (439.0, 307.0);

/// `GDR_GUILD_NOTIFY_WRITE_TITLE:CIFStatic` (`:198`, `125,11,188,13`) — the
/// caption inside the plate's own 40px top strip. The original changes its text.
const TITLE_RECT: Area = (125.0, 11.0, 188.0, 13.0);
/// `_BG1/_BG2/_BG3:CIFNormalTile`, `com_bg_tile_b.ddj` (`:236,:255,:217`).
const BG1_RECT: Area = (16.0, 40.0, 407.0, 28.0);
const BG2_RECT: Area = (16.0, 93.0, 407.0, 42.0);
const BG3_RECT: Area = (16.0, 260.0, 407.0, 31.0);
const BG_TILE_B: &str = "media://interface/ifcommon/bg_tile/com_bg_tile_b.ddj";
const BG_TILE_E: &str = "media://interface/ifcommon/bg_tile/com_bg_tile_e.ddj";
/// `_STA_SUBJECT:CIFStatic` (`:179`, `125,49,188,13`).
const STA_SUBJECT_RECT: Area = (125.0, 49.0, 188.0, 13.0);
/// `_SUBJECT_BG:CIFNormalTile` (`:102`, `16,72,407,17`, `com_bg_tile_e.ddj`).
const SUBJECT_BG_RECT: Area = (16.0, 72.0, 407.0, 17.0);
/// `_SUBJECT:CIFEdit` (`:64`, `19,70,400,20`) — the **title** half of 0x70F9.
const SUBJECT_RECT: Area = (19.0, 70.0, 400.0, 20.0);
/// `_STA_CONTENTS:CIFStatic` (`:160`, `55,115,329,13`).
const STA_CONTENTS_RECT: Area = (55.0, 115.0, 329.0, 13.0);
/// `_CONTENTS_BLACKSQUARE:CIFStretchWnd` (`:121`, `15,135,410,125`).
const CONTENTS_PLATE_RECT: Area = (15.0, 135.0, 410.0, 125.0);
/// `_CONTENTS_BG:CIFNormalTile` (`:83`, `19,139,402,117`) and `_CONTENTS:CIFEdit`
/// (`:44`) — byte-identical rects, fill and field.
const CONTENTS_RECT: Area = (19.0, 139.0, 402.0, 117.0);
/// `_OK_BTN` (`:25`, `140,270,0,0`) and `_CANCEL_BTN` (`:6`, `228,270,0,0`) —
/// `Rect` w,h = `0,0`, so the size is the art's: `com_button.ddj` is 76x24,
/// the same size `letter_sub.rs` states. The 88-unit pitch is the
/// authored one.
const BUTTON_Y: f32 = 270.0;
const BUTTON_SIZE: (f32, f32) = (76.0, 24.0);
const OK_X: f32 = 140.0;
const CANCEL_X: f32 = 228.0;
const BUTTON_DDJ: &str = "media://interface/ifcommon/com_button.ddj";

/// The most characters of the title and of the text [F OpenVSRO, e404152d5].
const LONGEST_TITLE: usize = 127;
const LONGEST_TEXT: usize = 1023;

// --- State ------------------------------------------------------------------

/// Whose notice the window writes, while it is up.
#[derive(Resource, Default, Debug, PartialEq, Eq)]
pub struct GuildNoticeWrite(pub Option<NoticeOf>);

/// The leader of an academy writes its notice in the window of the guild
/// [F OpenVSRO, e404152d5].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum NoticeOf {
    Guild,
    Academy,
}

/// Root of the window, and whose notice it writes.
#[derive(Component)]
pub struct GuildNoticeWriteRoot(NoticeOf);

/// The two editable fields, in the order 0x70F9 writes them.
#[derive(Component, Clone, Copy, PartialEq, Eq, Debug)]
pub enum GuildNoticeWriteField {
    /// `GDR_GUILD_NOTIFY_WRITE_SUBJECT` → `GuildNoticeEditRequest::title`.
    Subject,
    /// `GDR_GUILD_NOTIFY_WRITE_CONTENTS` → `GuildNoticeEditRequest::message`.
    Contents,
}

/// The line over the text, and the template that counts what is written.
#[derive(Component)]
pub struct NoticeCount(String);

/// The edit button on the notice strip: open the window if this member may edit
/// the notice, and refuse it if not.
pub fn on_notice_edit(
    _: On<Activate>,
    roster: Res<GuildRoster>,
    players: Query<&CharacterInfo, With<Player>>,
    mut refusals: MessageWriter<Refusal>,
    mut write: ResMut<GuildNoticeWrite>,
) {
    let name = players.single().ok().and_then(|info| info.name.clone());
    let permitted = name
        .as_deref()
        .and_then(|n| roster.permissions_for(n))
        .is_some_and(|p| p.can_edit_notice());
    if !permitted {
        refusals.write(Refusal::Guild(GUILD_NOT_PERMITTED));
        return;
    }
    write.0 = Some(NoticeOf::Guild);
}

/// Opens and closes the window. It goes with the one whose button opened it.
pub fn apply_guild_notice_write(
    mut write: ResMut<GuildNoticeWrite>,
    (community, academy_window): (Res<CommunityState>, Res<AcademyWindowState>),
    (guild, academy): (Res<GuildRoster>, Res<AcademyRoster>),
    existing: Query<(Entity, &GuildNoticeWriteRoot)>,
    asset_server: Res<AssetServer>,
    fonts: Res<FontAssets>,
    tables: Res<Tables>,
    cam_query: Query<Entity, With<Camera2d>>,
    mut commands: Commands,
) {
    let stays = match write.0 {
        Some(NoticeOf::Guild) => community.open,
        Some(NoticeOf::Academy) => academy_window.open,
        None => true,
    };
    if !stays {
        write.0 = None;
    }
    let shown = existing.iter().next();
    if shown.map(|(_, root)| root.0) == write.0 {
        return;
    }
    if let Some((window, _)) = shown {
        commands.entity(window).despawn();
    }
    let Some(whose) = write.0 else {
        return;
    };
    let notice = match whose {
        NoticeOf::Guild => {
            let guild = guild.data.as_ref();
            guild.map(|guild| (guild.notice.clone(), guild.message.clone()))
        }
        NoticeOf::Academy => {
            let academy = academy.0.as_ref();
            academy.map(|academy| (academy.notice_title.clone(), academy.notice.clone()))
        }
    };
    let (title, message) = notice.unwrap_or_default();
    let Ok(camera) = cam_query.single() else {
        warn!("guild notice write: no 2d camera to attach to");
        return;
    };
    let ui_strings = &tables.ui_strings;
    let s = hud_scale();
    let font = page::text_font(&fonts, s);
    let line = |rect: Area, text: &str| {
        label_static(rect, text.into(), LABEL_COLOR, Justify::Center, &font, s)
    };

    let mut close_button = None;
    let root = commands
        .spawn((
            GuildNoticeWriteRoot(whose),
            Name::from("Guild Notice Write"),
            Node {
                position_type: PositionType::Absolute,
                width: Val::Percent(100.0),
                height: Val::Percent(100.0),
                justify_content: JustifyContent::Center,
                align_items: AlignItems::Center,
                ..default()
            },
            // The player goes on with the game around the window.
            Pickable::IGNORE,
            layer::QUESTION,
            UiTargetCamera(camera),
        ))
        .with_children(|screen| {
            screen
                .spawn((
                    TabGroup::modal(),
                    Node {
                        width: Val::Px(PLATE_SIZE.0 * s),
                        height: Val::Px(PLATE_SIZE.1 * s),
                        ..default()
                    },
                    Pickable::default(),
                ))
                .with_children(|plate| {
                    spawn_modal_frame(plate, &asset_server, PLATE_SIZE.0, PLATE_SIZE.1, s);
                    for (rect, art) in [
                        (BG1_RECT, BG_TILE_B),
                        (BG2_RECT, BG_TILE_B),
                        (BG3_RECT, BG_TILE_B),
                        (SUBJECT_BG_RECT, BG_TILE_E),
                        (CONTENTS_RECT, BG_TILE_E),
                    ] {
                        plate.spawn(tiles(&asset_server, rect, s, art));
                    }
                    // `_CONTENTS_BLACKSQUARE` — the body field's trim.
                    spawn_blacksquare(plate, &asset_server, CONTENTS_PLATE_RECT, s);

                    let head = ui_strings.get_or("UIIT_STT_GUILD_COMMON_KNOW", "Notice");
                    plate.spawn(line(TITLE_RECT, head));
                    let ask = ui_strings.get_or(
                        "UIIT_MSG_GUILD_COMMON_KNOW_TITLE_REMIND",
                        "Please enter the title of the note.",
                    );
                    plate.spawn(line(STA_SUBJECT_RECT, ask));
                    let count = ui_strings.get_or(
                        "UIIT_MSG_GUILD_COMMON_KNOW_REMIND",
                        "Please enter the contents of the note.(%d/Max.%d)",
                    );
                    plate.spawn((NoticeCount(count.into()), line(STA_CONTENTS_RECT, "")));

                    let title = EditableText {
                        max_characters: Some(LONGEST_TITLE),
                        ..EditableText::new(title)
                    };
                    let text = EditableText {
                        max_characters: Some(LONGEST_TEXT),
                        visible_lines: None,
                        allow_newlines: true,
                        ..EditableText::new(message)
                    };
                    let subject = GuildNoticeWriteField::Subject;
                    let subject = spawn_input(plate, subject, SUBJECT_RECT, title, &font, s);
                    plate.commands_mut().entity(subject).insert(AutoFocus);
                    let contents = GuildNoticeWriteField::Contents;
                    spawn_input(plate, contents, CONTENTS_RECT, text, &font, s);

                    let mut button = |x, key, fallback| {
                        let text = ui_strings.get_or(key, fallback);
                        let text = page::caption(text, &font, NOTICE_OK_COLOR, s);
                        let place = (x, BUTTON_Y, BUTTON_SIZE.0, BUTTON_SIZE.1);
                        spawn_button(plate, &asset_server, place, BUTTON_DDJ, text, s).id()
                    };
                    let ok = button(OK_X, "UIIT_CTL_GUILD_WRITE_END", "Completed");
                    let cancel = button(CANCEL_X, "UIIT_CTL_CANCEL", "Cancel");
                    let mut commands = plate.commands();
                    commands.entity(ok).observe(send_notice);
                    commands.entity(cancel).observe(drop_notice);
                    close_button = Some(cancel);
                });
        })
        .id();
    if let Some(close_button) = close_button {
        commands.entity(root).insert(HudWindow { close_button });
    }
}

/// Keeps the count over the text.
pub fn count_notice(
    fields: Query<(&GuildNoticeWriteField, &EditableText)>,
    mut lines: Query<(&NoticeCount, &mut Text)>,
) {
    for (count, mut line) in &mut lines {
        let written = written(&fields).1.chars().count().to_string();
        let most = LONGEST_TEXT.to_string();
        line.set_if_neq(Text(format_template(&count.0, &[&written, &most])));
    }
}

/// Enter in one of the fields is typed: the contents break the line on it. It
/// may reach neither the chat nor a question that came up meanwhile.
pub fn keep_enter_in_the_notice(
    keys: FocusKeys,
    fields: Query<(), With<GuildNoticeWriteField>>,
    focus: Res<InputFocus>,
    mut consumed: ResMut<EnterConsumed>,
) {
    if keys.enter() && focus.get().is_some_and(|field| fields.contains(field)) {
        consumed.claim();
    }
}

/// "Completed" sends 0x70F9 or 0x7477 with what is in the two fields and closes the
/// window. Without a title or a text it only says so.
fn send_notice(
    _: On<Activate>,
    fields: Query<(&GuildNoticeWriteField, &EditableText)>,
    mut write: ResMut<GuildNoticeWrite>,
    mut guild: MessageWriter<GuildAction>,
    mut academy: MessageWriter<AcademyAction>,
    mut refusals: MessageWriter<Refusal>,
) {
    let (title, text) = written(&fields);
    let missing = match write.0 {
        Some(NoticeOf::Guild) if title.is_empty() => Some(Refusal::Guild(GUILD_NO_NOTICE_TITLE)),
        Some(NoticeOf::Guild) if text.is_empty() => Some(Refusal::Guild(GUILD_NO_NOTICE_TEXT)),
        Some(NoticeOf::Academy) if title.is_empty() || text.is_empty() => {
            Some(Refusal::Academy(ACADEMY_NO_NOTICE))
        }
        _ => None,
    };
    if let Some(missing) = missing {
        refusals.write(missing);
        return;
    }
    match write.0.take() {
        Some(NoticeOf::Guild) => {
            let message = text;
            guild.write(GuildAction::EditNotice { title, message });
        }
        Some(NoticeOf::Academy) => {
            let notice = text;
            academy.write(AcademyAction::EditNotice { title, notice });
        }
        None => {}
    }
}

/// "Cancel".
fn drop_notice(_: On<Activate>, mut write: ResMut<GuildNoticeWrite>) {
    write.0 = None;
}

/// The title and the text in the two fields. A swap here would put the body in the
/// strip on every other client in the guild.
fn written(fields: &Query<(&GuildNoticeWriteField, &EditableText)>) -> (String, String) {
    let mut title = String::new();
    let mut message = String::new();
    for (field, editable) in fields.iter() {
        match field {
            GuildNoticeWriteField::Subject => title = editable.value().to_string(),
            GuildNoticeWriteField::Contents => message = editable.value().to_string(),
        }
    }
    (title, message)
}

/// Leaving the world closes the window.
pub fn cleanup_guild_notice_write(
    existing: Query<Entity, With<GuildNoticeWriteRoot>>,
    mut write: ResMut<GuildNoticeWrite>,
    mut commands: Commands,
) {
    for entity in existing.iter() {
        commands.entity(entity).despawn();
    }
    write.0 = None;
}

#[cfg(test)]
mod test {
    use super::*;

    use bevy::input_focus::FocusCause;

    use crate::plugins::hud::window_smoke::{type_text, typing_app};

    /// An app in which the notice of the guild is about to be written.
    fn notice_app() -> App {
        let mut app = typing_app();
        app.init_asset::<Image>()
            .init_resource::<CommunityState>()
            .init_resource::<AcademyWindowState>()
            .init_resource::<EnterConsumed>()
            .init_resource::<GuildRoster>()
            .init_resource::<AcademyRoster>()
            .init_resource::<Tables>()
            .insert_resource(GuildNoticeWrite(Some(NoticeOf::Guild)))
            .insert_resource(FontAssets {
                one: default(),
                two: default(),
                three: default(),
                nine: default(),
            })
            .add_systems(Update, keep_enter_in_the_notice);
        let world = app.world_mut();
        world.resource_mut::<CommunityState>().open = true;
        world.spawn(Camera2d);
        app
    }

    /// Both fields take the keys, and Enter stays with them: it breaks the line
    /// where there is more than one, and is used up for the chat.
    #[test]
    fn what_is_typed_stays_in_its_field() {
        let mut app = notice_app();
        let world = app.world_mut();
        world
            .run_system_cached(apply_guild_notice_write)
            .expect("the window is built");
        let mut fields = world.query::<(Entity, &GuildNoticeWriteField)>();
        let fields: Vec<_> = fields.iter(world).map(|(e, field)| (e, *field)).collect();
        assert_eq!(fields.len(), 2);

        for (entity, field) in fields {
            let world = app.world_mut();
            world.resource_mut::<EnterConsumed>().0 = false;
            world
                .resource_mut::<InputFocus>()
                .set(entity, FocusCause::Navigated);
            type_text(&mut app, "8pm\n");

            let expected = match field {
                GuildNoticeWriteField::Subject => "8pm",
                GuildNoticeWriteField::Contents => "8pm\n",
            };
            let text = app.world().get::<EditableText>(entity).unwrap().value();
            assert_eq!(text.to_string(), expected, "{field:?}");
            assert!(app.world().resource::<EnterConsumed>().0, "{field:?}");
        }
    }

    /// Every transcribed rect stays inside the `0,0,439,307` host
    /// `ginterface.txt` declares — a rect past it means a bad transcription.
    #[test]
    fn every_rect_fits_the_authored_host() {
        for (x, y, w, h) in [
            TITLE_RECT,
            BG1_RECT,
            BG2_RECT,
            BG3_RECT,
            STA_SUBJECT_RECT,
            SUBJECT_BG_RECT,
            SUBJECT_RECT,
            STA_CONTENTS_RECT,
            CONTENTS_PLATE_RECT,
            CONTENTS_RECT,
            (OK_X, BUTTON_Y, BUTTON_SIZE.0, BUTTON_SIZE.1),
            (CANCEL_X, BUTTON_Y, BUTTON_SIZE.0, BUTTON_SIZE.1),
        ] {
            assert!(
                x + w <= PLATE_SIZE.0,
                "rect {x},{y},{w},{h} overflows the host width"
            );
            assert!(
                y + h <= PLATE_SIZE.1,
                "rect {x},{y},{w},{h} overflows the host height"
            );
        }
    }

    /// The buttons keep the family's authored 88-unit pitch and the art's own
    /// 76x24 — the same two numbers `letter_sub.rs` pins for `com_button.ddj`.
    #[test]
    fn the_button_row_keeps_the_authored_pitch() {
        assert_eq!(CANCEL_X - OK_X, 88.0);
        assert_eq!(BUTTON_SIZE, (76.0, 24.0), "com_button.ddj is 76x24");
    }

    /// The start trap: this modal asks for
    /// `FontAssets`, which does not exist in the loading screen, so its
    /// registration must carry the world-scene gate and a cleanup on leaving
    /// it. `cargo test` cannot observe that, so it is asserted on the
    /// registration text itself — the way `hud/job/ranking.rs` does.
    #[test]
    fn the_modal_is_gated_on_the_world_scene() {
        let source = include_str!("mod.rs");
        assert!(
            source.contains("apply_guild_notice_write"),
            "the modal is never registered"
        );
        assert!(
            source.contains("in_state(SceneState::GameWorld)"),
            "community/mod.rs registers an Update system without the scene gate"
        );
        assert!(
            source.contains("OnExit(SceneState::GameWorld)"),
            "community/mod.rs leaves its windows up when the world scene ends"
        );
        assert!(
            source.contains("cleanup_guild_notice_write"),
            "the modal survives leaving the world"
        );
    }

    /// The window counts its text, and what is typed outlives a change of the guild's window.
    /// Closing that one closes it.
    #[test]
    fn what_is_typed_outlives_a_change_of_the_page() {
        let mut app = notice_app();
        let world = app.world_mut();
        world
            .run_system_cached(apply_guild_notice_write)
            .expect("the window is built");
        for (field, mut text) in world
            .query::<(&GuildNoticeWriteField, &mut EditableText)>()
            .iter_mut(world)
        {
            if *field == GuildNoticeWriteField::Contents {
                *text = EditableText::new("Tonight");
            }
        }
        world.resource_mut::<CommunityState>().set_changed();
        world
            .run_system_cached(apply_guild_notice_write)
            .expect("the window stays");
        world.run_system_cached(count_notice).expect("the count");
        let mut lines = world.query::<(&NoticeCount, &Text)>();
        let (_, line) = lines.single(world).expect("one line that counts");
        assert_eq!(line.0, "Please enter the contents of the note.(7/Max.1023)");

        world.resource_mut::<CommunityState>().open = false;
        world
            .run_system_cached(apply_guild_notice_write)
            .expect("the window goes");
        let mut roots = world.query::<&GuildNoticeWriteRoot>();
        assert_eq!(roots.iter(world).count(), 0);
        assert_eq!(world.resource::<GuildNoticeWrite>().0, None);
    }

    /// The action of whose notice it is carries the two fields in the order of the request.
    /// A notice without one of them stays in the window.
    #[test]
    fn completed_sends_a_whole_notice() {
        let mut app = App::new();
        app.add_message::<GuildAction>()
            .add_message::<AcademyAction>()
            .add_message::<Refusal>()
            .init_resource::<GuildNoticeWrite>();
        let world = app.world_mut();
        let contents = world.spawn(GuildNoticeWriteField::Contents).id();
        let subject = world.spawn(GuildNoticeWriteField::Subject).id();
        let entity = world.spawn_empty().observe(send_notice).id();
        let (title, text) = ("Raid", "Tonight, 8pm.");
        for (whose, title, text, refusal) in [
            (NoticeOf::Guild, "", text, Some(Refusal::Guild(0x4C22))),
            (NoticeOf::Guild, title, "", Some(Refusal::Guild(0x4C23))),
            (NoticeOf::Academy, title, "", Some(Refusal::Academy(0x6817))),
            (NoticeOf::Guild, title, text, None),
            (NoticeOf::Academy, title, text, None),
        ] {
            world.entity_mut(subject).insert(EditableText::new(title));
            world.entity_mut(contents).insert(EditableText::new(text));
            world.resource_mut::<GuildNoticeWrite>().0 = Some(whose);
            world.trigger(Activate { entity });
            let stays = world.resource::<GuildNoticeWrite>().0;
            assert_eq!(stays, refusal.map(|_| whose));
            let mut told = world.resource_mut::<Messages<Refusal>>();
            assert_eq!(told.drain().next(), refusal);
        }

        let mut sent = world.resource_mut::<Messages<GuildAction>>();
        let sent: Vec<_> = sent.drain().collect();
        let action = GuildAction::EditNotice {
            title: title.into(),
            message: text.into(),
        };
        assert_eq!(sent, [action]);
        let mut sent = world.resource_mut::<Messages<AcademyAction>>();
        let sent: Vec<_> = sent.drain().collect();
        let action = AcademyAction::EditNotice {
            title: title.into(),
            notice: text.into(),
        };
        assert_eq!(sent, [action]);
    }
}
