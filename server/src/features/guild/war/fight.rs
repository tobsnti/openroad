//! What the members of two guilds at war do to each other. Outside of the towns they may
//! attack one another, whatever their levels, and who kills one of the others brings its
//! guild points [F OpenVSRO, e404152d5].

use packets::agent::guild::GuildUpdate;
use packets::agent::guild_war::{GuildWarKill, GUILD_WAR_GOALS};
use packets::agent::ingame::CharacterDied;

use super::{are_enemies, between, end, is_at_war};
use crate::features::guild::roster::{guild_mut, guild_of, player, tell, Guilds};
use crate::outfit::in_suit;
use crate::registrar::{Death, Registrar};
use crate::sight;
use crate::world::World;

pub(super) fn register(r: &mut Registrar) {
    r.foes(CharacterDied::GUILD_WAR, foes);
    r.on_death(killed);
}

/// Whether the guilds of the characters `a` and `b` are at war with each other. The members of
/// one that is at war share that as well.
fn foes(world: &World, a: u32, b: u32) -> Option<bool> {
    let of = &world.state::<Guilds>().of;
    let guild = |uid| of.get(&world.player(uid)?.character.id).copied();
    let (a, b) = (guild(a)?, guild(b)?);
    let is_shared = if a == b {
        is_at_war(world, a)
    } else {
        are_enemies(world, a, b)
    };
    is_shared.then_some(a != b)
}

/// Who killed a character of a guild at war with its own brings that points. In the original
/// a killed companion counts as its owner, with its own level.
fn killed(world: &mut World, death: Death) {
    let Death { uid, by, .. } = death;
    if death.cause != CharacterDied::GUILD_WAR {
        return;
    }
    let sides = guild_of(world, by).zip(guild_of(world, uid));
    let Some((winner, loser)) = sides else {
        return;
    };
    let Some(war_id) = between(world, winner.0, loser.0) else {
        return;
    };
    let points = worth(death.level, player(world, by).character.level);
    let (killer, victim) = (names(world, by), names(world, uid));

    let member = &mut guild_mut(world, winner.0).members[winner.1];
    member.contribution = member.contribution.saturating_add(points);
    member.war_kills += 1;
    let killer_id = member.member_id;
    let member = &mut guild_mut(world, loser.0).members[loser.1];
    member.war_deaths += 1;
    let victim_id = member.member_id;
    let mut hears = |number, side, member_id, (name, alias)| {
        let kill = GuildWarKill {
            side,
            war_id,
            points,
            member_id,
            name,
            alias,
        };
        tell(world, number, GuildUpdate::WarKill { kill });
    };
    hears(winner.0, GuildWarKill::KILLED, killer_id, victim);
    hears(loser.0, GuildWarKill::DIED, victim_id, killer);
    score(world, war_id, winner.0, points);
}

/// The guild `number` has `points` more in the war, and wins it if they are enough.
fn score(world: &mut World, war_id: u32, number: u32, points: u32) {
    let war = world.state_mut::<Guilds>().wars.get_mut(war_id);
    let war = war.expect("the guilds are at war");
    let side = usize::from(war.guilds[0] != number);
    let sum = &mut war.points[side];
    *sum = sum.saturating_add(points);
    let goal = GUILD_WAR_GOALS[usize::from(war.goal)];
    if goal > 0 && *sum >= goal {
        end::over(world, war_id, number);
    }
}

/// The points for a character of `level` that one of the level `killer` kills.
fn worth(level: u8, killer: u8) -> u32 {
    match i32::from(level) - i32::from(killer) {
        ..=-6 => 1,
        above @ -5..=10 => (100 + 15 * above).unsigned_abs(),
        11.. => 251,
    }
}

/// The name and the alias that the other guild is told of the character `uid`: the alias
/// alone while it wears the suit of its job.
fn names(world: &World, uid: u32) -> (String, Option<String>) {
    let player = player(world, uid);
    if in_suit(&player.character) {
        return (String::new(), sight::character(world, uid, player).name);
    }
    (player.character.name.clone(), None)
}

#[cfg(test)]
mod tests {
    use super::worth;

    #[test]
    fn a_stronger_enemy_is_worth_more() {
        let of = |levels: [u8; 2]| worth(levels[0], levels[1]);
        let points = [[20, 26], [20, 25], [20, 20], [30, 20], [31, 20]].map(of);
        assert_eq!(points, [1, 25, 100, 250, 251]);
    }
}
