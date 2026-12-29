//! The one binding system (KONZEPT/06 §6.3.3): what a window's pure `bind`
//! says is written onto its controls.
//!
//! Idea: `bind` addresses controls by their NAME (`Target::Ctl`); the window
//! service has tagged each control with that name (`UiCtl`). Whenever the
//! window's state changes, or its window is built anew, one system per window
//! runs `bind` again and writes every operation onto the node it names: the
//! text of a label, an image, shown or hidden, enabled, ticked, a gauge's
//! share. What a later building block brings (rows, a choice, a cell's icon,
//! a text key) waits for that block and says so once.

use std::collections::HashMap;

use bevy::log::warn_once;
use bevy::prelude::*;
use bevy::ui::{Checked, InteractionDisabled};
use sro_layout::tree::CtlKey;

use crate::bind::{Bind, Op, Target, WindowSpec};
use crate::command::UiCtl;
use crate::gauge::Gauge;
use crate::layout::media_path;
use crate::windows::WindowRoot;

/// Writes `W::bind` onto `W`'s window. A window registered before its feature
/// made its state has nothing to show yet.
#[allow(clippy::too_many_arguments)]
pub(crate) fn apply_bind<W: WindowSpec>(
    state: Option<Res<W::Zustand>>,
    fresh: Query<&WindowRoot, Added<WindowRoot>>,
    controls: Query<(Entity, &UiCtl)>,
    children: Query<&Children>,
    mut texts: Query<&mut Text>,
    mut images: Query<&mut ImageNode>,
    asset_server: Res<AssetServer>,
    mut commands: Commands,
) {
    let Some(state) = state else {
        return;
    };
    let built = fresh.iter().any(|root| root.0 == W::ID);
    if !state.is_changed() && !built {
        return;
    }
    let mut b = Bind::default();
    W::bind(&state, &mut b);
    let by_key: HashMap<&CtlKey, Entity> = controls
        .iter()
        .filter(|(_, ctl)| ctl.0.window == W::ID && ctl.0.cell.is_none())
        .map(|(entity, ctl)| (&ctl.0.key, entity))
        .collect();
    for (target, op) in b.ops() {
        let Target::Ctl(key) = target else {
            warn_once!("bind: cells and rows wait for their building block");
            continue;
        };
        let Some(&entity) = by_key.get(key) else {
            continue;
        };
        let mut control = commands.entity(entity);
        match op {
            Op::Text(text) => {
                // a label's text is its child (`spawn_node`)
                let label = children
                    .get(entity)
                    .ok()
                    .and_then(|kids| kids.iter().find(|kid| texts.contains(*kid)));
                if let Some(mut shown) = label.and_then(|kid| texts.get_mut(kid).ok()) {
                    if shown.0 != *text {
                        shown.0.clone_from(text);
                    }
                }
            }
            Op::Image(Some(path)) => {
                let image = asset_server.load(media_path(path));
                match images.get_mut(entity) {
                    Ok(mut node) => node.image = image,
                    Err(_) => {
                        control.insert(ImageNode::new(image));
                    }
                }
            }
            Op::Image(None) => {
                control.remove::<ImageNode>();
            }
            Op::Visible(on) => {
                control.insert(if *on {
                    Visibility::Inherited
                } else {
                    Visibility::Hidden
                });
            }
            Op::Enabled(true) => {
                control.remove::<InteractionDisabled>();
            }
            Op::Enabled(false) => {
                control.insert(InteractionDisabled);
            }
            Op::Checked(true) => {
                control.insert(Checked);
            }
            Op::Checked(false) => {
                control.remove::<Checked>();
            }
            Op::Progress(share) => {
                control.insert(Gauge(*share));
            }
            Op::TextKey(_) | Op::Rows(_) | Op::Selected(_) | Op::Icon { .. } => {
                warn_once!("bind: {op:?} waits for its building block");
            }
        }
    }
}

#[cfg(test)]
mod test {
    use sro_layout::tree::CtlKey;

    use super::*;
    use crate::bind::LayoutRef;
    use crate::command::{UiRef, WindowId};

    #[derive(Resource)]
    struct Login {
        shard: String,
        busy: bool,
    }

    struct LoginWindow;

    impl WindowSpec for LoginWindow {
        const ID: WindowId = WindowId("login");
        const LAYOUT: LayoutRef = LayoutRef::Class("CPSTitle");
        type Zustand = Login;
        fn bind(z: &Login, b: &mut Bind) {
            b.text("GDR_STA_SERVER", z.shard.clone());
            b.enabled("GDR_BTN_OK", !z.busy);
            b.visible("GDR_BTN_CHANNEL", false);
        }
    }

    fn control(world: &mut World, key: &str) -> Entity {
        let ui = UiRef {
            window: LoginWindow::ID,
            key: CtlKey(key.to_string()),
            cell: None,
        };
        world.spawn((Node::default(), UiCtl(ui))).id()
    }

    /// The state goes onto the window's controls by their names, again on
    /// every change, and the window built anew shows it at once.
    #[test]
    fn the_state_is_written_onto_the_controls() {
        let mut app = App::new();
        app.add_plugins((
            bevy::app::TaskPoolPlugin::default(),
            bevy::asset::AssetPlugin::default(),
        ))
        .init_asset::<Image>()
        .add_systems(Update, apply_bind::<LoginWindow>);
        let world = app.world_mut();
        let server = control(world, "GDR_STA_SERVER");
        let label = world.spawn((Text::new(""), ChildOf(server))).id();
        let ok = control(world, "GDR_BTN_OK");
        let channel = control(world, "GDR_BTN_CHANNEL");
        world.spawn(WindowRoot(LoginWindow::ID));
        world.insert_resource(Login {
            shard: "Xian".into(),
            busy: false,
        });
        app.update();

        let world = app.world();
        assert_eq!(world.get::<Text>(label).unwrap().0, "Xian");
        assert!(world.get::<InteractionDisabled>(ok).is_none());
        assert_eq!(world.get::<Visibility>(channel), Some(&Visibility::Hidden));

        app.world_mut().resource_mut::<Login>().busy = true;
        app.update();
        assert!(app.world().get::<InteractionDisabled>(ok).is_some());
    }
}
