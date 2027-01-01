//! The box in which the master gives a member a post in the war for a fortress, or takes the
//! one it has `[F OpenVSRO, e404152d5: CIFGuildPositionGrant]`.
//!
//! `resinfo/ifguildpositiongrant.txt` says where everything stands. **Stated deviation (ADR
//! 0009).** The English names of the posts are longer than their lines, so they wrap.

use bevy::prelude::*;
use bevy::ui::InteractionDisabled;
use bevy::ui_widgets::Activate;

use packets::agent::guild::{GuildData, GuildMember};
use sro_ui::tooltip::{Tooltip, TooltipSource};

use crate::plugins::hud::academy::circles::{spawn_circle, Picked};
use crate::plugins::hud::game_window::{spawn_blacksquare, tiles};
use crate::plugins::hud::modal_dialog::{plate_node, Area, BoxBuilder, BoxButton, BoxPlan};
use crate::plugins::net::guild::posts::POSTS;
use crate::plugins::net::guild::GuildAction;
use crate::plugins::net::siege::FortressHolders;

const PLAN: BoxPlan = BoxPlan {
    size: (286.0, 310.0),
    title: (10.0, 11.0, 265.0, 12.0),
    title_text: ("UIIT_CTL_GUILD_POSITION_GRANT", "Position allocating"),
    confirm: (64.0, 268.0, 76.0, 24.0),
    cancel: Some((152.0, 268.0, 76.0, 24.0)),
};
const PLATE: Area = (25.0, 47.0, 235.0, 204.0);
const GROUND: Area = (27.0, 49.0, 231.0, 200.0);
const GROUND_DDJ: &str = "media://interface/ifcommon/bg_tile/com_bg_tile_e.ddj";

/// The first circle and the two lines beside it, and how far it is to the next.
const CIRCLE: Area = (68.0, 66.0, 16.0, 16.0);
const WORDS: Area = (94.0, 59.0, 160.0, 30.0);
const STEP: f32 = 30.0;

/// The words of a post that only a guild with a fortress has, in one without.
const LOCKED_TEXT: Color = Color::srgb(1.0, 74.0 / 255.0, 74.0 / 255.0);

/// Of the last circle, which takes the post away.
const NO_POST: u8 = 0;
/// No circle has this number: none is filled as the box opens.
const NOT_PICKED: u8 = u8::MAX;

/// On the root: the number of the member that gets the post.
#[derive(Component)]
pub struct PostsBox(u32);

/// `area` in the line of the box with this number, from 0.
fn in_line(line: usize, (x, y, width, height): Area) -> Area {
    (x, y + STEP * line as f32, width, height)
}

pub fn open_posts_box(
    member: &GuildMember,
    guild: &GuildData,
    holders: &FortressHolders,
    boxes: &BoxBuilder,
    commands: &mut Commands,
) {
    let has_fortress = holders.held_by(&guild.name).is_some();
    let root = (
        PostsBox(member.member_id),
        Picked(NOT_PICKED),
        Name::from("Position allocating"),
    );
    let words = |line, text, color| {
        let place = Node {
            align_items: AlignItems::Center,
            ..plate_node(in_line(line, WORDS))
        };
        (place, children![boxes.words(text, color, Justify::Left)])
    };
    boxes.open(commands, root, &PLAN, on_posts_button, |plate| {
        let (asset_server, s) = (&boxes.asset_server, boxes.scale());
        plate.spawn(tiles(asset_server, GROUND, s, GROUND_DDJ));
        spawn_blacksquare(plate, asset_server, PLATE, s);
        for (line, post) in POSTS.iter().enumerate() {
            let mut circle = spawn_circle(plate, boxes, in_line(line, CIRCLE), post.number);
            let mut color = Color::WHITE;
            if post.of_fortress && !has_fortress {
                circle.insert(InteractionDisabled);
                color = LOCKED_TEXT;
            }
            let members = guild.members.iter();
            let given = members.filter(|member| member.fortress_position == post.number);
            let free = post.places.saturating_sub(given.count());
            let name = boxes.text(post.name.0, post.name.1);
            let about = boxes.text(post.about.0, post.about.1);
            plate.spawn((
                words(line, format!("{name} ({free})"), color),
                TooltipSource(Tooltip::plain(about)),
                Pickable::default(),
            ));
        }
        let last = POSTS.len();
        spawn_circle(plate, boxes, in_line(last, CIRCLE), NO_POST);
        let name = boxes.text("UIIT_STT_FORT_GUILD_POSITION_NOT", "No position");
        plate.spawn(words(last, name, Color::WHITE));
    });
}

/// While no circle is filled there is nothing to confirm, and the box stays.
fn on_posts_button(
    activate: On<Activate>,
    buttons: Query<&BoxButton>,
    boxes: Query<(&PostsBox, &Picked)>,
    mut actions: MessageWriter<GuildAction>,
    mut commands: Commands,
) {
    let Ok(button) = buttons.get(activate.entity) else {
        return;
    };
    if let (true, Ok((member, picked))) = (button.confirms, boxes.get(button.root)) {
        if picked.0 == NOT_PICKED {
            return;
        }
        actions.write(GuildAction::Appoint {
            member_id: member.0,
            post: picked.0,
        });
    }
    commands.entity(button.root).despawn();
}

#[cfg(test)]
mod tests {
    use bevy::ecs::system::RunSystemOnce;

    use super::*;
    use crate::plugins::hud::academy::circles::Circle;
    use crate::plugins::hud::community::guild::test::{member, record};
    use crate::plugins::hud::modal_dialog::{box_app, press};

    /// The box for Wolf, 7, in a guild with a deputy.
    fn open(app: &mut App, holders: &FortressHolders) {
        let mut guild = record();
        guild.members = [("Wolf", 7, 0), ("Bear", 8, 2)]
            .map(|(name, member_id, fortress_position)| GuildMember {
                member_id,
                fortress_position,
                ..member(name, false)
            })
            .into();
        let holders = holders.clone();
        let open = move |boxes: BoxBuilder, mut commands: Commands| {
            open_posts_box(&guild.members[0], &guild, &holders, &boxes, &mut commands);
        };
        app.world_mut().run_system_once(open).unwrap();
    }

    #[test]
    fn a_post_shows_its_free_places_and_whether_the_guild_can_have_it() {
        let guild = record().name;
        let without = [false, true, true, true, false, false];
        for (holders, expected) in [
            (FortressHolders::default(), without),
            (FortressHolders::with(1, &guild, "Master"), [false; 6]),
        ] {
            let mut app = box_app();
            open(&mut app, &holders);
            let world = app.world_mut();
            let mut circles = world.query::<(&Circle, Has<InteractionDisabled>)>();
            let mut locked: Vec<_> = circles.iter(world).map(|(at, is)| (at.0, is)).collect();
            locked.sort_by_key(|(post, _)| (*post == NO_POST, *post));
            let locked: Vec<_> = locked.into_iter().map(|(_, is)| is).collect();
            assert_eq!(locked, expected);

            let mut texts = world.query::<&Text>();
            let texts: Vec<_> = texts.iter(world).map(|text| text.0.as_str()).collect();
            for line in [
                "Second in command in the fortress war (3)",
                "Fortress war administrator (1)",
                "Military engineer (10)",
                "No position",
            ] {
                assert!(texts.contains(&line), "{line} is not in {texts:?}");
            }
        }
    }

    #[test]
    fn the_post_that_was_picked_is_given() {
        for (picked, confirms, given, stays) in [
            (None, true, None, true),
            (Some(32), true, Some(32), false),
            (Some(NO_POST), true, Some(NO_POST), false),
            (Some(32), false, None, false),
        ] {
            let mut app = box_app();
            app.add_message::<GuildAction>();
            open(&mut app, &FortressHolders::default());
            let world = app.world_mut();
            if let Some(post) = picked {
                let mut circles = world.query::<(Entity, &Circle)>();
                let circle = circles.iter(world).find(|(_, circle)| circle.0 == post);
                let entity = circle.unwrap().0;
                world.trigger(Activate { entity });
            }
            press(world, confirms);
            let mut actions = world.resource_mut::<Messages<GuildAction>>();
            let sent: Vec<_> = actions.drain().collect();
            let expected = given.map(|post| GuildAction::Appoint { member_id: 7, post });
            assert_eq!(sent, Vec::from_iter(expected), "{picked:?}");
            let mut boxes = world.query::<&PostsBox>();
            assert_eq!(boxes.iter(world).count() == 1, stays, "{picked:?}");
        }
    }
}
