//! The login form as a window of the window service, built from the player's
//! own `pstitle.txt`: section `Login` with the edits, labels and
//! the server button, and from section `Title` the window art, Connect, Exit
//! and the logo, which our `or_login.txt` places. The first real user of
//! `add_window`.
//!
//! The behaviour stays where it was: `net.rs` finds the inputs and Connect by
//! their markers, which this module puts on the built controls.

use bevy::app::AppExit;
use bevy::input_focus::tab_navigation::{TabGroup, TabIndex};
use bevy::input_focus::{FocusCause, InputFocus};
use bevy::prelude::*;
use bevy::text::EditableText;
use bevy::ui::UiTargetCamera;
use bevy::ui_widgets::Activate;
use sro_ui::bind::{Bind, LayoutRef, WindowPlace, WindowSpec};
use sro_ui::command::{UiCtl, WindowId};
use sro_ui::windows::{WindowRoot, Windows};

use crate::plugins::settings::options::GameOptions;
use crate::plugins::ui_v2::style::PasswordEcho;

use super::assets::IntroV2Assets;
use super::login_form::{
    ConnectButton, ExitButton, IdInput, LoginFormRoot, PwInput, ServerListButton, ShardNameText,
};
use super::{fade, IntroV2State};

/// The controls of `pstitle.txt` the login uses, by their NAME.
const ID_EDIT: &str = "GDR_EDIT_ID";
const PW_EDIT: &str = "GDR_EDIT_PASS";
const SERVER_NAME: &str = "GDR_STA_SERVER";
const SERVER_BUTTON: &str = "GDR_BTN_SERVER";
const CONNECT: &str = "GDR_BTN_OK";
const EXIT: &str = "GDR_BTN_CANCEL";
/// The channel choice of `pstitle.txt`'s `Login`: the vSRO wire has no channel
/// to choose [U], so the window hides it.
const CHANNEL: [&str; 4] = [
    "GDR_STA_CHANNELMESSAGE",
    "GDR_BTN_CHANNEL",
    "GDR_STA_CHANNEL",
    "GDR_STATIC4",
];

pub struct LoginWindow;

/// What the login shows of its own; the shard's name is written by
/// `server_select` into the text marked [`ShardNameText`].
#[derive(Resource, Default)]
pub struct LoginScreen;

impl WindowSpec for LoginWindow {
    const ID: WindowId = WindowId("login");
    const LAYOUT: LayoutRef = LayoutRef::ClassSection {
        class: "CPSTitle",
        section: "Login",
    };
    const PLACES: Option<&'static str> = Some("or_login.txt");
    const PLACE: WindowPlace = WindowPlace::ScreenCenter;
    type Zustand = LoginScreen;

    fn bind(_: &LoginScreen, b: &mut Bind) {
        for control in CHANNEL {
            b.visible(control, false);
        }
    }
}

pub fn open_login(mut windows: Windows) {
    windows.open(LoginWindow::ID);
}

pub fn close_login(mut windows: Windows) {
    windows.close(LoginWindow::ID);
}

/// The cursor goes to what is still to be typed: the password, or the ID while there is none. So
/// the player can type as soon as the window is there, and again after a refusal.
pub fn place_cursor(
    ids: Query<(Entity, &EditableText), With<IdInput>>,
    passwords: Query<Entity, With<PwInput>>,
    focus: Option<ResMut<InputFocus>>,
) {
    let (Ok((id, typed)), Ok(password), Some(mut focus)) =
        (ids.single(), passwords.single(), focus)
    else {
        return;
    };
    let nobody = typed.value().to_string().trim().is_empty();
    focus.set(if nobody { id } else { password }, FocusCause::Navigated);
}

/// The built login: on the intro's camera, with the markers `net.rs` and
/// `server_select` look for, and faded in as the screen it replaces was.
#[allow(clippy::too_many_arguments)]
pub fn wire_login(
    add: On<Add<WindowRoot>>,
    roots: Query<&WindowRoot>,
    controls: Query<(Entity, &UiCtl)>,
    children: Query<&Children>,
    fonts: Query<&TextFont>,
    cameras: Query<Entity, With<Camera2d>>,
    assets: Option<Res<IntroV2Assets>>,
    mut commands: Commands,
) {
    if !matches!(roots.get(add.entity), Ok(WindowRoot(id)) if *id == LoginWindow::ID) {
        return;
    }
    let Some(assets) = assets else {
        return;
    };
    let mut root = commands.entity(add.entity);
    root.insert((LoginFormRoot, Visibility::Hidden, TabGroup::new(0)));
    if let Some(camera) = cameras.iter().next() {
        root.insert(UiTargetCamera(camera));
    }
    // a control's text node is its first child (`sro_ui::layout::spawn_node`)
    let text_of = |entity: Entity| {
        children
            .get(entity)
            .ok()
            .and_then(|kids| kids.first().copied())
    };
    let window_open = assets.sound_window_open.clone();
    for (entity, ctl) in &controls {
        if ctl.0.window != LoginWindow::ID {
            continue;
        }
        match ctl.0.key.0.as_str() {
            ID_EDIT => {
                if let Some(line) = text_of(entity) {
                    commands.entity(line).insert((IdInput, TabIndex(0)));
                }
            }
            PW_EDIT => {
                let Some(line) = text_of(entity) else {
                    continue;
                };
                // `bevy_text` 0.20 does not mask: the typed glyphs are
                // transparent and a sibling shows asterisks (`ui_v2::style`)
                commands
                    .entity(line)
                    .insert((PwInput, TabIndex(1), TextColor(Color::NONE)));
                let font = fonts.get(line).cloned().unwrap_or_default();
                let whole = Node {
                    position_type: PositionType::Absolute,
                    width: Val::Percent(100.0),
                    height: Val::Percent(100.0),
                    ..default()
                };
                commands.spawn((
                    PasswordEcho,
                    Text::default(),
                    font,
                    TextColor(Color::WHITE),
                    whole,
                    Pickable::IGNORE,
                    ChildOf(entity),
                ));
            }
            SERVER_NAME => {
                if let Some(text) = text_of(entity) {
                    commands.entity(text).insert(ShardNameText);
                }
            }
            SERVER_BUTTON => {
                let window_open = window_open.clone();
                commands
                    .entity(entity)
                    .insert((ServerListButton, TabIndex(2)))
                    .observe(
                        move |_: On<Activate>,
                              mut next: ResMut<NextState<IntroV2State>>,
                              options: Res<GameOptions>,
                              mut commands: Commands| {
                            if let Some(playback) = options.audio.fx_playback() {
                                commands.spawn((AudioPlayer::new(window_open.clone()), playback));
                            }
                            next.set(IntroV2State::ServerSelection);
                        },
                    );
            }
            CONNECT => {
                commands
                    .entity(entity)
                    .insert((ConnectButton, TabIndex(3)))
                    .observe(super::net::on_connect_activate);
            }
            EXIT => {
                commands
                    .entity(entity)
                    .insert((ExitButton, TabIndex(4)))
                    .observe(|_: On<Activate>, mut exit: MessageWriter<AppExit>| {
                        exit.write(AppExit::Success);
                    });
            }
            _ => {}
        }
    }
    commands.run_system_cached(fade::show_screen::<LoginFormRoot>);
    commands.run_system_cached(place_cursor);
}

#[cfg(test)]
mod tests {
    use bevy::ecs::system::RunSystemOnce;

    use super::*;

    #[test]
    fn the_cursor_waits_where_something_is_still_to_be_typed() {
        for (typed, in_password) in [("", false), (" ", false), ("neuling", true)] {
            let mut world = World::new();
            world.init_resource::<InputFocus>();
            let id = world.spawn((IdInput, EditableText::new(typed))).id();
            let password = world.spawn((PwInput, EditableText::new("x"))).id();
            world.run_system_once(place_cursor).unwrap();
            let expected = if in_password { password } else { id };
            let focus = world.resource::<InputFocus>().get();
            assert_eq!(focus, Some(expected), "{typed:?}");
        }
    }

    /// The placements of `or_login.txt` all name controls of the player's
    /// `pstitle.txt`, and the login has the controls `wire_login` needs.
    /// Run with `SRO_MEDIA_DIR=<dir> cargo test -p client login_window -- --ignored`.
    #[test]
    #[ignore = "reads the player's unpacked Media.pk2 (SRO_MEDIA_DIR)"]
    fn our_placements_are_in_the_players_pstitle() {
        use sro_layout::places::place_window;
        use sro_layout::preprocess::Defines;
        use sro_layout::resinfo::DEFINE_FILE;
        use sro_layout::tree::{read_resinfo, read_resinfo_text};
        use sro_textdata::decode_textdata;

        let media =
            std::path::PathBuf::from(std::env::var("SRO_MEDIA_DIR").expect("SRO_MEDIA_DIR"));
        let defines = Defines::parse(&decode_textdata(
            &std::fs::read(media.join(DEFINE_FILE)).unwrap(),
        ));
        let bytes = std::fs::read(media.join("resinfo/pstitle.txt")).unwrap();
        let original = read_resinfo("pstitle.txt", &bytes, &defines).unwrap();
        let ours = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("../assets/ui/layout/or_login.txt");
        let ours = read_resinfo_text(&std::fs::read(ours).unwrap(), &Defines::default()).unwrap();
        let section = ours.0.iter().find(|s| s.name == "Login").unwrap();
        let (window, missing) = place_window(&original, "Login", section);
        assert!(missing.is_empty(), "{missing:?}");
        for name in [ID_EDIT, PW_EDIT, SERVER_NAME, SERVER_BUTTON, CONNECT, EXIT]
            .into_iter()
            .chain(CHANNEL)
        {
            assert!(window.root.iter().any(|n| n.name == name), "{name}");
        }
    }

    /// Our layout file builds without the player's data: every block is a
    /// placement (only `Rect`), so it copies nothing.
    #[test]
    fn our_login_layout_only_places() {
        use sro_layout::places::is_placement;
        use sro_layout::preprocess::Defines;
        use sro_layout::tree::read_resinfo_text;

        let ours = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("../assets/ui/layout/or_login.txt");
        let ours = read_resinfo_text(&std::fs::read(ours).unwrap(), &Defines::default()).unwrap();
        let section = ours.0.iter().find(|s| s.name == "Login").unwrap();
        assert_eq!(section.rect, [0, 102, 288, 191]);
        let names: Vec<&str> = section.structs.iter().map(|e| e.name.as_str()).collect();
        assert_eq!(
            names,
            [CONNECT, EXIT, "GDR_STA_LOGO", "GDR_STA_LOGINWINDOW"]
        );
        assert!(section.structs.iter().all(is_placement));
    }
}
