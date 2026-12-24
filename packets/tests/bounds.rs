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

/// Every request with a list: what stands before the count, the bound, and the
/// width of an entry.
#[test]
fn one_entry_above_the_bound_is_refused() {
    let requests: [(u16, &[u8], usize, usize); 5] = [
        (0x7104, &[], GUILD_MAX_MEMBERS, 8),
        (0x7150, &[2, 3], ALCHEMY_MAX_SLOTS, 1),
        (0x7151, &[2, 4], ALCHEMY_MAX_SLOTS, 1),
        (0x7155, &[2, 1], ALCHEMY_MAX_SLOTS, 1),
        (0x7157, &[], ALCHEMY_MAX_SLOTS, 1),
    ];
    for (opcode, before, max, width) in requests {
        let body =
            |count: usize| [before, &[count as u8][..], &vec![13; count * width][..]].concat();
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
