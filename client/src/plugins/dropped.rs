//! What falls to the ground in sight. Gold comes down as loose coins, and then the pile lies
//! there [F OpenVSRO, e404152d5]; everything else lies there at once. It rings as it falls:
//! `play_drop_sound` in `audio_events.rs`.

use bevy::prelude::*;

use super::dynamic_resource_loader::UnloadedResource;
use crate::assets::bsr::resource::SroResource;
use crate::commands::{AnimationLibrary, SpawnedFromResource};
use crate::scenes::in_playable_world;

/// The falling coins, whatever the size of the pile.
const COINS: &str = "data://res/item/etc/drop_ch_money_ing.bsr";

/// An item that fell there just now, and did not lie there when it came into sight.
#[derive(Component)]
pub struct JustDropped;

/// The pile that takes the place of the coins.
#[derive(Component)]
pub struct Becomes(Handle<SroResource>);

/// Coins that fall, and then the `pile`.
pub fn falling_gold(
    asset_server: &AssetServer,
    pile: Handle<SroResource>,
) -> (UnloadedResource, Becomes) {
    (UnloadedResource(asset_server.load(COINS)), Becomes(pile))
}

/// The coins fall once, where another body repeats its first clip.
fn fall(
    mut came: Query<(&ChildOf, &AnimationLibrary, &mut AnimationPlayer), Added<AnimationLibrary>>,
    gold: Query<(), With<Becomes>>,
) {
    for (item, library, mut player) in &mut came {
        if gold.contains(item.parent()) {
            player.stop_all();
            player.play(library.entries[0].node);
        }
    }
}

/// The pile is loaded when the coins are down, and they go when it is there.
fn lie(
    gold: Query<(Entity, &Becomes, &Children), Without<UnloadedResource>>,
    bodies: Query<(&SpawnedFromResource, Option<&AnimationPlayer>)>,
    mut commands: Commands,
) {
    for (item, Becomes(pile), children) in &gold {
        let of = |body| bodies.get(body).ok();
        let coins = children
            .iter()
            .filter(|body| of(*body).is_some_and(|(from, _)| from.0 != *pile));
        if children
            .iter()
            .any(|body| of(body).is_some_and(|(from, _)| from.0 == *pile))
        {
            for coins in coins {
                commands.entity(coins).try_despawn();
            }
            commands.entity(item).try_remove::<Becomes>();
        } else if coins
            .filter_map(|body| of(body)?.1)
            .any(AnimationPlayer::all_finished)
        {
            commands
                .entity(item)
                .try_insert(UnloadedResource(pile.clone()));
        }
    }
}

pub fn plugin(app: &mut App) {
    app.add_systems(Update, (fall, lie).chain().run_if(in_playable_world));
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_coins_go_when_the_pile_is_there() {
        let mut app = App::new();
        app.add_plugins((MinimalPlugins, AssetPlugin::default()))
            .init_asset::<SroResource>()
            .add_systems(Update, lie);
        let model = |app: &App| {
            app.world()
                .resource::<Assets<SroResource>>()
                .reserve_handle()
        };
        let (coins, pile) = (model(&app), model(&app));
        let world = app.world_mut();
        let item = world.spawn(Becomes(pile.clone())).id();

        let node = AnimationNodeIndex::new(1);
        let mut falling = AnimationPlayer::default();
        falling.play(node);
        let made_from = SpawnedFromResource(coins);
        let coins = world.spawn((made_from, falling, ChildOf(item))).id();
        app.update();
        let next = |app: &App| {
            let next = app.world().entity(item).get::<UnloadedResource>();
            next.map(|model| model.0.clone())
        };
        assert_eq!(next(&app), None, "they are in the air");

        app.world_mut()
            .entity_mut(coins)
            .insert(AnimationPlayer::default());
        app.update();
        assert_eq!(next(&app), Some(pile.clone()));
        assert!(
            app.world().get_entity(coins).is_ok(),
            "nothing else is there"
        );

        let world = app.world_mut();
        world.entity_mut(item).remove::<UnloadedResource>();
        world.spawn((SpawnedFromResource(pile), ChildOf(item)));
        app.update();
        assert!(app.world().get_entity(coins).is_err());
        assert!(!app.world().entity(item).contains::<Becomes>());
    }
}
