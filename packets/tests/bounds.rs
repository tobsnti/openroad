//! Every list of a derived packet states how many entries it may have, and a
//! request with more is refused before a handler sees it.
//!
//! The expected error text of the first test is part of it. When a newer
//! compiler words it differently, `TRYBUILD=overwrite cargo test -p packets
//! --test bounds` writes the new one; read it before committing.

use packets::agent::alchemy::ALCHEMY_MAX_SLOTS;
use packets::agent::guild::GUILD_MAX_MEMBERS;
use packets::judge::decode_exact;
use packets::{Packet, PacketError};
use sro_macro::SerializationError;

#[test]
fn a_list_that_states_no_bound_does_not_compile() {
    trybuild::TestCases::new().compile_fail("tests/ui/unbounded_list.rs");
}

/// Every request with a list: what stands before the count, the bound, an entry
/// and what stands behind the last.
#[test]
fn one_entry_above_the_bound_is_refused() {
    type Request<'a> = (u16, &'a [u8], usize, &'a [u8], &'a [u8]);
    let requests: [Request; 6] = [
        (0x7104, &[], GUILD_MAX_MEMBERS, &[13; 8], &[]),
        (0x7150, &[2, 3], ALCHEMY_MAX_SLOTS, &[13], &[]),
        (0x7151, &[2, 4], ALCHEMY_MAX_SLOTS, &[13], &[]),
        (0x7155, &[2, 1], ALCHEMY_MAX_SLOTS, &[13], &[]),
        (0x7157, &[], ALCHEMY_MAX_SLOTS, &[13], &[]),
        (0x730C, &[1], GUILD_MAX_MEMBERS, &[1, 0, b'a'], &[0, 0]),
    ];
    for (opcode, before, max, entry, after) in requests {
        let body =
            |count: usize| [before, &[count as u8][..], &entry.repeat(count), after].concat();
        assert!(
            decode_exact(opcode, &body(max)).is_ok(),
            "{opcode:#06X} takes {max}"
        );
        let refused = Packet::deserialize(opcode, body(max + 1).into()).err();
        assert!(
            matches!(
                refused,
                Some(PacketError::SerializationError(
                    SerializationError::TooManyEntries { max: stated, .. }
                )) if stated == max
            ),
            "{opcode:#06X} refuses {}: {refused:?}",
            max + 1
        );
    }
}
