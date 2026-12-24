// SRO's session security state: the blowfish, CRC and sequence bytes of every
// frame, set up by the handshake (`handshake.rs`).
//
// PROVENANCE. The algorithm is described by several fan reimplementations
// (xBot's `SecurityAPI/Security.cs`, `SilkroadSecurityJS`), which are all ports
// of one upstream project — pushedx/jMerlin's `SilkroadSecurityApi` — and so
// count as a single source rather than independent confirmations
// (`docs/re/round2/evidence-lineage.md`). That upstream carries no licence, so
// this file is written from the *described behaviour* and from our own capture
// corpus; no code is copied from any of them. What forces the behaviour is wire
// compatibility with a real vSRO server, which is not negotiable.
use crate::blowfish::Blowfish;
use crate::crc::CRC;
use crate::sequence::Sequence;

#[derive(Clone)]
pub enum SilkroadSecurity {
    None,
    Initialized,
    Established,
}

#[derive(Clone)]
pub struct SilkroadSecurityState {
    pub state: SilkroadSecurity,
    pub context: SilkroadSecurityData,
}

impl SilkroadSecurityState {
    pub fn new() -> Self {
        Self {
            state: SilkroadSecurity::None,
            context: SilkroadSecurityData::new(),
        }
    }
}

#[derive(Clone)]
pub struct SilkroadSecurityData {
    pub blowfish: Option<Blowfish>,
    pub sequence: Sequence,
    // must be boxed because of stack-size issues on Windows
    pub crc: Box<CRC>,
}

impl SilkroadSecurityData {
    pub fn new() -> Self {
        Self {
            blowfish: None,
            crc: Box::new(CRC::unseeded()),
            sequence: Sequence::unseeded(),
        }
    }
}
