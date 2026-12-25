//! The resinfo asset, its typed block view and the font ladder live in
//! `sro_ui`; these paths stay for the client's callers.

pub mod layout;
pub use sro_layout::{preprocess, resinfo};
pub use sro_ui::loader;
pub use sro_ui::properties::{font_index_px, Properties};

pub use loader::InterfaceTextAsset;
pub use resinfo::{Element, InterfaceText, Section, Value};
