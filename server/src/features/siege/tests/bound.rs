//! What the war for Jangan leaves as it is: the guilds that have a part in it, and their unions.

use packets::agent::guild::{
    GuildDisbandAck, GuildDisbandRequest, GuildInviteAck, GuildKickAck, GuildKickRequest,
    GuildLeaveAck, GuildLeaveRequest,
};
use packets::agent::guild_leadership::{GuildMasterTransferAck, GuildMasterTransferRequest};
use packets::agent::guild_union::{
    UnionExpelAck, UnionExpelRequest, UnionInviteAck, UnionInviteRequest, UnionLeaveAck,
    UnionLeaveRequest,
};
use packets::agent::ingame::GuildInviteRequest;

use super::applications::{allies, crowd, joins, rises};
use super::*;
use crate::features::siege::kin;
use crate::features::siege::war::{begin, end};

#[test]
fn a_guild_keeps_its_members_and_its_master_until_the_war_is_over() {
    let (mut world, cast) = crowd();
    let [(hero, hero_uid), (kiro, kiro_uid), (_, zoe_uid)] = [cast[0], cast[1], cast[2]];
    founds(&mut world, hero, "Reds");
    joins(&mut world, hero, (kiro, kiro_uid));
    give(&mut world, 1, hero_uid);
    assert!(begin(&mut world, 60));
    drop_frames(&mut world, &cast);

    send(&mut world, hero, GuildInviteRequest { unique_id: zoe_uid });
    let member_name = "Kiro".to_owned();
    send(&mut world, hero, GuildKickRequest { member_name });
    let npc_unique_id = npc(&world, GENERAL);
    let transfer = GuildMasterTransferRequest {
        npc_unique_id,
        member_id: 2,
    };
    send(&mut world, hero, transfer);
    let refused = [
        Packet::GuildInviteAck(GuildInviteAck::of(Err(0x4C71))),
        Packet::GuildKickAck(GuildKickAck::of(Err(0x4C73))),
        Packet::GuildMasterTransferAck(GuildMasterTransferAck::of(Err(0x4C5D))),
    ];
    assert_eq!(frames(&mut world, hero), refused.map(wire));

    send(&mut world, kiro, GuildLeaveRequest { npc_unique_id });
    let refused = Packet::GuildLeaveAck(GuildLeaveAck::of(Err(0x4C72)));
    assert_eq!(frames(&mut world, kiro), [wire(refused)]);

    assert!(end(&mut world));
    send(&mut world, kiro, GuildLeaveRequest { npc_unique_id });
    assert_eq!(world.guild_of(kiro_uid), None);
}

/// In peace too, and whether or not an NPC stands near.
#[test]
fn who_holds_a_fortress_or_has_applied_for_one_does_not_disband_its_guild() {
    let (mut world, cast) = crowd();
    let [(hero, hero_uid), (kiro, kiro_uid)] = [cast[0], cast[1]];
    founds(&mut world, hero, "Reds");
    founds(&mut world, kiro, "Blues");
    give(&mut world, 1, hero_uid);
    assert!(apply(&mut world, 1, kiro_uid));
    drop_frames(&mut world, &cast);
    for (session, code) in [(hero, 0x4C70), (kiro, 0x4C74)] {
        let request = GuildDisbandRequest { npc_unique_id: 0 };
        send(&mut world, session, request);
        let refused = Packet::GuildDisbandAck(GuildDisbandAck::of(Err(code)));
        assert_eq!(frames(&mut world, session), [wire(refused)]);
    }
}

/// Hero's guild leads the union without a part in the war. Kiro's holds the fortress, and Zoe's,
/// which is not in the union, has applied for it.
#[test]
fn a_guild_with_a_part_in_the_war_neither_comes_into_a_union_nor_goes_out_of_it() {
    let (mut world, cast) = crowd();
    let [hero, kiro, zoe, nemo, ada] = [cast[0], cast[1], cast[2], cast[3], cast[4]];
    for (who, name) in [(hero, "Reds"), (kiro, "Blues"), (nemo, "Whites")] {
        founds(&mut world, who.0, name);
        rises(&mut world, who);
    }
    founds(&mut world, zoe.0, "Greens");
    allies(&mut world, hero.0, kiro);
    allies(&mut world, hero.0, nemo);
    give(&mut world, 1, kiro.1);
    assert!(apply(&mut world, 1, zoe.1));
    assert!(begin(&mut world, 60));
    drop_frames(&mut world, &cast);

    let (blues, whites) = (2, 3);
    for (session, target_unique_id, guild_id) in [(hero.0, zoe.1, blues), (kiro.0, ada.1, whites)] {
        send(&mut world, session, UnionInviteRequest { target_unique_id });
        send(&mut world, session, UnionExpelRequest { guild_id });
        let refused = [
            Packet::UnionInviteAck(UnionInviteAck::of(Err(0x4C75))),
            Packet::UnionExpelAck(UnionExpelAck::of(Err(0x4C77))),
        ];
        assert_eq!(frames(&mut world, session), refused.map(wire));
    }
    send(&mut world, kiro.0, UnionLeaveRequest);
    let refused = Packet::UnionLeaveAck(UnionLeaveAck::of(Err(0x4C76)));
    assert_eq!(frames(&mut world, kiro.0), [wire(refused)]);

    send(&mut world, nemo.0, UnionLeaveRequest);
    assert!(kin(&world, 1, blues) && !kin(&world, 1, whites));
}
