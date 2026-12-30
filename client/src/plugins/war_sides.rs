//! On whose side of a fortress war the characters are, and the dress that shows it.
//!
//! Idea: while the war is on and the player is in a fortress, each character there has a
//! [`WarSide`], from its guild, the union of the player and the list of who defends the fortress
//! (0x385F). [`Foes`](super::foes::Foes) and the names over the heads read it. All wear one dress
//! then, over whatever they have on, in the colour of their side
//! [F OpenVSRO, e404152d5: CCharacterDependentData::GetGuildRelationshipCode, CICUser].

use bevy::prelude::*;

use crate::commands::outfit::Worn;
use crate::commands::SkeletonBinding;
use crate::plugins::capes::CapeCut;
use crate::plugins::dynamic_resource_loader::PendingItemAttachment;
use crate::plugins::hud::inventory::model::{body_wrapper, remove_attached_item};
use crate::plugins::net::guild::{GuildNumber, GuildRoster};
use crate::plugins::net::siege::FortressWar;
use crate::plugins::player::Player;
use crate::plugins::player_place::PlayerPlace;
use crate::plugins::textdata::Tables;
use crate::scenes::SceneState;

/// What a character is to the player in the war for the fortress that both are in.
#[derive(Component, Clone, Copy, Debug, PartialEq, Eq)]
pub enum WarSide {
    /// It or the player has no guild.
    None,
    Friend,
    /// Another guild that attacks the fortress, as that of the player does.
    Rival,
    Enemy,
}

impl WarSide {
    /// `own` are the guild of the player and those of its union.
    fn of(guild: Option<u32>, own: &[u32], war: &FortressWar) -> Self {
        let (Some(guild), Some(first)) = (guild, own.first()) else {
            return Self::None;
        };
        match (war.is_defended_by(*first), war.is_defended_by(guild)) {
            (true, true) => Self::Friend,
            (false, false) if own.contains(&guild) => Self::Friend,
            (false, false) => Self::Rival,
            _ => Self::Enemy,
        }
    }

    /// The dress by its material set: green for a friend, blue for a rival and red for an enemy.
    /// Until the player knows who defends the fortress, all are green.
    fn dress(self, war: &FortressWar) -> u32 {
        match self {
            Self::Rival if war.is_defended() => 4,
            Self::Enemy => 3,
            _ => 0,
        }
    }
}

type Fighter<'a> = (
    Entity,
    Has<Player>,
    Option<&'a GuildNumber>,
    Option<&'a WarSide>,
);

fn take_sides(
    characters: Query<Fighter, With<CapeCut>>,
    (war, roster): (Res<FortressWar>, Res<GuildRoster>),
    place: PlayerPlace,
    mut commands: Commands,
) {
    let is_there = war.on && place.fortress().is_some();
    let own: Vec<u32> = match &roster.data {
        Some(own) if is_there => {
            let allies = roster.allies().into_iter().map(|ally| ally.guild_id);
            std::iter::once(own.guild_id).chain(allies).collect()
        }
        _ => Vec::new(),
    };
    for (who, is_player, guild, side) in &characters {
        let now = is_there.then(|| {
            let guild = guild.map(|guild| guild.0);
            let guild = guild.or(own.first().copied().filter(|_| is_player));
            WarSide::of(guild, &own, &war)
        });
        match now {
            _ if now.as_ref() == side => {}
            Some(now) => {
                commands.entity(who).try_insert(now);
            }
            None => {
                commands.entity(who).try_remove::<WarSide>();
            }
        }
    }
}

/// The material set of the dress that a character wears for its side.
#[derive(Component)]
struct ShownDress(u32);

type Dressed<'a> = (
    Entity,
    &'a CapeCut,
    Option<&'a WarSide>,
    Option<&'a ShownDress>,
);

fn show_dresses(
    characters: Query<Dressed>,
    children: Query<&Children>,
    bodies: Query<(), With<SkeletonBinding>>,
    pending: Query<(Entity, &PendingItemAttachment, &ChildOf)>,
    (tables, war): (Res<Tables>, Res<FortressWar>),
    asset_server: Res<AssetServer>,
    mut commands: Commands,
) {
    for (who, cut, side, shown) in &characters {
        let dress = side.map(|side| side.dress(&war));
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
            let path = if cut.is_for_a_man() { man } else { woman };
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
                Name::from("dress of a side"),
                PendingItemAttachment(model),
                Worn::Side(dress),
                ChildOf(who),
            ));
        }
    }
}

pub struct WarSidesPlugin;

impl Plugin for WarSidesPlugin {
    fn build(&self, app: &mut App) {
        let sides = (take_sides, show_dresses).chain();
        app.add_systems(Update, sides.run_if(in_state(SceneState::GameWorld)));
    }
}
