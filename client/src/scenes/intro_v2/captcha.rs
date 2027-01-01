//! The image code check of the login: the gateway sends a picture (`0x2322`),
//! the player types what it shows. The window is section `MainBox` of the
//! player's `ifconfirmbox.txt`; its frame `GDR_STA_FRAME` stands in section
//! `Create`, and our `or_login.txt` brings it in.

use std::io::Read;

use bevy::asset::RenderAssetUsages;
use bevy::input_focus::tab_navigation::{TabGroup, TabIndex};
use bevy::input_focus::{FocusCause, InputFocus};
use bevy::prelude::*;
use bevy::render::render_resource::{Extent3d, TextureDimension, TextureFormat};
use bevy::text::{EditableText, EditableTextFilter};
use bevy::ui::UiTargetCamera;
use bevy::ui_widgets::Activate;
use image::EncodableLayout;
use libflate::zlib::Decoder;
use sro_ui::bind::{Bind, LayoutRef, WindowPlace, WindowSpec};
use sro_ui::command::{UiCtl, WindowId};
use sro_ui::windows::{WindowRoot, Windows};

use packets::login::{
    LoginCaptchaChallenge, LoginCaptchaConfirmRequest, LoginCaptchaConfirmResponse, WrongAttempt,
};

use crate::net::out::NetOut;
use crate::plugins::hud::focus::FocusKeys;
use crate::plugins::textdata::Tables;

use super::chrome::InfoTextV2Update;
use super::scrim::cover_with_scrim;

/// Upper bound on the inflated bitmap we are willing to expand, so a hostile or
/// broken server cannot make us allocate arbitrarily. 64x the stock IBUV image,
/// which is 200x64 at 1bpp = 1600 bytes (`docs/net-login-gateway.md`).
const MAX_DECOMPRESSED_IMAGE_SIZE: usize = (200 * 64 / 8) * 64;

/// Expand 0x2322's payload into RGBA pixels.
///
/// The blob is a zlib stream of a 1-bit-per-pixel bitmap, LSB first within each
/// byte, white on opaque black. The inflated length is **derived** from the
/// packet's own `image_width`/`image_height` as `width * height / 8`, so a server
/// sending a differently sized image renders instead of crashing the client.
///
/// It is deliberately *not* taken from the packet's `unk_0x32c8` field: that
/// field is a constant `0x32C8` (13000) in all five `packet_dump/0x2322.log`
/// samples while the payloads inflate to exactly 1600 bytes at 200x64, so it does
/// not carry the size despite its old name (`docs/net-login-gateway.md`).
///
/// Returns `None` for any payload whose dimensions or inflated length do not
/// agree — the window then does not open.
fn decode_captcha_pixels(challenge: &LoginCaptchaChallenge) -> Option<Vec<u8>> {
    let width = challenge.image_width as usize;
    let height = challenge.image_height as usize;

    if width == 0 || height == 0 {
        warn!("captcha: degenerate image size {width}x{height}");
        return None;
    }
    if (width * height) % 8 != 0 {
        warn!("captcha: {width}x{height} is not a whole number of 1bpp bytes");
        return None;
    }
    let uncompressed = width * height / 8;
    if uncompressed > MAX_DECOMPRESSED_IMAGE_SIZE {
        warn!("captcha: refusing {uncompressed}-byte bitmap");
        return None;
    }

    let mut inflated = Vec::with_capacity(uncompressed);
    let decoder = match Decoder::new(challenge.image_data.as_bytes()) {
        Ok(decoder) => decoder,
        Err(e) => {
            warn!("captcha: not a zlib stream: {e}");
            return None;
        }
    };
    if let Err(e) = decoder.take(uncompressed as u64).read_to_end(&mut inflated) {
        warn!("captcha: failed to inflate image: {e}");
        return None;
    }
    if inflated.len() != uncompressed {
        warn!(
            "captcha: inflated {} bytes, header says {uncompressed}",
            inflated.len()
        );
        return None;
    }

    let mut pixel_data = Vec::with_capacity(width * height * 4);
    for byte in inflated {
        for bit in 0..8 {
            if byte & (1 << bit) > 0 {
                pixel_data.extend_from_slice(&[0xff, 0xff, 0xff, 0xff]);
            } else {
                pixel_data.extend_from_slice(&[0, 0, 0, 0xff]);
            }
        }
    }

    Some(pixel_data)
}

/// The controls of section `MainBox`, by their NAME.
const CODE_EDIT: &str = "GDR_EDT_CODEIN";
const ACCEPT: &str = "GDR_BTN_ACCEPT";
const IMAGE: &str = "GDR_BIC_IMAGECODE";
const EXPLAIN: &str = "GDR_STA_EXPLAIN";
/// The text key of `GDR_STA_EXPLAIN`; the fallback is the shipped English row.
const NOTICE_KEY: &str = "UIIT_STT_GLOBAL_AUTHENTICATION_NOTICE";
/// The wrong-attempt line of this dialog:
/// `Media/server_dep/silkroad/textdata/textuisystem.txt:3970` carries
/// `UIIT_STT_GLOBAL_AUTHENTICATION_INPUT_ERROR` = "Image code entry has failed
/// %d out of %d times." — the row directly above the password twin
/// `UIIT_STT_GLOBAL_PASSWORD_INPUT_ERROR` (`:3971`) that `net.rs` uses.
///
/// **Fill order is the wire order, `(max_attempts, cur_attempts)`.** That is
/// the struct's field order (`packets/src/login.rs:248-251`), and the first
/// wire field goes in the first `%d`, so the sentence reads "failed 6 out of 1
/// times" for a `6`/`1` rejection. Odd, but it is the original's sentence, and
/// the original is the tie-breaker wherever we have no stated reason to depart.
const ATTEMPTS_KEY: &str = "UIIT_STT_GLOBAL_AUTHENTICATION_INPUT_ERROR";

/// The decoded captcha image; while it is there, the window is open.
#[derive(Resource)]
pub struct CaptchaImageV2(pub Handle<Image>);

pub struct CaptchaWindow;

/// What the window shows besides the data's own text.
#[derive(Resource, Default, Debug, Clone, PartialEq)]
pub struct CaptchaScreen {
    pub notice: String,
}

impl WindowSpec for CaptchaWindow {
    const ID: WindowId = WindowId("captcha");
    const LAYOUT: LayoutRef = LayoutRef::ClassSection {
        class: "CIFConfirmbox",
        section: "MainBox",
    };
    const PLACES: Option<&'static str> = Some("or_login.txt");
    const PLACE: WindowPlace = WindowPlace::ScreenCenter;
    type Zustand = CaptchaScreen;

    // The window would show the notice row as is, but the row is written for
    // the original's rich-text control and carries markup.
    fn bind(z: &CaptchaScreen, b: &mut Bind) {
        b.text(EXPLAIN, z.notice.clone());
    }
}

/// Marker on the captcha code `EditableText`.
#[derive(Component, Default, Clone)]
pub struct CaptchaInput;

/// Marker on the window's Confirm button, so the Enter path can activate the
/// very button the mouse activates instead of duplicating its observer.
#[derive(Component, Default, Clone)]
pub struct CaptchaConfirmButton;

/// Marker on the control that shows the challenge's picture.
#[derive(Component)]
pub struct CodeImage;

pub fn on_captcha_challenge(
    mut events: MessageReader<LoginCaptchaChallenge>,
    mut commands: Commands,
    mut image_assets: ResMut<Assets<Image>>,
) {
    for event in events.read() {
        let Some(pixel_data) = decode_captcha_pixels(event) else {
            continue;
        };

        let img = Image::new_fill(
            Extent3d {
                width: event.image_width as u32,
                height: event.image_height as u32,
                depth_or_array_layers: 1,
            },
            TextureDimension::D2,
            &pixel_data,
            TextureFormat::Rgba8UnormSrgb,
            RenderAssetUsages::RENDER_WORLD,
        );

        let image_handle = image_assets.add(img);

        commands.insert_resource(CaptchaImageV2(image_handle));
    }
}

/// The window goes onto the intro's camera over a scrim; its field takes
/// letters and digits, its button sends the code, its picture is the
/// challenge's.
pub fn wire_captcha(
    add: On<Add<WindowRoot>>,
    roots: Query<&WindowRoot>,
    controls: Query<(Entity, &UiCtl)>,
    children: Query<&Children>,
    cameras: Query<Entity, With<Camera2d>>,
    challenge: Option<Res<CaptchaImageV2>>,
    mut commands: Commands,
) {
    if !matches!(roots.get(add.entity), Ok(WindowRoot(id)) if *id == CaptchaWindow::ID) {
        return;
    }
    let camera = cameras.iter().next();
    // A MODAL tab group: a non-modal one tabs through all non-modal groups
    // (`bevy_input_focus::tab_navigation::TabGroup`), so Tab would walk out of
    // the box into the login form behind the scrim.
    let mut root = commands.entity(add.entity);
    root.insert(TabGroup::modal());
    if let Some(camera) = camera {
        root.insert(UiTargetCamera(camera));
    }
    cover_with_scrim(&mut commands, add.entity, CaptchaWindow::ID, camera);
    for (entity, ctl) in &controls {
        if ctl.0.window != CaptchaWindow::ID {
            continue;
        }
        match ctl.0.key.0.as_str() {
            CODE_EDIT => {
                // a control's text node is its first child (`sro_ui::layout::spawn_node`)
                if let Some(&line) = children.get(entity).ok().and_then(|kids| kids.first()) {
                    commands.entity(line).insert((
                        CaptchaInput,
                        EditableTextFilter::new(char::is_alphanumeric),
                        TabIndex(0),
                    ));
                }
            }
            ACCEPT => {
                commands
                    .entity(entity)
                    .insert((CaptchaConfirmButton, TabIndex(1)))
                    .observe(send_the_code);
            }
            IMAGE => {
                let image = challenge.as_ref().map(|c| c.0.clone()).unwrap_or_default();
                commands
                    .entity(entity)
                    .insert((CodeImage, ImageNode::new(image)));
            }
            _ => {}
        }
    }
}

/// Confirm sends what the field holds. The window stays up until the server
/// answers: closing it on the click would leave a rejected code nothing to
/// retype into (`on_captcha_confirm_response`).
fn send_the_code(_: On<Activate>, out: NetOut, input: Query<&EditableText, With<CaptchaInput>>) {
    let Ok(input) = input.single() else {
        return;
    };
    out.send(LoginCaptchaConfirmRequest {
        code: input.value().to_string(),
    });
}

/// The window is open while there is a challenge: a new challenge shows its
/// picture in the window already open, and the window closes when the
/// challenge goes (an accepted code, or the login form left).
pub fn follow_the_challenge(
    challenge: Option<Res<CaptchaImageV2>>,
    tables: Res<Tables>,
    mut screen: ResMut<CaptchaScreen>,
    mut images: Query<&mut ImageNode, With<CodeImage>>,
    mut windows: Windows,
) {
    let Some(challenge) = challenge else {
        windows.close(CaptchaWindow::ID);
        return;
    };
    for mut image in &mut images {
        image.image = challenge.0.clone();
    }
    let notice = tables.ui_strings.get_plain_or(
        NOTICE_KEY,
        "To prevent auto creation,\nplease enter the number/text as it appears.",
    );
    screen.set_if_neq(CaptchaScreen { notice });
    windows.open(CaptchaWindow::ID);
}

/// Fills the wrong-attempt row with the rejection's two counters.
///
/// Its own function so the order can be pinned by a test; inline in the system
/// a swapped pair is invisible. See [`ATTEMPTS_KEY`] for why the order is
/// `(max, cur)`.
fn wrong_attempt_line(template: &str, wrong_attempt: &WrongAttempt) -> String {
    super::fill_placeholders(
        template,
        &[wrong_attempt.max_attempts, wrong_attempt.cur_attempts],
    )
}

/// The answer to a submitted code. **This** is where the window closes.
///
/// Accepted (`wrong_attempt: None`) drops the challenge, which closes the
/// window (`follow_the_challenge`); rejected keeps the window, states the attempt count, plays
/// `snd_error` and empties the field so the next code can simply be typed.
///
/// Unknown: whether a real gateway sends a **new** `0x2322` after a rejection.
/// If it does, the fresh image replaces this one in the open window
/// (`follow_the_challenge`), which is why the resource is dropped on
/// *acceptance* only, not on every answer. If it does not, the user retypes the same image,
/// which is what the original's own retry counter implies. Both cases are
/// handled.
pub fn on_captcha_confirm_response(
    mut events: MessageReader<LoginCaptchaConfirmResponse>,
    mut info_text_writer: MessageWriter<InfoTextV2Update>,
    mut commands: Commands,
    tables: Res<Tables>,
    mut input_query: Query<(Entity, &mut EditableText), With<CaptchaInput>>,
    mut focus: ResMut<InputFocus>,
) {
    let ui_strings = &tables.ui_strings;
    for event in events.read() {
        match &event.wrong_attempt {
            None => {
                commands.remove_resource::<CaptchaImageV2>();
            }
            Some(wrong_attempt) => {
                let template = ui_strings.get_plain_or(
                    ATTEMPTS_KEY,
                    "Image code entry has failed %d out of %d times.",
                );
                info_text_writer.write(InfoTextV2Update(wrong_attempt_line(
                    &template,
                    wrong_attempt,
                )));
                // Empty the field and put the caret back in it: the rejected
                // code is worthless, and the user should not have to select it
                // before retyping.
                if let Ok((entity, mut text)) = input_query.single_mut() {
                    text.clear();
                    focus.set(entity, FocusCause::Navigated);
                }
            }
        }
    }
}

/// Puts the caret in the code field the moment the window exists.
///
/// The window service builds the window once its layout is loaded, frames
/// after `follow_the_challenge` opened it, so the field is caught where its
/// marker arrives: on `Added<CaptchaInput>` (`wire_captcha`).
///
/// **Deliberate affordance, not a reproduction.** The original's focus
/// behaviour on this dialog is unknown: the host block `GDR_CMB_CONFIRMBOX`
/// (`resinfo/pstitle.txt:6`) carries no default focus field. But the window is
/// *the* only thing the screen accepts input for while it is up, so the one
/// field it has is the only sensible focus target. The rejected case does the
/// same (`on_captcha_confirm_response` re-focuses the emptied field), so the
/// *first* code does not have to be clicked into either.
pub fn focus_captcha_input(
    fresh: Query<Entity, Added<CaptchaInput>>,
    mut focus: ResMut<InputFocus>,
) {
    if let Some(entity) = fresh.iter().next() {
        focus.set(entity, FocusCause::Navigated);
    }
}

/// Enter in the code field confirms the code.
///
/// Same shape and same rationale as [`super::net::enter_presses_connect`] one
/// screen earlier — that pattern extended to this window, not a second
/// mechanism: `bevy_ui_widgets`' button already handles Enter when the *button*
/// holds focus, so the only gap is Enter while the caret is in the edit row,
/// which is where a code is actually typed. It goes through `Activate` on the
/// real Confirm button so the send and the "window stays up until the server
/// answers" rule stay in the one observer the mouse uses. It makes no click:
/// the original's code box confirms on Enter without pressing its button
/// [F OpenVSRO, e404152d5].
///
/// The guard is the focus itself: only a caret sitting in `CaptchaInput`
/// submits, so Enter on some other focused widget still does that widget's own
/// thing.
pub fn confirm_captcha_on_enter(
    keys: FocusKeys,
    focus: Res<InputFocus>,
    input_query: Query<(), With<CaptchaInput>>,
    confirm_query: Query<Entity, With<CaptchaConfirmButton>>,
    mut commands: Commands,
) {
    if !keys.enter() {
        return;
    }
    let Some(focused) = focus.get() else {
        return;
    };
    if input_query.get(focused).is_err() {
        return;
    }
    if let Ok(confirm) = confirm_query.single() {
        commands.trigger(Activate { entity: confirm });
    }
}

/// `OnExit(LoginForm)`: a challenge does not outlive the login form, and its
/// window goes with it (`follow_the_challenge`). Leaving the form with a
/// captcha still up (a scene restart, or an accepted login racing the state
/// change) would leave a scrim over the next screen.
pub fn drop_captcha(mut commands: Commands) {
    commands.remove_resource::<CaptchaImageV2>();
}

#[cfg(test)]
mod test {
    use std::io::Write;

    use libflate::zlib::Encoder;

    use super::*;

    use crate::assets::textdata::uisystem::UiSystemText;
    use crate::plugins::textdata::plain_text;

    // ---- Focus and Enter inside the window --------------------------------
    //
    // Both systems are driven with plain marker entities, as `wire_captcha`
    // leaves them: the behaviour under test is only "which entity holds focus"
    // and "does the real Confirm button get `Activate`".

    /// Records every `Activate` the systems fire, so the assertion does not
    /// depend on Bevy's message buffer surviving an `app.update()`.
    #[derive(Resource, Default)]
    struct Activations(Vec<Entity>);

    fn enter_app() -> (App, Entity, Entity) {
        let mut app = App::new();
        app.init_resource::<ButtonInput<KeyCode>>()
            .init_resource::<InputFocus>()
            .init_resource::<Activations>()
            .add_systems(Update, (focus_captcha_input, confirm_captcha_on_enter))
            .add_observer(|activate: On<Activate>, mut seen: ResMut<Activations>| {
                seen.0.push(activate.entity);
            });
        let input = app.world_mut().spawn(CaptchaInput).id();
        let confirm = app.world_mut().spawn(CaptchaConfirmButton).id();
        (app, input, confirm)
    }

    fn press_enter(app: &mut App) {
        // `reset` before `press`: without an `InputPlugin` nothing clears the
        // just-pressed set between frames (same reasoning as `chat/input.rs`).
        app.world_mut()
            .resource_mut::<ButtonInput<KeyCode>>()
            .reset(KeyCode::Enter);
        app.world_mut()
            .resource_mut::<ButtonInput<KeyCode>>()
            .press(KeyCode::Enter);
        app.update();
    }

    /// The code field takes focus the moment it exists, so the first code can be
    /// typed without clicking into the field.
    #[test]
    fn the_code_field_takes_focus_as_soon_as_it_exists() {
        let (mut app, input, _confirm) = enter_app();
        assert_eq!(app.world().resource::<InputFocus>().get(), None);

        app.update();

        assert_eq!(app.world().resource::<InputFocus>().get(), Some(input));
    }

    /// Enter in the code field activates the *real* Confirm button, so the
    /// send and "the window stays up until the server answers" stay in the one
    /// observer the mouse uses.
    #[test]
    fn enter_in_the_code_field_activates_the_confirm_button() {
        let (mut app, _input, confirm) = enter_app();
        app.update(); // focus lands in the field

        press_enter(&mut app);

        assert_eq!(app.world().resource::<Activations>().0, vec![confirm]);
    }

    /// Negative control: the same key press with the focus somewhere else must
    /// fire nothing. Without the focus guard in `confirm_captcha_on_enter` this
    /// test goes red, which is what makes the green one above a proof instead
    /// of a coincidence.
    #[test]
    fn enter_outside_the_code_field_confirms_nothing() {
        let (mut app, _input, _confirm) = enter_app();
        app.update();
        let elsewhere = app.world_mut().spawn_empty().id();
        app.world_mut()
            .resource_mut::<InputFocus>()
            .set(elsewhere, FocusCause::Navigated);

        press_enter(&mut app);

        assert!(app.world().resource::<Activations>().0.is_empty());
    }

    /// The window is open while there is a challenge; a second challenge
    /// shows its picture in the window already open instead of stacking a
    /// second one, and the window closes when the challenge goes.
    #[test]
    fn the_window_follows_the_challenge() {
        use bevy::app::TaskPoolPlugin;
        use bevy::asset::AssetPlugin;
        use bevy::ecs::system::RunSystemOnce;
        use sro_ui::windows::{UiAppExt, WindowStack};

        let mut app = App::new();
        app.add_plugins((TaskPoolPlugin::default(), AssetPlugin::default()))
            .init_asset::<Image>()
            .init_resource::<Tables>()
            .init_resource::<CaptchaScreen>()
            .init_resource::<WindowStack>()
            .add_window::<CaptchaWindow>()
            .add_systems(
                Update,
                follow_the_challenge.run_if(resource_changed_or_removed::<CaptchaImageV2>),
            );
        let is_open = |app: &mut App| {
            app.world_mut()
                .run_system_once(|windows: Windows| windows.is_open(CaptchaWindow::ID))
                .unwrap()
        };
        let mut images = app.world_mut().resource_mut::<Assets<Image>>();
        let (first, second) = (images.add(Image::default()), images.add(Image::default()));
        // what `wire_captcha` leaves on the picture control of a built window
        let picture = app
            .world_mut()
            .spawn((CodeImage, ImageNode::default()))
            .id();

        app.update();
        assert!(!is_open(&mut app), "no challenge, no window");

        app.insert_resource(CaptchaImageV2(first));
        app.update();
        assert!(is_open(&mut app));
        assert!(!app.world().resource::<CaptchaScreen>().notice.is_empty());

        app.insert_resource(CaptchaImageV2(second.clone()));
        app.update();
        assert!(is_open(&mut app));
        assert_eq!(app.world().get::<ImageNode>(picture).unwrap().image, second);

        app.world_mut().remove_resource::<CaptchaImageV2>();
        app.update();
        assert!(!is_open(&mut app), "the window goes with the challenge");
    }

    /// And no key press at all must not confirm either — the guard that would
    /// otherwise be invisible if `any_just_pressed` were ever dropped.
    #[test]
    fn a_frame_without_enter_confirms_nothing() {
        let (mut app, _input, _confirm) = enter_app();
        app.update();
        app.update();

        assert!(app.world().resource::<Activations>().0.is_empty());
    }

    /// A 0x2322 payload in the stock shape the gateway sends: a zlib stream of
    /// `width * height / 8` bytes at 1bpp. `unk_0x32c8` carries the constant the
    /// real captures carry, so a decoder that still trusted it would fail here
    /// (`docs/net-login-gateway.md`).
    fn challenge(width: u16, height: u16, bitmap: &[u8]) -> LoginCaptchaChallenge {
        let mut encoder = Encoder::new(Vec::new()).expect("zlib encoder");
        encoder.write_all(bitmap).expect("deflate");
        let image_data = encoder.finish().into_result().expect("zlib stream");

        LoginCaptchaChallenge {
            // Header values as captured: flag 0, remain = everything after it.
            image_flag: 0,
            image_remain: (image_data.len() + 8) as u16,
            image_compressed: image_data.len() as u16,
            // The observed constant, which the decoder must ignore.
            unk_0x32c8: 0x32C8,
            image_width: width,
            image_height: height,
            image_data,
        }
    }

    #[test]
    fn decode_captcha_pixels_expands_the_stock_200x64_image() {
        // 1600 bytes: first byte 0b0000_0001 -> only pixel 0 white, rest black.
        let mut bitmap = vec![0u8; 200 * 64 / 8];
        bitmap[0] = 0x01;

        let pixels =
            decode_captcha_pixels(&challenge(200, 64, &bitmap)).expect("stock captcha decodes");

        assert_eq!(pixels.len(), 200 * 64 * 4);
        assert_eq!(&pixels[0..4], &[0xff, 0xff, 0xff, 0xff]);
        assert_eq!(&pixels[4..8], &[0, 0, 0, 0xff]);
    }

    #[test]
    fn decode_captcha_pixels_follows_the_wire_size_not_the_stock_size() {
        let bitmap = vec![0xffu8; 8]; // 8 bytes = 64 pixels = 8x8
        let pixels =
            decode_captcha_pixels(&challenge(8, 8, &bitmap)).expect("non-stock captcha decodes");

        assert_eq!(pixels.len(), 8 * 8 * 4);
        assert!(pixels
            .chunks(4)
            .all(|p| p == [0xff, 0xff, 0xff, 0xff].as_slice()));
    }

    #[test]
    fn decode_captcha_pixels_rejects_inconsistent_or_corrupt_payloads() {
        let bitmap = vec![0u8; 200 * 64 / 8];

        // degenerate dimensions
        assert!(decode_captcha_pixels(&challenge(0, 64, &bitmap)).is_none());
        // dimensions that are not a whole number of 1bpp bytes
        assert!(decode_captcha_pixels(&challenge(3, 1, &bitmap)).is_none());
        // truncated / non-zlib blob
        let mut corrupt = challenge(200, 64, &bitmap);
        corrupt.image_data = vec![0xde, 0xad, 0xbe, 0xef];
        assert!(decode_captcha_pixels(&corrupt).is_none());
        // a stream that inflates to fewer bytes than the dimensions require
        assert!(decode_captcha_pixels(&challenge(200, 64, &bitmap[..800])).is_none());
    }

    /// Row :3969 verbatim from the user's
    /// `media://server_dep/silkroad/textdata/textuisystem.txt` — 10 tab-separated
    /// columns with the English text last.
    const TEXTUISYSTEM_ROWS: &str = concat!(
        "1\tUIIT_STT_GLOBAL_AUTHENTICATION_NOTICE\t\t\t\t\t\t\t\t",
        "<sml2>To prevent auto creation,<br>please enter the number/text as it appears.</sml2>\r\n",
    );

    #[test]
    fn the_notice_key_resolves_against_the_shipped_string_table() {
        let strings = UiSystemText::parse(TEXTUISYSTEM_ROWS).unwrap();

        assert_eq!(
            plain_text(strings.get(NOTICE_KEY).expect("notice row")),
            "To prevent auto creation,\nplease enter the number/text as it appears."
        );
    }

    #[test]
    fn plain_text_keeps_authored_breaks_and_drops_tags() {
        assert_eq!(
            plain_text("<font color=\"255,0,0,0\">red<br/>line</font>"),
            "red\nline"
        );
        assert_eq!(plain_text("no markup"), "no markup");
        assert_eq!(plain_text("unterminated <tag"), "unterminated <tag");
    }

    // ---- The wrong-attempt status line ------------------------------------

    /// The first wire field goes in the first `%d`: a `max_attempts: 6`,
    /// `cur_attempts: 1` rejection prints "failed **6 out of 1** times".
    #[test]
    fn the_wrong_attempt_line_prints_the_first_wire_field_first() {
        let rejection = WrongAttempt {
            max_attempts: 6,
            cur_attempts: 1,
        };

        assert_eq!(
            wrong_attempt_line(
                "Image code entry has failed %d out of %d times.",
                &rejection
            ),
            "Image code entry has failed 6 out of 1 times."
        );
    }

    /// Negative control for the test above: two *different* counters prove the
    /// order is not accidentally symmetric.
    #[test]
    fn the_wrong_attempt_line_is_not_the_reversed_order() {
        let rejection = WrongAttempt {
            max_attempts: 6,
            cur_attempts: 1,
        };

        assert_ne!(wrong_attempt_line("%d out of %d", &rejection), "1 out of 6");
        assert_eq!(wrong_attempt_line("%d out of %d", &rejection), "6 out of 1");
    }

    /// Confirm clicks once by the mouse, as every button does through
    /// `UiSound` (it used to spawn its own click next to that one), and not by
    /// Enter in the code field, which presses no button (`sro_ui::sound`).
    #[test]
    fn confirming_clicks_once_by_the_mouse_and_not_by_enter() {
        use bevy::ecs::message::Messages;
        use bevy::ui_widgets::{Button, ButtonPlugin};
        use sro_ui::sound::{UiSound, UiSoundPlugin};

        use crate::net::connection::{GatewayConnection, SilkroadConnection};
        use crate::plugins::hud::window_smoke::click;

        let mut app = App::new();
        app.add_plugins((ButtonPlugin, UiSoundPlugin))
            .init_resource::<ButtonInput<KeyCode>>()
            .init_resource::<InputFocus>()
            .add_systems(Update, (focus_captcha_input, confirm_captcha_on_enter));
        // what the window and `wire_captcha` leave on the field and the button
        app.world_mut()
            .spawn((CaptchaInput, EditableText::new("abc")));
        let confirm = app
            .world_mut()
            .spawn((Button, CaptchaConfirmButton))
            .observe(send_the_code)
            .id();
        // a live gateway, so the code is sent and the observer runs to its end
        let (connection, _peer) = SilkroadConnection::loopback();
        app.world_mut().spawn((connection, GatewayConnection));
        app.update(); // the code field takes the focus

        let clicks = |app: &mut App| {
            let world = app.world_mut();
            let asked = world.resource_mut::<Messages<UiSound>>().drain().count();
            let spawned = world.query::<&AudioPlayer>().iter(world).count();
            asked + spawned
        };
        click(&mut app, confirm);
        assert_eq!(clicks(&mut app), 1, "by the mouse");

        press_enter(&mut app);
        assert_eq!(clicks(&mut app), 0, "by Enter in the code field");
    }

    /// Our layout file builds without the player's data: section `MainBox`
    /// only places the frame of section `Create`, and copies nothing.
    #[test]
    fn our_captcha_layout_only_places() {
        use sro_layout::places::is_placement;

        use super::super::char_info_window::tests::our_section_in;

        let section = our_section_in("or_login.txt", "MainBox");
        assert_eq!(section.rect, [0, 0, 400, 180]);
        let names: Vec<&str> = section.structs.iter().map(|e| e.name.as_str()).collect();
        assert_eq!(names, ["GDR_STA_FRAME"]);
        assert!(section.structs.iter().all(is_placement));
    }

    /// The window has every control the wiring and `bind` use, and the frame.
    /// Run with `SRO_MEDIA_DIR=<dir> cargo test -p client captcha -- --ignored`.
    #[test]
    #[ignore = "reads the player's unpacked Media.pk2 (SRO_MEDIA_DIR)"]
    fn our_captcha_placement_is_in_the_players_ifconfirmbox() {
        use super::super::char_info_window::tests::placed_in;

        let window = placed_in("ifconfirmbox.txt", "or_login.txt", "MainBox");
        for name in [CODE_EDIT, ACCEPT, IMAGE, EXPLAIN, "GDR_STA_FRAME"] {
            assert!(window.root.iter().any(|n| n.name == name), "{name}");
        }
    }
}
