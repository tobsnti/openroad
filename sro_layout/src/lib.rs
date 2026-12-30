//! The game's UI layout files, read without Bevy (KONZEPT/06 §6.1).
//! The client wraps a parsed file in its own Bevy asset type, e.g.
//! `InterfaceTextAsset` in `client/src/assets/resinfo/interface_text/loader.rs`.
//! Our own data next to it: `assets/ui/class_layouts.tsv` ([`register`]).

#[cfg(test)]
mod corpus;
pub mod kind;
pub mod places;
pub mod preprocess;
pub mod register;
pub mod resinfo;
pub mod tree;
pub mod twodt;

pub use tree::{
    read_2dt, read_resinfo, Art, CtlKey, IRect, LayoutDoc, LayoutError, LayoutNode, LayoutWindow,
    Source,
};
