//! The decoder lives in `sro_textdata`, shared with the server and the tools;
//! the client's callers keep this path until the tables move there (M1.13).

pub use sro_textdata::decode::decode_textdata;
