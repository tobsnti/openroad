//! The client's core: the extension points features hang into, so that no
//! feature needs to know another (KONZEPT/06 §6.4.6).

pub mod animation;
pub mod chat;
pub mod context;
pub mod hands;
pub mod keys;
pub mod window_glue;
