//! The Friend page of the Community window (`GDR_COMMUNITY_FRIEND`).
//!
//! The controls of the page are those of `resinfo/iffriend.txt`, and a row has those of
//! `resinfo/iffriendslot.txt`: the numbers below are lines of these two. A `Rect` without an
//! extent has that of its art. What the Letter page shares with this one is in `page.rs`.
//!
//! A row shows whether the friend is in the world, its race and its name. A press picks the
//! friend for the buttons beside the list, and the header puts the rows by name
//! `[F OpenVSRO, e404152d5: CNIFFriendWnd]`.

use bevy::input_focus::InputFocus;
use bevy::prelude::*;
use bevy::text::EditableText;
use bevy::ui_widgets::Activate;
use packets::agent::friend::MOST_FRIENDS;

use crate::assets::FontAssets;
use crate::plugins::hud::chat::input::prefill_whisper_input;
use crate::plugins::hud::chat::model::ChatState;
use crate::plugins::hud::chat::ui::ChatInputBox;
use crate::plugins::hud::community::name_box::{open_name_box, NameBox};
use crate::plugins::hud::community::page::{
    caption, count_text, image, race_mark, spawn_base, spawn_button, spawn_command, spawn_count,
    spawn_list, spawn_row, text_font, value, SelectedPlayer, HEADER_CAP_RIGHT,
    HEADER_CAP_RIGHT_DDJ, LIST_RECT, ROW_WIDTH, VALUE_COLOR,
};
use crate::plugins::hud::modal_dialog::{Area, BoxBuilder};
use crate::plugins::hud::petition::{PendingPetition, Question};
use crate::plugins::net::friend::FriendRoster;
use crate::plugins::textdata::{ClientUiStrings, Tables};

// --- The page, `iffriend.txt`; what the Letter page shares is in `page.rs` ---

/// `GDR_FRIEND_LIST_BTN_SHAPE_BEGIN:CIFStatic` (`:163`, Rect `17,21,0,0`).
const HEADER_CAP_LEFT: Area = (17.0, 21.0, 52.0, 24.0);
const HEADER_CAP_LEFT_DDJ: &str = "media://interface/guild/gil_subj_button04.ddj";

/// `GDR_FRIEND_LIST_SORT_NAME_BTN:CIFButton` (`:144`, Rect `67,21,0,0`,
/// `Text="UIIT_STT_FRIENDLIST"`).
const HEADER_SORT: Area = (67.0, 21.0, 264.0, 24.0);
const HEADER_SORT_DDJ: &str = "media://interface/guild/gil_subj_button09.ddj";

/// `GDR_FRIEND_COMMAND_BUTTON_1..3:CIFButton` (`:224`, `:205`, `:186`), top to
/// bottom.
const COMMAND_YS: [f32; 3] = [55.0, 84.0, 113.0];
const COMMAND_KEYS: [(&str, &str); 3] = [
    ("UIIT_STT_GET_WHISPER", "Whisper"),
    ("UIIT_CTL_FRIENDADD", "Add friend"),
    ("UIIT_CTL_FRIENDDEL", "Delete friend"),
];

// --- The row prototype, `iffriendslot.txt` (3), slot-local ------------------

/// `GDR_FRIEND_SLOT_CONTACT:CIFStatic` (`:44`, Rect `20,6,0,0`), whether the friend is there.
const SLOT_CONTACT: Area = (20.0, 6.0, 12.0, 16.0);
const SLOT_CONTACT_OFF_DDJ: &str = "media://interface/guild/gil_contact_off.ddj";
const SLOT_CONTACT_ON_DDJ: &str = "media://interface/guild/gil_contact_on.ddj";

/// `GDR_FRIEND_SLOT_RACE_MARK:CIFStatic` (`:25`, Rect `73,4,16,16`).
const SLOT_RACE_MARK: Area = (73.0, 4.0, 16.0, 16.0);

/// `GDR_FRIEND_SLOT_NAME:CIFStatic` (`:6`, Rect `95,7,89,16`).
const SLOT_NAME: Area = (95.0, 7.0, 89.0, 16.0);

/// How the player looks at the list.
#[derive(Resource, Default, Debug, PartialEq, Eq)]
pub struct FriendView {
    /// The friend whose row was pressed, by its id: the rows move.
    picked: Option<u32>,
    /// Without it the rows go by the ids of the friends.
    by_name: bool,
}

/// What scrolls; its children are the rows.
#[derive(Component)]
pub struct FriendList {
    scale: f32,
}

/// A row, by the id of its friend.
#[derive(Component)]
struct FriendRow(u32);

/// The `GDR_FRIEND_NUMBER` readout.
#[derive(Component)]
pub struct FriendCountText;

// --- Spawning ---------------------------------------------------------------

/// Fill the Friend page container with the list page.
pub fn spawn_friend_page(
    page: &mut ChildSpawnerCommands,
    asset_server: &AssetServer,
    fonts: &FontAssets,
    ui_strings: &ClientUiStrings,
    s: f32,
) {
    let font = text_font(fonts, s);
    let image = |rect, path: &str| image(asset_server, rect, s, path.to_string());
    spawn_base(page, asset_server, s);

    page.spawn(image(HEADER_CAP_LEFT, HEADER_CAP_LEFT_DDJ));
    let text = ui_strings.get_or("UIIT_STT_FRIENDLIST", "Friends list");
    let text = caption(text, &font, VALUE_COLOR, s);
    spawn_button(page, asset_server, HEADER_SORT, HEADER_SORT_DDJ, text, s)
        .observe(|_: On<Activate>, mut view: ResMut<FriendView>| view.by_name = true);
    page.spawn(image(HEADER_CAP_RIGHT, HEADER_CAP_RIGHT_DDJ));

    let label = ui_strings.get_or("UIIT_CTL_FRIEND", "Friend");
    let count = count_text(0, MOST_FRIENDS);
    spawn_count(page, FriendCountText, label, count, &font, s);

    spawn_list(page, asset_server, LIST_RECT, s).insert(FriendList { scale: s });

    for (index, (y, (key, fallback))) in COMMAND_YS.iter().zip(COMMAND_KEYS).enumerate() {
        let text = ui_strings.get_or(key, fallback);
        let mut button = spawn_command(page, asset_server, *y, text, &font, s);
        match index {
            0 => button.observe(on_friend_whisper),
            1 => button.observe(on_friend_add),
            _ => button.observe(on_friend_delete),
        };
    }
}

/// Make the rows anew when a friend, the picked one or the order has changed, and first when the
/// page is there. The list stays where it was scrolled to.
pub fn update_friend_list(
    (roster, view): (Res<FriendRoster>, Res<FriendView>),
    (asset_server, fonts, tables): (Res<AssetServer>, Res<FontAssets>, Res<Tables>),
    lists: Query<(Entity, Ref<FriendList>)>,
    mut counts: Query<&mut TextSpan, With<FriendCountText>>,
    mut commands: Commands,
) {
    let Ok((entity, list)) = lists.single() else {
        return;
    };
    if !roster.is_changed() && !view.is_changed() && !list.is_added() {
        return;
    }
    let mut friends: Vec<_> = roster.friends.iter().collect();
    if view.by_name {
        friends.sort_by(|one, other| one.name.cmp(&other.name));
    }
    for mut count in &mut counts {
        count.0 = count_text(friends.len(), MOST_FRIENDS);
    }

    let s = list.scale;
    let font = text_font(&fonts, s);
    commands.entity(entity).despawn_related::<Children>();
    for (row, friend) in friends.into_iter().enumerate() {
        let picked = view.picked == Some(friend.char_id);
        let contact = match friend.is_offline {
            true => SLOT_CONTACT_OFF_DDJ,
            false => SLOT_CONTACT_ON_DDJ,
        };
        let race = race_mark(&tables, friend.char_model);
        spawn_row(
            &mut commands,
            &asset_server,
            (entity, ROW_WIDTH),
            row,
            picked,
            s,
        )
        .insert(FriendRow(friend.char_id))
        .observe(on_friend_row)
        .with_children(|row| {
            for (rect, art) in [(SLOT_CONTACT, contact), (SLOT_RACE_MARK, race)] {
                row.spawn(image(&asset_server, rect, s, art.to_string()));
            }
            row.spawn(value(SLOT_NAME, friend.name.clone(), &font, s));
        });
    }
}

// --- Behavior ---------------------------------------------------------------

fn on_friend_row(
    mut press: On<PointerPress>,
    rows: Query<&FriendRow>,
    mut view: ResMut<FriendView>,
) {
    press.propagate(false);
    if let Ok(row) = rows.get(press.entity) {
        view.picked = Some(row.0);
    }
}

/// "Whisper" — the chat's input, addressed to the picked friend.
fn on_friend_whisper(
    _: On<Activate>,
    (roster, view): (Res<FriendRoster>, Res<FriendView>),
    mut focus: ResMut<InputFocus>,
    mut chat: ResMut<ChatState>,
    mut input: Query<(Entity, &mut EditableText), With<ChatInputBox>>,
) {
    if let Some(friend) = view.picked.and_then(|id| roster.find(id)) {
        prefill_whisper_input(&friend.name, &mut focus, &mut chat, &mut input);
    }
}

/// "Add friend" — asks for a name, which is that of the targeted player to begin with.
fn on_friend_add(
    _: On<Activate>,
    selected: SelectedPlayer,
    boxes: BoxBuilder,
    mut commands: Commands,
) {
    let name = selected.name().unwrap_or_default();
    open_name_box(NameBox::Friend, name, &boxes, &mut commands);
}

/// "Delete friend" — asks first, as the original does. The box sends 0x7304.
fn on_friend_delete(
    _: On<Activate>,
    (roster, view): (Res<FriendRoster>, Res<FriendView>),
    mut pending: ResMut<PendingPetition>,
) {
    if let Some(friend) = view.picked.and_then(|id| roster.find(id)) {
        pending.0 = Some(Question::Unfriend {
            char_id: friend.char_id,
            name: friend.name.clone(),
        });
    }
}

#[cfg(test)]
mod tests {
    use bevy::text::TextEdit;
    use packets::agent::friend::FriendEntry;

    use super::*;
    use crate::plugins::hud::window_smoke::{click, hud_app};

    fn friend(char_id: u32, name: &str) -> FriendEntry {
        FriendEntry {
            char_id,
            name: name.into(),
            char_model: 1907,
            is_offline: false,
        }
    }

    fn rows(app: &mut App) -> Vec<(Entity, u32)> {
        let world = app.world_mut();
        let mut lists = world.query_filtered::<&Children, With<FriendList>>();
        let rows = lists.single(world).expect("the rows");
        let row = |row| Some((row, world.get::<FriendRow>(row)?.0));
        rows.iter().filter_map(row).collect()
    }

    /// Every friend has a row, more of them than the list is high. The header puts them by name,
    /// and the picked one stays picked.
    #[test]
    fn the_header_puts_the_rows_by_name() {
        let mut app = hud_app();
        let ids = 1..=MOST_FRIENDS as u32;
        let friends = ids
            .clone()
            .map(|id| friend(id, &format!("Friend{}", 90 - id)));
        app.world_mut().resource_mut::<FriendRoster>().friends = friends.collect();
        app.update();
        let shown: Vec<_> = rows(&mut app).into_iter().map(|(_, id)| id).collect();
        assert_eq!(shown, ids.clone().collect::<Vec<_>>());

        let (second, _) = rows(&mut app)[1];
        click(&mut app, second);
        let world = app.world_mut();
        let mut captions = world.query::<(&Text, &ChildOf)>();
        let header = captions
            .iter(world)
            .find(|(text, _)| text.0 == "Friends list");
        let entity = header.expect("the header").1.parent();
        world.trigger(Activate { entity });
        app.update();
        let shown: Vec<_> = rows(&mut app).into_iter().map(|(_, id)| id).collect();
        assert_eq!(shown, ids.rev().collect::<Vec<_>>());
        assert_eq!(app.world().resource::<FriendView>().picked, Some(2));
    }

    /// The commands go by the friend that was clicked, wherever its row is by
    /// then, and one that is no friend any more gets none of them.
    #[test]
    fn the_commands_act_on_the_picked_friend() {
        let mut app = App::new();
        app.init_resource::<InputFocus>()
            .init_resource::<ChatState>()
            .init_resource::<PendingPetition>()
            .insert_resource(FriendView {
                picked: Some(5),
                by_name: false,
            })
            .insert_resource(FriendRoster {
                friends: vec![friend(3, "Ann"), friend(5, "Bex")],
            });
        let world = app.world_mut();
        let input = world.spawn((ChatInputBox, EditableText::new(""))).id();
        let whisper = world.spawn_empty().observe(on_friend_whisper).id();
        let delete = world.spawn_empty().observe(on_friend_delete).id();

        world.trigger(Activate { entity: whisper });
        let text = world.get::<EditableText>(input).unwrap();
        assert_eq!(
            text.pending_edits.last(),
            Some(&TextEdit::Insert("$Bex ".into()))
        );

        world.trigger(Activate { entity: delete });
        let asked = world.resource_mut::<PendingPetition>().0.take();
        assert!(matches!(asked, Some(Question::Unfriend { char_id: 5, .. })));

        world.resource_mut::<FriendRoster>().friends.pop();
        world.trigger(Activate { entity: delete });
        assert!(world.resource::<PendingPetition>().0.is_none());
    }
}
