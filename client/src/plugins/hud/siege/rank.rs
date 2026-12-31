//! The rank of the player in the war for a fortress, by how many it has killed [F OpenVSRO,
//! e404152d5]. The window of the player has an icon for it, drawn from its own file, with the
//! picture of the rank; the tooltip names it and counts the kills and the deaths of this war.

use bevy::prelude::*;
use sro_textdata::siegefortress::BattleRank;
use sro_ui::tooltip::{TipLine, TipText, Tooltip, TooltipSource};

use crate::plugins::hud::system_message::model::format_template;
use crate::plugins::net::siege::FortressWar;
use crate::plugins::textdata::Tables;

const KILLS: (&str, &str) = ("UIIT_STT_FORT_PK_NUM_01", "Current PK number: %d");
const DEATHS: (&str, &str) = (
    "UIIT_STT_FORT_PK_NUM_02",
    "Current number subject to PK: %d",
);

/// The icon of the rank in the window of the player.
#[derive(Component)]
pub(super) struct RankIcon;

/// The icon shows as long as the player has a rank.
pub(super) fn show_rank(
    war: Res<FortressWar>,
    tables: Res<Tables>,
    asset_server: Res<AssetServer>,
    mut icons: Query<(Entity, &mut Visibility, Option<&TooltipSource>), With<RankIcon>>,
    mut commands: Commands,
) {
    let rank = tables.battle_ranks.for_points(war.kills);
    for (icon, mut visibility, shown) in &mut icons {
        visibility.set_if_neq(match rank {
            Some(_) => Visibility::Inherited,
            None => Visibility::Hidden,
        });
        let Some(rank) = rank else {
            continue;
        };
        let tip = tooltip_of(rank, &war, &tables);
        if shown.map(|source| &source.0) != Some(&tip) {
            let picture = ImageNode::new(asset_server.load(rank.icon_path()));
            commands.entity(icon).insert((picture, TooltipSource(tip)));
        }
    }
}

fn tooltip_of(rank: &BattleRank, war: &FortressWar, tables: &Tables) -> Tooltip {
    let count = |(key, english): (&str, &str), count: u32| {
        let template = tables.ui_strings.get_plain_or(key, english);
        format_template(&template, &[&count.to_string()])
    };
    let title = title(rank, tables).unwrap_or_default().to_owned();
    let lines = [title, count(KILLS, war.kills), count(DEATHS, war.deaths)];
    let lines = lines.into_iter().map(|line| TipLine {
        text: TipText::Plain(line),
        color: None,
    });
    Tooltip {
        lines: lines.collect(),
    }
}

/// A rank is called like the skill whose buff it brings.
pub(super) fn title<'a>(rank: &BattleRank, tables: &'a Tables) -> Option<&'a str> {
    let skill = tables.skill_data.get(&(rank.skill_id as i32))?;
    tables.text_names.name(skill.name_key()?)
}

#[cfg(test)]
pub(super) mod test {
    use sro_textdata::names::TextdataNames;
    use sro_textdata::siegefortress::BattleRankTable;
    use sro_textdata::skilldata::SkillData;

    use super::*;
    use crate::assets::textdata::test_row;
    use crate::plugins::textdata::{ClientSkillData, ClientTextNames};

    /// Two kills bring the first rank, the Soldier.
    pub fn ranked() -> Tables {
        let ranks = "1\t1\tSOLDIER\t2\t5\tetc\\soldier.ddj\t";
        let mut skill = vec![String::from("0"); 119];
        skill[62] = "SN_SOLDIER".to_owned();
        let names = [("SN_SOLDIER".to_owned(), "Soldier".to_owned())];
        Tables {
            battle_ranks: BattleRankTable::parse(ranks).expect("a row of the ranks"),
            skill_data: ClientSkillData::from_data(SkillData([(5, test_row(skill))].into())),
            text_names: ClientTextNames::from_table(TextdataNames(names.into())),
            ..default()
        }
    }

    #[test]
    fn the_icon_shows_the_rank_with_its_counts() {
        let mut app = App::new();
        app.add_plugins((MinimalPlugins, AssetPlugin::default()))
            .init_asset::<Image>()
            .init_resource::<FortressWar>()
            .insert_resource(ranked())
            .add_systems(Update, show_rank);
        let icon = app.world_mut().spawn((RankIcon, Visibility::Hidden)).id();
        let mut seen = |kills, deaths| {
            let mut war = app.world_mut().resource_mut::<FortressWar>();
            (war.kills, war.deaths) = (kills, deaths);
            app.update();
            let icon = app.world().entity(icon);
            let tip = icon.get::<TooltipSource>().map(|tip| tip.0.lines.clone());
            (icon.get::<Visibility>().copied(), tip)
        };
        assert_eq!(seen(1, 0), (Some(Visibility::Hidden), None));
        let said = [
            "Soldier",
            "Current PK number: 3",
            "Current number subject to PK: 1",
        ];
        let said = said.map(|line| TipLine {
            text: TipText::Plain(line.to_owned()),
            color: None,
        });
        assert_eq!(
            seen(3, 1),
            (Some(Visibility::Inherited), Some(said.to_vec()))
        );
        assert_eq!(seen(0, 0).0, Some(Visibility::Hidden));
    }
}
