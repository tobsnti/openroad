//! The page of the guild's relations (`GDR_COMMUNITY_GUILD_RELATIONS`, id 11): its union, and
//! behind a second tab the guilds it is at war with.
//!
//! `ifguildrelations.txt` gives both halves one place. The tabs over it are 87 and 88 of
//! `guild_r.2dt`, which stand there as they do here.

use bevy::prelude::*;
use bevy::ui_widgets::{Activate, Button};

use crate::assets::resinfo::interface_text::InterfaceText;
use crate::plugins::hud::community::page::tip;
use crate::plugins::hud::community::ui::tab_art;
use crate::plugins::hud::layout::{section_with, spawn_controls};
use crate::plugins::hud::modal_dialog::plate_node;
use crate::plugins::textdata::ClientUiStrings;

pub(super) const PAGE_FILE: &str = "ifguildrelations.txt";
pub(super) const TILE: &str = "GDR_GUILD_RELATIONS_BG";

/// The half that is seen.
#[derive(Resource, Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum RelationsHalf {
    #[default]
    Union,
    Hostile,
}

/// The tabs: their art, how far they stand from the left edge, and their tooltip.
const TABS: [(RelationsHalf, &str, f32, (&str, &str)); 2] = [
    (
        RelationsHalf::Union,
        "gil_union_sub_tab",
        13.0,
        ("UIIT_STT_GUILD_RESPECT_ALLY", "Union"),
    ),
    (
        RelationsHalf::Hostile,
        "gil_hostility_sub_tab",
        91.0,
        ("UIIT_STT_GUILD_RESPECT_WAR", "Hostility"),
    ),
];

#[derive(Component)]
pub(super) struct RelationsTab(pub(super) RelationsHalf);

fn on_tab(press: On<Activate>, tabs: Query<&RelationsTab>, mut seen: ResMut<RelationsHalf>) {
    if let Ok(RelationsTab(half)) = tabs.get(press.entity) {
        *seen = *half;
    }
}

impl RelationsHalf {
    /// Its control in the page's tree.
    pub(super) fn place(self) -> &'static str {
        match self {
            Self::Union => "GDR_GUILD_RELATIONS_ALLIANCE",
            Self::Hostile => "GDR_GUILD_RELATIONS_HOSTILE",
        }
    }

    /// Empty the page, and draw its ground, its tabs and the control that this half goes
    /// into.
    pub(super) fn spawn_place(
        self,
        commands: &mut Commands,
        (asset_server, ui_strings, font): (&AssetServer, &ClientUiStrings, &TextFont),
        (page, tree): (Entity, &InterfaceText),
        s: f32,
    ) -> Option<Entity> {
        let parts = &section_with(tree, self.place())?.structs;
        commands.entity(page).despawn_related::<Children>();
        let draw = |commands: &mut Commands, name: &str| {
            let part = parts.iter().filter(|part| part.name == name);
            spawn_controls(commands, asset_server, ui_strings, font, part, page, s)
        };
        draw(commands, TILE);
        // before the half, whose frame covers their foot
        for (half, art, x, about) in TABS {
            let image = ImageNode {
                image: tab_art(asset_server, art, half == self),
                image_mode: NodeImageMode::Stretch,
                ..default()
            };
            let place = plate_node((x, 6.0, 76.0, 28.0));
            let about = tip(ui_strings, about);
            commands
                .spawn((
                    RelationsTab(half),
                    Button,
                    place,
                    image,
                    about,
                    ChildOf(page),
                ))
                .observe(on_tab);
        }
        let drawn = draw(commands, self.place());
        drawn.by_name.get(self.place()).copied()
    }
}
