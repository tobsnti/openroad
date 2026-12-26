//! What a game master is told of the others, and how it ends a connection
//! [F OpenVSRO, e404152d5].

use packets::agent::ingame::GmReport;

use super::{named, Done, Outcome};
use crate::values;
use crate::world::{Phase, World};

/// 0x01: where the character `name` is. The original names the region; this
/// server has no names for them and gives its number.
pub(super) fn find(world: &World, name: &str) -> Outcome {
    let c = &named(world, name)?.1.character;
    let at = c.position;
    let line = format!(
        "{}: region {}, {:.2} {:.2} {:.2}",
        c.name, at.region, at.x, at.y, at.z
    );
    Ok(says(GmReport::Line(line)))
}

/// 0x04: how many there are. The items on the ground are counted too, for
/// which the original always says 0.
pub(super) fn count(world: &World) -> Done {
    says(GmReport::Counts {
        characters: world.players().count() as u32,
        others: (world.monsters().count() + world.npcs().count()) as u32,
        items: world.ground_items().count() as u32,
    })
}

/// 0x05: the values of the character `name`.
pub(super) fn values(world: &World, name: &str) -> Outcome {
    let (uid, player) = named(world, name)?;
    let c = &player.character;
    let (max_hp, max_mp) = values::maxima(c, &world.boosts(uid));
    let line = format!(
        "{}: level {}, STR {}, INT {}, HP {}/{max_hp}, MP {}/{max_mp}",
        c.name, c.level, c.strength, c.intellect, c.hp, c.mp
    );
    Ok(says(GmReport::Line(line)))
}

/// 0x0D: the connection of the character `name` ends. Its account may come
/// back at once.
pub(super) fn cut_off(world: &mut World, name: &str) -> Outcome {
    let session = named(world, name)?.1.session;
    world.enter(session, Phase::Closed);
    Ok(Done::default())
}

fn says(report: GmReport) -> Done {
    Done {
        report,
        ..Done::default()
    }
}
