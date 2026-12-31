//! For which of the two teams of a fight a character is, as in the Battle Arena, and the dress that
//! shows it. All wear one dress then, over whatever they have on, in the colour of their team
//! [F OpenVSRO, e404152d5]. So does everybody in the war for a fortress, by [`SiegeSides`].
//!
//! The team comes with each character that comes into view, and with the own one at each arrival.
//! [`Foes`](super::foes::Foes) reads it.

use bevy::prelude::*;
use packets::agent::barena::ArenaSide;

use crate::commands::outfit::Worn;
use crate::commands::SkeletonBinding;
use crate::plugins::capes::CapeCut;
use crate::plugins::dynamic_resource_loader::PendingItemAttachment;
use crate::plugins::hud::inventory::model::{body_wrapper, remove_attached_item};
use crate::plugins::siege_sides::SiegeSides;
use crate::plugins::textdata::Tables;
use crate::scenes::SceneState;

/// The team that a character fights in. Who is in none has no such component.
#[derive(Component, Clone, Copy, Debug, PartialEq, Eq)]
pub struct Team(pub ArenaSide);

impl Team {
    /// Its dress by the material set, red for one team and blue for the other.
    fn dress(self) -> u32 {
        match self.0 {
            ArenaSide::A => 3,
            ArenaSide::B => 4,
        }
    }
}

/// Puts a character into a team, or out of its own.
pub fn join(commands: &mut Commands, who: Entity, side: Option<ArenaSide>) {
    let mut who = commands.entity(who);
    match side {
        Some(side) => who.try_insert(Team(side)),
        None => who.try_remove::<Team>(),
    };
}

/// The material set of the dress that a character shows now.
#[derive(Component)]
struct ShownDress(u32);

type Dressed<'a> = (
    Entity,
    &'a CapeCut,
    Option<&'a Team>,
    Option<&'a ShownDress>,
);

fn show_dresses(
    characters: Query<Dressed>,
    sides: SiegeSides,
    children: Query<&Children>,
    bodies: Query<(), With<SkeletonBinding>>,
    pending: Query<(Entity, &PendingItemAttachment, &ChildOf)>,
    tables: Res<Tables>,
    asset_server: Res<AssetServer>,
    mut commands: Commands,
) {
    for (who, cut, team, shown) in &characters {
        let dress = team.map(|team| team.dress()).or_else(|| sides.dress(who));
        let shown = shown.map(|shown| shown.0);
        if dress == shown {
            continue;
        }
        // Until its body is there, nothing can hang on it.
        let Some(body) = body_wrapper(&children, &bodies, who) else {
            continue;
        };
        let model = |dress| {
            let [man, woman] = tables.added_models.of_side(dress)?;
            let path = if cut.man { man } else { woman };
            Some(asset_server.load(format!("data://{path}")))
        };
        if let Some(model) = shown.and_then(model) {
            remove_attached_item(&mut commands, &pending, who, body, model);
        }
        let Some(dress) = dress else {
            commands.entity(who).try_remove::<ShownDress>();
            continue;
        };
        commands.entity(who).try_insert(ShownDress(dress));
        if let Some(model) = model(dress) {
            commands.spawn((
                Name::from("dress of a team"),
                PendingItemAttachment(model),
                Worn::Side(dress),
                ChildOf(who),
            ));
        }
    }
}

pub struct TeamsPlugin;

impl Plugin for TeamsPlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(Update, show_dresses.run_if(in_state(SceneState::GameWorld)));
    }
}

#[cfg(test)]
mod tests {
    use bevy::state::app::StatesPlugin;

    use super::*;
    use crate::assets::bsr::resource::SroResource;
    use crate::assets::textdata::visualchange::AddedModels;
    use crate::plugins::siege_sides::tests::{at_peace, go_to_war};

    #[test]
    fn who_changes_the_team_changes_the_dress() {
        let dress = |set| {
            let models = "res\\fort_man.bsr\tres\\fort_woman.bsr";
            format!("1\t1\tdress\t5\t1\t0\t0\t0\t0\txxx\txxx\txxx\txxx\t0\t0\t0\t40\t{set}\txxx\t{models}")
        };
        let rows = [0, 3, 4].map(dress).join("\r\n");
        let mut app = App::new();
        app.add_plugins((
            MinimalPlugins,
            StatesPlugin,
            AssetPlugin::default(),
            TeamsPlugin,
        ))
        .insert_state(SceneState::GameWorld)
        .init_asset::<SroResource>()
        .insert_resource(Tables {
            added_models: AddedModels::parse(&rows).unwrap(),
            ..default()
        });
        at_peace(&mut app);
        let who = app.world_mut().spawn(CapeCut { man: false }).id();
        let body = SkeletonBinding {
            bones: default(),
            bind_poses: default(),
        };
        app.world_mut().spawn((body, ChildOf(who)));

        let wears = |app: &mut App, side| {
            join(&mut app.world_mut().commands(), who, side);
            app.update();
            let mut hung = app.world_mut().query::<(&Worn, &PendingItemAttachment)>();
            let hung = hung.iter(app.world()).map(|(worn, model)| {
                let path = model.0.path().map(ToString::to_string);
                (*worn, path.unwrap_or_default())
            });
            hung.collect::<Vec<_>>()
        };
        let woman = || String::from("data://res/fort_woman.bsr");
        let [a, b] = [ArenaSide::A, ArenaSide::B].map(Some);
        assert_eq!(wears(&mut app, a), [(Worn::Side(3), woman())]);
        assert_eq!(wears(&mut app, b), [(Worn::Side(4), woman())]);
        assert_eq!(wears(&mut app, None), []);
        go_to_war(app.world_mut(), &[]);
        assert_eq!(wears(&mut app, None), [(Worn::Side(0), woman())]);
    }
}
