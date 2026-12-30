//! The tax of a fortress on the NPCs of its towns.
//!
//! Idea: an NPC says the rate with its offers (0xB045), and what the player pays follows from it
//! and from who holds the fortress. The guild that holds it and its union pay no tax, but have the
//! discount of a negative rate like everybody else [F OpenVSRO, e404152d5]. The server works out
//! every price for itself. This is for what the player reads of it.

use bevy::ecs::system::SystemParam;
use bevy::prelude::*;

use crate::assets::textdata::siegeplaces::FortressPlaces;
use crate::plugins::hud::region_banner::overworld_region_id;
use crate::plugins::hud::siege::fortress_name;
use crate::plugins::hud::system_message::model::format_template;
use crate::plugins::net::guild::GuildRoster;
use crate::plugins::net::siege::FortressHolders;
use crate::plugins::player::Player;
use crate::plugins::textdata::Tables;
use crate::plugins::world_origin::WorldOrigin;

pub const SHOP_TAX: (&str, &str) = (
    "SN_FORTRESS_SHOP_TAX",
    "The current tax rate of %s is %d%%.",
);
/// The line of the manager of a fortress that asks for its taxes.
pub const MANAGEMENT: (&str, &str) = ("SN_FORTRESS_MANAGER_TAX", "Tax management");

/// The fortress of the NPC that was selected last, and its rate from -20 to 20 percent. `None`
/// after an NPC that pays no fortress.
#[derive(Resource, Default, Clone, Copy, Debug, PartialEq)]
pub struct NpcTax(pub Option<(u32, i16)>);

/// What the NPC of the dialog adds to its prices.
#[derive(SystemParam)]
pub struct TownTax<'w> {
    said: Res<'w, NpcTax>,
    holders: Res<'w, FortressHolders>,
    roster: Res<'w, GuildRoster>,
}

impl TownTax<'_> {
    /// The rate for the player, in percent of a price.
    pub fn percent(&self) -> i16 {
        percent(&self.said, &self.holders, &self.roster)
    }

    /// What a shop says above its offers: the rate of its fortress, whoever asks.
    pub fn note(&self, tables: &Tables) -> Option<String> {
        let (fortress, percent) = self.said.0?;
        let (key, fallback) = SHOP_TAX;
        let sentence = tables.ui_strings.get_or(key, fallback);
        let name = fortress_name(tables, fortress)?;
        Some(format_template(sentence, &[name, &percent.to_string()]))
    }

    /// Whether the NPC has just said it.
    pub fn is_changed(&self) -> bool {
        self.said.is_changed()
    }
}

/// Where the player is. The manager of a fortress speaks for the one that it stands in, as its own
/// row names none [F OpenVSRO, e404152d5].
#[derive(SystemParam)]
pub struct PlayerPlace<'w, 's> {
    origin: Res<'w, WorldOrigin>,
    player: Query<'w, 's, &'static Transform, With<Player>>,
}

impl PlayerPlace<'_, '_> {
    pub fn fortress(&self, places: &FortressPlaces) -> Option<u32> {
        let at = self.origin.to_sro(self.player.single().ok()?.translation);
        places.fortress_at(overworld_region_id(-at.x, at.z)?)
    }
}

fn percent(said: &NpcTax, holders: &FortressHolders, roster: &GuildRoster) -> i16 {
    match said.0 {
        Some((fortress, percent)) if percent > 0 && holders.is_held_by_kin(fortress, roster) => 0,
        Some((_, percent)) => percent,
        None => 0,
    }
}

/// A price with so many percent on top, or off for a negative rate. What the tax has of a piece of
/// gold is dropped [F OpenVSRO, e404152d5].
pub fn with_tax(price: u64, percent: i16) -> u64 {
    let price = i128::from(price);
    (price + price * i128::from(percent) / 100) as u64
}

#[cfg(test)]
pub mod test {
    use bevy::ecs::system::RunSystemOnce;

    use super::*;
    use crate::plugins::hud::community::guild::test::record;
    use crate::plugins::hud::siege::test::jangan;

    /// Lets the NPC of the dialog say this rate of a fortress that others hold.
    pub fn say_rate(world: &mut World, percent: i16) {
        world.insert_resource(NpcTax(Some((1, percent))));
        world.init_resource::<FortressHolders>();
        world.init_resource::<GuildRoster>();
    }

    #[test]
    fn a_tax_goes_on_a_price_in_whole_gold() {
        assert_eq!(with_tax(1_000, 10), 1_100);
        assert_eq!(with_tax(1_000, -20), 800);
        assert_eq!([with_tax(9, 10), with_tax(9, -10)], [9, 9]);
        assert_eq!(with_tax(19, 10), 20);
    }

    /// The shop says the rate of its fortress, and one of no fortress says nothing.
    #[test]
    fn a_shop_names_its_fortress_and_the_rate() {
        let mut world = World::new();
        say_rate(&mut world, 0);
        let mut note = |said| {
            world.insert_resource(NpcTax(said));
            let note = world.run_system_once(|tax: TownTax| tax.note(&jangan()));
            note.expect("it runs")
        };
        let said = "The current tax rate of Jangan Fortress is -5%.";
        assert_eq!(note(Some((1, -5))).as_deref(), Some(said));
        assert_eq!(note(None), None);
    }

    /// Who holds the fortress pays no tax, and has the discount like everybody else.
    #[test]
    fn the_holder_pays_no_tax() {
        let guild = record();
        let own = FortressHolders::with(1, &guild.name, "Master");
        let other = FortressHolders::with(1, "Others", "Master");
        let roster = GuildRoster {
            data: Some(guild),
            ..default()
        };
        let paid = |rate, holders| percent(&NpcTax(Some((1, rate))), holders, &roster);
        assert_eq!([paid(10, &own), paid(10, &other)], [0, 10]);
        assert_eq!([paid(-10, &own), paid(-10, &other)], [-10, -10]);
        assert_eq!(percent(&NpcTax(None), &own, &roster), 0);
    }
}
