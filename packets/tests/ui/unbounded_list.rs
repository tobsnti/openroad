//! A list of a derived packet states how many entries it may have, or why it
//! states none. The first struct does and must stay out of the expected errors.

use sro_macro::{ByteSize, Deserialize, SerializationError, Serialize};
use sro_macro_derive::*;

#[derive(Serialize, Deserialize, ByteSize)]
struct Stated {
    #[sro_packet(max = 8)]
    members: Vec<u8>,
    #[sro_packet(max = none, reason = "s2c: only the server builds it")]
    notices: Vec<u8>,
}

#[derive(Serialize, Deserialize, ByteSize)]
struct Silent {
    members: Vec<u8>,
}

#[derive(Serialize, Deserialize, ByteSize)]
struct WithoutReason {
    #[sro_packet(max = none)]
    members: Vec<u8>,
}

fn main() {}
