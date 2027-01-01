//! The titles of the stalls in a market street, moved apart so that they can be read.
//!
//! Idea: `update_nameplates` has laid every plate at its head, and its order is kept here. The
//! nearest title takes its own place, and each further one that would cover one already placed
//! goes up over it, by its `UiTransform` alone, so that no layout runs again. The places taken are
//! kept in rows as high as a line, so a title is compared with three rows and not with all. The
//! names and the guilds of all plates are taken from the start, as they do not move.
//! Farther titles are smaller, and the one under the pointer lies on top in full size.
//!
//! A stated deviation (ADR 0009): the original draws each title over its owner, whatever it covers
//! [F OpenVSRO, e404152d5]. `hud.spread_stall_titles` off gives that back.

use bevy::ecs::entity::EntityHashMap;
use bevy::math::StableInterpolate;
use bevy::platform::collections::HashMap;
use bevy::prelude::*;
use bevy::ui::{ComputedNode, UiTransform, Val2};
use sro_ui::screen::UiScreen;

use super::{Nameplate, NameplateAbove, LINE_RISE, MAX_DISTANCE};
use crate::plugins::config::ClientConfig;
use crate::plugins::hud::layer;

/// How far up a title may go. Beyond six lines nobody can tell whose it is, so it stays at its
/// own place, behind the nearer ones.
const MAX_RISE: f32 = 6.0 * LINE_RISE;
/// Each step clears at least one title, and two titles can overlap by any part of a line.
const MAX_STEPS: usize = 12;
/// Up to this distance a title has its full size, about the width of a market street. From there
/// it shrinks to `FAR_SCALE` where the names end.
const FULL_SIZE_DISTANCE: f32 = 60.0;
/// 13 px letters are 9 px high with it, the smallest that can still be read.
const FAR_SCALE: f32 = 0.7;
/// How fast a title goes to its new place, per second: most of the way in a quarter of one, so
/// that it does not jump when a nearer one comes by.
const GLIDE: f32 = 10.0;

/// The title of a stall on a plate, as `update_nameplates` has laid it.
pub(super) struct StallTitle {
    /// Its line over the name, 0 for the lowest.
    pub line: usize,
    /// `Label::rank`: the distance from the own character, 0 for who is picked.
    pub rank: f32,
}

/// How a title is drawn this frame.
struct Drawn {
    rise: f32,
    scale: f32,
    pointed: bool,
}

/// How large a title is at this distance.
fn scale_at(distance: f32) -> f32 {
    let far = (distance - FULL_SIZE_DISTANCE) / (MAX_DISTANCE - FULL_SIZE_DISTANCE);
    1.0 + (FAR_SCALE - 1.0) * far.clamp(0.0, 1.0)
}

/// How far each title goes up over the `names` and the nearer titles. All are at most one line
/// high, and the nearest title is the first.
fn rises(names: &[Rect], titles: &[Rect]) -> Vec<f32> {
    let row_of = |place: &Rect| (place.min.y / LINE_RISE).floor() as i32;
    let mut rows: HashMap<i32, Vec<Rect>> = HashMap::default();
    for name in names {
        rows.entry(row_of(name)).or_default().push(*name);
    }
    let mut rise_of = |title: &Rect| {
        let mut rise = 0.0_f32;
        for _ in 0..MAX_STEPS {
            let up = Vec2::Y * rise;
            let place = Rect::from_corners(title.min - up, title.max - up);
            let row = row_of(&place);
            let near = (row - 1..=row + 1)
                .filter_map(|row| rows.get(&row))
                .flatten();
            let covered = near.filter(|taken| taken.intersect(place).size().min_element() > 0.5);
            let Some(top) = covered.map(|taken| taken.min.y).reduce(f32::min) else {
                rows.entry(row).or_default().push(place);
                return rise;
            };
            rise = title.max.y - top;
            if rise > MAX_RISE || title.min.y < rise {
                break;
            }
        }
        0.0
    };
    titles.iter().map(&mut rise_of).collect()
}

pub(super) fn spread_stall_titles(
    config: Res<ClientConfig>,
    time: Res<Time>,
    screen: UiScreen,
    plates: Query<(&Nameplate, &ComputedNode)>,
    mut texts: Query<
        (Entity, &mut UiTransform, &ComputedNode, Has<GlobalZIndex>),
        With<NameplateAbove>,
    >,
    // by the owner of the stall, how far up his title was drawn
    mut last: Local<EntityHashMap<f32>>,
    mut commands: Commands,
) {
    let size = |node: &ComputedNode| node.size * node.inverse_scale_factor;
    let (mut names, mut titles) = (Vec::new(), Vec::new());
    if config.hud.spread_stall_titles {
        for (plate, name) in &plates {
            let Some(owner) = plate.of else {
                continue;
            };
            let name = size(name);
            let middle = plate.at - Vec2::Y * name.y / 2.0;
            let height = name.y.min(LINE_RISE);
            names.push(Rect::from_center_size(middle, Vec2::new(name.x, height)));
            for (line, text) in plate.above.into_iter().enumerate() {
                let Ok((.., node, _)) = texts.get(text) else {
                    continue;
                };
                let stall = plate.stall.as_ref().filter(|stall| stall.line == line);
                let scale = stall.map_or(1.0, |stall| scale_at(stall.rank));
                let half = Vec2::new(size(node).x * scale, LINE_RISE) / 2.0;
                let up = name.y + line as f32 * LINE_RISE + half.y;
                let place = Rect::from_center_half_size(plate.at - Vec2::Y * up, half);
                match stall {
                    Some(stall) => titles.push((stall.rank, owner, text, scale, place)),
                    None => names.push(place),
                }
            }
        }
    }
    titles.sort_unstable_by(|a, b| a.0.total_cmp(&b.0).then(a.1.cmp(&b.1)));

    let places: Vec<Rect> = titles.iter().map(|title| title.4).collect();
    let mut pointer = screen.cursor();
    let mut drawn: EntityHashMap<Drawn> = EntityHashMap::default();
    let mut now: EntityHashMap<f32> = EntityHashMap::default();
    for ((_, owner, text, scale, place), goal) in titles.into_iter().zip(rises(&names, &places)) {
        let mut rise = last.get(&owner).copied().unwrap_or(goal);
        rise.smooth_nudge(&goal, GLIDE, time.delta_secs());
        if (goal - rise).abs() < 0.5 {
            rise = goal;
        }
        now.insert(owner, rise);
        // the first under the pointer is the nearest, and there is only one
        let pointed = pointer
            .take_if(|pointer| place.contains(*pointer + Vec2::Y * rise))
            .is_some();
        let scale = if pointed { 1.0 } else { scale };
        drawn.insert(
            text,
            Drawn {
                rise,
                scale,
                pointed,
            },
        );
    }
    *last = now;

    for (text, mut transform, _, on_top) in &mut texts {
        // a slot changes hands, so a text without a title goes back to its place
        let drawn = drawn.get(&text);
        transform.set_if_neq(drawn.map_or(UiTransform::IDENTITY, |drawn| UiTransform {
            translation: Val2::px(0.0, -drawn.rise),
            scale: Vec2::splat(drawn.scale),
            ..UiTransform::IDENTITY
        }));
        // Any `GlobalZIndex` takes a node out of the order of its parent, 0 too, so only the
        // title under the pointer has one. The `ZIndex` lays it over the picked names.
        let pointed = drawn.is_some_and(|drawn| drawn.pointed);
        if pointed && !on_top {
            let on_top = (layer::OWN_NAMEPLATE, ZIndex(1));
            commands.entity(text).insert(on_top);
        } else if !pointed && on_top {
            commands.entity(text).remove::<GlobalZIndex>();
        }
    }
}

#[cfg(test)]
mod tests {
    use bevy::ecs::system::RunSystemOnce;
    use bevy::window::PrimaryWindow;

    use super::*;
    use crate::plugins::hud::window_smoke::hud_app;

    fn title(x: f32, y: f32) -> Rect {
        Rect::from_center_size(Vec2::new(x, y), Vec2::new(80.0, LINE_RISE))
    }

    #[test]
    fn who_covers_a_nearer_title_goes_up_over_it() {
        let own_places = [title(100.0, 300.0), title(200.0, 300.0)];
        assert_eq!(rises(&[], &own_places), [0.0, 0.0]);

        let near = title(100.0, 300.0);
        let titles = [near, title(120.0, 305.0), title(90.0, 295.0)];
        assert_eq!(rises(&[], &titles), [0.0, 25.0, 35.0]);
    }

    /// A name that only touches the title from below is that of its owner.
    #[test]
    fn a_title_goes_up_over_the_name_of_another() {
        let own_name = title(100.0, 320.0);
        let titles = [title(100.0, 300.0)];
        assert_eq!(rises(&[own_name], &titles), [0.0]);
        assert_eq!(rises(&[own_name, title(150.0, 295.0)], &titles), [25.0]);
    }

    #[test]
    fn no_title_leaves_the_screen_or_goes_far_from_its_owner() {
        let crowd = rises(&[], &[title(100.0, 500.0); 100]);
        assert_eq!(crowd.iter().filter(|rise| **rise > 0.0).count(), 6);
        assert!(crowd.iter().all(|rise| *rise <= MAX_RISE));

        assert_eq!(rises(&[], &[title(100.0, 15.0); 2]), [0.0, 0.0]);
    }

    /// Two stalls in the same place, with the pointer on the title of the farther one.
    #[test]
    fn the_title_under_the_pointer_is_on_top_until_the_switch_is_off() {
        let mut app = hud_app();
        let mut window = Window {
            resolution: (800, 600).into(),
            ..default()
        };
        window.set_cursor_position(Some(Vec2::new(400.0, 270.0)));
        app.world_mut().spawn((window, PrimaryWindow));
        let node = ComputedNode {
            size: Vec2::new(80.0, LINE_RISE),
            inverse_scale_factor: 1.0,
            ..default()
        };
        let world = app.world_mut();
        let slots: Vec<Entity> = world
            .query_filtered::<Entity, With<Nameplate>>()
            .iter(world)
            .take(2)
            .collect();
        let texts = [0, 1].map(|i| {
            let owner = world.spawn_empty().id();
            let mut plate = world.get_mut::<Nameplate>(slots[i]).expect("a slot");
            plate.of = Some(owner);
            plate.at = Vec2::new(400.0, 300.0);
            plate.stall = Some(StallTitle {
                line: 0,
                rank: [0.0, MAX_DISTANCE][i],
            });
            let text = plate.above[0];
            world.entity_mut(text).insert(node);
            text
        });
        let mut seen = |spreads: bool| {
            let mut config = app.world_mut().resource_mut::<ClientConfig>();
            config.hud.spread_stall_titles = spreads;
            app.world_mut()
                .run_system_once(spread_stall_titles)
                .expect("the system runs");
            texts.map(|text| {
                let text = app.world().entity(text);
                let transform = *text.get::<UiTransform>().expect("a transform");
                (transform, text.contains::<GlobalZIndex>())
            })
        };
        let own_place = (UiTransform::IDENTITY, false);
        let over = UiTransform::from_translation(Val2::px(0.0, -LINE_RISE));
        assert_eq!(seen(true), [own_place, (over, true)]);
        assert_eq!(seen(false), [own_place, own_place]);
    }
}
