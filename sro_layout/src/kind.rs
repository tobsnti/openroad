//! The building block of each control class (KONZEPT/06 §6.2.2 "Widget-Satz").
//!
//! Idea: ONE table from class name to building block, here and not in
//! `sro_ui`, so that tools read the mapping the renderer uses. Each widget
//! group of PLAN M3.2d brings its rows; a class without a row is drawn as
//! image and text, as before. `.2dt` classes (`CNIF…`) come with spike P9
//! (§6.3.5).

/// A building block of the renderer.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    /// A push button.
    Button,
    /// A window's close button: a button, until the window service (M3.2f)
    /// closes the window with it.
    Close,
    /// The button of a drop-down list: a button, until the list comes.
    DropDown,
    /// A box with an off and an on image.
    Check,
    /// A group of radio options. The data has one block for the whole group
    /// and none per option, so the options are state, not layout.
    Radio,
}

/// Class name -> building block.
pub const CLASS_KIND: &[(&str, Kind)] = &[
    ("CIFButton", Kind::Button),
    ("CIFCloseButton", Kind::Close),
    ("CIFDropDownButton", Kind::DropDown),
    ("CIFCheckBox", Kind::Check),
    ("CIFRadioButton", Kind::Radio),
];

/// The building block of `class`, if a widget group has given it one.
pub fn kind_of(class: &str) -> Option<Kind> {
    CLASS_KIND
        .iter()
        .find(|(name, _)| *name == class)
        .map(|&(_, kind)| kind)
}
