//! The rights of the members, and another master.

use packets::agent::guild::{GuildPermissionChange, GuildPermissionUpdateRequest};
use packets::agent::guild_leadership::GuildMasterTransferRequest;

use super::*;

/// 0x7104 from `session`: the members with these ids have these rights.
fn set_rights(world: &mut World, session: SessionId, rights: &[(u32, u32)]) {
    let change = |&(member_id, permissions): &(u32, u32)| GuildPermissionChange {
        member_id,
        permissions,
    };
    let changes = rights.iter().map(change).collect();
    send(world, session, GuildPermissionUpdateRequest { changes });
}

/// 0x7103 from `session`: the member `id` is the master, with `npc` near.
pub(super) fn hand_over(world: &mut World, session: SessionId, npc: u32, id: u32) {
    let request = GuildMasterTransferRequest {
        npc_unique_id: npc,
        member_id: id,
    };
    send(world, session, request);
}

/// Kiro may ask others in from now on. The master is sent the change as it was
/// captured for one member. The stranger in the list is left out.
#[test]
fn the_master_gives_a_member_a_right() {
    let (mut world, [(hero, _), (kiro, _), (rin, rin_uid)], _) = two();
    set_rights(&mut world, hero, &[(2, 1), (99, 1)]);
    let to_all = (0x38F5, vec![20, 1, 2, 0, 0, 0, 1, 0, 0, 0]);
    let to_master = (0x38F5, vec![22, 1, 0x10, 2, 0, 0, 0, 1, 0, 0, 0]);
    let to_hero = [to_master, to_all.clone(), (0xB104, vec![1])];
    assert_eq!(told(&mut world, hero), to_hero);
    let to_kiro = [change(2, 0x10, &[1, 0, 0, 0]), to_all];
    assert_eq!(told(&mut world, kiro), to_kiro);
    invite(&mut world, kiro, rin_uid);
    assert_eq!(told(&mut world, rin).len(), 1);
}

/// Hero has the union's chat already, so eleven more may have it.
#[test]
fn who_cannot_set_rights_is_told_why() {
    let (mut world, [(hero, _), (kiro, _), (rin, _)], _) = two();
    for (session, code) in [(kiro, 0x4C1E), (rin, 0x4C0D)] {
        set_rights(&mut world, session, &[(2, 31)]);
        assert_eq!(told(&mut world, session), [(0xB104, refusal(code))]);
    }
    fill(&mut world);
    let twelve: Vec<(u32, u32)> = (101..=112).map(|id| (id, 4)).collect();
    set_rights(&mut world, hero, &twelve);
    assert_eq!(told(&mut world, hero), [(0xB104, refusal(0x4C4B))]);
    set_rights(&mut world, hero, &twelve[..11]);
    assert_eq!(told(&mut world, hero).pop(), Some((0xB104, vec![1])));
}

/// Hero hears that Kiro is the master and it is not, and has no rights left;
/// Kiro also hears what the others may do.
#[test]
fn another_member_is_made_the_master() {
    let (mut world, [(hero, _), (kiro, _), _], npc) = two();
    hand_over(&mut world, hero, npc, 2);
    let mut roles = vec![22, 2, 0x54];
    roles.extend([2, 0, 0, 0, 0, 0xFF, 0xFF, 0xFF, 0xFF, 1]);
    roles.extend([1, 0, 0, 0, 10, 0, 0, 0, 0, 0]);
    let roles = (0x38F5, roles);
    let to_hero = [roles.clone(), (0xB103, vec![1])];
    assert_eq!(told(&mut world, hero), to_hero);
    let others = (0x38F5, vec![22, 1, 0x10, 1, 0, 0, 0, 0, 0, 0, 0]);
    assert_eq!(told(&mut world, kiro), [roles, others]);

    set_rights(&mut world, hero, &[(1, 31)]);
    assert_eq!(told(&mut world, hero), [(0xB104, refusal(0x4C1E))]);
    expel(&mut world, kiro, "Hero");
    assert_eq!(told(&mut world, kiro).pop(), Some((0xB0F4, vec![1])));
}

/// There is no such NPC, Hero is the master already, Rin is no member; Kiro is
/// not the master, and Rin has no guild.
#[test]
fn who_cannot_hand_over_is_told_why() {
    let (mut world, [(hero, _), (kiro, _), (rin, _)], npc) = two();
    let tries = [
        (hero, 4711, 2, 3),
        (hero, npc, 1, 3),
        (hero, npc, 3, 0x4C1D),
        (kiro, npc, 1, 0x4C1E),
        (rin, npc, 2, 0x4C0D),
    ];
    for (session, npc, id, code) in tries {
        hand_over(&mut world, session, npc, id);
        assert_eq!(told(&mut world, session), [(0xB103, refusal(code))]);
    }
}
