//! The pictures of what works on a body in the world, `CIFBuffViewer`: its skill buffs, and under
//! them its curses and ailments. The target window and the panel of the attack pet have one each.

use bevy::picking::hover::Hovered;
use bevy::prelude::*;

use packets::agent::prelude::BadStatus;
use sro_ui::windows::CloseWindows;

use crate::plugins::hud::magic_state_board::{ailment_icon, Bearer, BuffIcon, GaugeSource};
use crate::plugins::net::entities::EntityAilments;
use crate::plugins::skills::status::{ActiveBuffs, BuffInstance};
use crate::plugins::textdata::Tables;

/// How far the ailments stand under the rows of the buffs, or under the top without any
/// [F OpenVSRO, e404152d5: CIFBuffViewer::ArrangeBuffSlots].
const KIND_GAP: f32 = 2.0;

/// How the pictures of a viewer stand, in pixels of the original.
#[derive(Clone, Copy, Default)]
pub struct Grid {
    pub columns: usize,
    pub pitch: f32,
    pub picture: f32,
    /// How many rows each of the two kinds fills at most, if its window says.
    pub rows: Option<usize>,
}

impl Grid {
    /// How many pictures there are of a kind at most.
    fn most(self) -> usize {
        self.rows.map_or(usize::MAX, |rows| rows * self.columns)
    }

    /// The left and the top of the picture `nth` of a kind whose rows begin at `top`.
    fn place(self, nth: usize, top: f32) -> Vec2 {
        let (column, row) = (nth % self.columns, nth / self.columns);
        vec2(column as f32, row as f32) * self.pitch + vec2(0.0, top)
    }

    /// Where the rows of the ailments begin under so many `buffs`.
    fn under(self, buffs: usize) -> f32 {
        buffs.div_ceil(self.columns) as f32 * self.pitch + KIND_GAP
    }
}

/// A picture, and what its hint is about.
type EffectIcon = (String, GaugeSource);

/// A viewer. It has no size: what it shows grows from its node to the right and down. Its window
/// says whose effects these are.
#[derive(Component, Clone, Default)]
pub struct BuffViewer {
    pub grid: Grid,
    /// The scale that its window was built at.
    pub scale: f32,
    pub bearer: Option<Bearer>,
    shown: Option<(Bearer, [Vec<EffectIcon>; 2])>,
}

impl BuffViewer {
    pub fn new(grid: Grid, scale: f32) -> Self {
        Self {
            grid,
            scale,
            ..default()
        }
    }
}

/// What a body wears: its skill buffs in the order it holds them, and the curses among them before
/// the ailments the server reports, lowest bit first. A buff without a picture is left out, and
/// nothing is added to a kind that has its `most`
/// [F OpenVSRO, e404152d5: CIFBuffViewer::AddSkillBuff, CIFBuffViewer::AddAbnormalState].
fn worn(
    buffs: &[BuffInstance],
    ailments: BadStatus,
    is_curse: impl Fn(&BuffInstance) -> bool,
    most: usize,
) -> [Vec<EffectIcon>; 2] {
    let picture = |buff: &BuffInstance| {
        let source = GaugeSource::Buff(buff.codename.clone());
        Some((buff.icon.clone()?, source))
    };
    let (curses, buffs): (Vec<_>, Vec<_>) = buffs.iter().partition(|buff| is_curse(buff));
    let curses = curses.into_iter().filter_map(picture);
    let ailments = ailments.ailments();
    let ailments = ailments.map(|ailment| (ailment_icon(ailment), GaugeSource::Ailment(ailment)));
    [
        buffs.into_iter().filter_map(picture).take(most).collect(),
        curses.chain(ailments).take(most).collect(),
    ]
}

/// Makes the pictures of a viewer again when its bearer or what that one wears is another. They
/// take the pointer themselves and say under it what they are
/// (`skill_window::ui::update_skill_tooltip`).
pub(super) fn fill_viewers(
    tables: Res<Tables>,
    asset_server: Res<AssetServer>,
    bodies: Query<(Option<&ActiveBuffs>, Option<&EntityAilments>)>,
    mut viewers: Query<(Entity, &mut BuffViewer)>,
    mut commands: Commands,
) {
    let is_curse = |buff: &BuffInstance| {
        let row = buff
            .skill_id
            .and_then(|id| tables.skill_data.get(&(id as i32)));
        row.is_some_and(|row| row.carries("bbuf"))
    };
    for (entity, mut viewer) in &mut viewers {
        let (grid, scale) = (viewer.grid, viewer.scale);
        let wanted = viewer.bearer.and_then(|bearer| {
            let (buffs, ailments) = bodies.get(bearer.body).ok()?;
            let buffs = buffs.map_or(&[][..], |buffs| &buffs.0);
            let ailments = ailments.map(|ailing| ailing.0).unwrap_or_default();
            Some((bearer, worn(buffs, ailments, is_curse, grid.most())))
        });
        if viewer.shown == wanted {
            continue;
        }
        let mut viewer_node = commands.entity(entity);
        viewer_node.despawn_related::<Children>();
        if let Some((bearer, kinds)) = &wanted {
            let tops = [0.0, grid.under(kinds[0].len())];
            viewer_node.with_children(|pictures| {
                for (kind, top) in kinds.iter().zip(tops) {
                    for (nth, (icon, source)) in kind.iter().enumerate() {
                        let at = grid.place(nth, top) * scale;
                        pictures.spawn((
                            BuffIcon(source.clone()),
                            *bearer,
                            Hovered::default(),
                            Node {
                                position_type: PositionType::Absolute,
                                left: px(at.x),
                                top: px(at.y),
                                width: px(grid.picture * scale),
                                height: px(grid.picture * scale),
                                ..default()
                            },
                            ImageNode {
                                image: asset_server.load(icon.clone()),
                                image_mode: NodeImageMode::Stretch,
                                ..default()
                            },
                        ));
                    }
                }
            });
        }
        viewer.shown = wanted;
    }
}

pub struct BuffViewerPlugin;

impl Plugin for BuffViewerPlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(
            Update,
            fill_viewers.after(CloseWindows).run_if(super::hud_scenes),
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use packets::agent::prelude::Ailment;

    fn path(icon: &str) -> String {
        format!("media://icon/{icon}.ddj")
    }

    fn a_buff(icon: Option<&str>) -> BuffInstance {
        BuffInstance {
            codename: String::new(),
            timer: Timer::default(),
            loop_effects: Vec::new(),
            icon: icon.map(path),
            instance_id: None,
            skill_id: None,
            partner: None,
        }
    }

    /// A curse stands before the ailments and not among the buffs, a buff without a picture is left
    /// out, and no kind has more than the most.
    #[test]
    fn a_curse_stands_before_the_ailments_and_not_among_the_buffs() {
        let buffs = [None, Some("curse"), Some("song"), Some("shield")].map(a_buff);
        let ailments = BadStatus(Ailment::Stun.bit() | Ailment::Burn.bit());
        let is_curse = |buff: &BuffInstance| buff.icon == Some(path("curse"));
        let at_most = |most| {
            let kinds = worn(&buffs, ailments, is_curse, most);
            kinds.map(|kind| kind.into_iter().map(|(icon, _)| icon).collect::<Vec<_>>())
        };
        let [burn, stun] = [Ailment::Burn, Ailment::Stun].map(ailment_icon);
        assert_eq!(
            at_most(usize::MAX),
            [
                vec![path("song"), path("shield")],
                vec![path("curse"), burn, stun]
            ]
        );
        assert_eq!(at_most(1), [vec![path("song")], vec![path("curse")]]);
    }

    /// The pictures stand in rows, and the ailments two pixels under them, also when there are no
    /// buffs. Without a bearer there are none.
    #[test]
    fn the_pictures_stand_in_rows_and_the_ailments_two_pixels_under_them() {
        let mut app = App::new();
        app.add_plugins((
            bevy::app::TaskPoolPlugin::default(),
            bevy::asset::AssetPlugin::default(),
        ))
        .init_asset::<Image>()
        .init_resource::<Tables>()
        .add_systems(Update, fill_viewers);
        let grid = Grid {
            columns: 2,
            pitch: 23.0,
            picture: 20.0,
            rows: None,
        };
        let world = app.world_mut();
        let stunned = EntityAilments(BadStatus(Ailment::Stun.bit()));
        let buffs = ["a", "b", "c"].map(|icon| a_buff(Some(icon)));
        let body = world.spawn((ActiveBuffs(buffs.into()), stunned)).id();
        let bearer = Bearer {
            body,
            is_own_pet: false,
        };
        let viewer = BuffViewer {
            bearer: Some(bearer),
            ..BuffViewer::new(grid, 2.0)
        };
        let viewer = world.spawn(viewer).id();
        let places = |app: &mut App| -> Vec<(Val, Val)> {
            app.update();
            let world = app.world();
            let pictures = world.get::<Children>(viewer).map(|held| held.to_vec());
            let place = |picture| {
                let node = world.get::<Node>(picture).expect("a picture has a node");
                (node.left, node.top)
            };
            pictures
                .unwrap_or_default()
                .into_iter()
                .map(place)
                .collect()
        };
        let rows = [(0.0, 0.0), (46.0, 0.0), (0.0, 46.0), (0.0, 96.0)];
        assert_eq!(
            places(&mut app),
            rows.map(|(left, top)| (px(left), px(top)))
        );

        app.world_mut().entity_mut(body).remove::<ActiveBuffs>();
        assert_eq!(places(&mut app), [(px(0.0), px(4.0))]);
        app.world_mut()
            .get_mut::<BuffViewer>(viewer)
            .expect("the viewer")
            .bearer = None;
        assert!(places(&mut app).is_empty());
    }
}
