//! The building block of each control class (KONZEPT/06 §6.2.2 "Widget-Satz").
//!
//! Idea: ONE table from class name to building block, here and not in
//! `sro_ui`, so that tools read the mapping the renderer uses. Each widget
//! group of PLAN M3.2d brings its rows; a class without a row is drawn as
//! image and text, as before. A `.2dt` class (`CNIF…`) has the row of its
//! resinfo class; what else a `.2dt` needs comes with spike P9 (§6.3.5).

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
    /// A bar that shows how full something is, by cropping its art.
    Gauge,
    /// A line of text the player types.
    Edit,
    /// A page between two arrows. Its parts come from a prototype file.
    Spin,
}

/// Class name -> building block.
pub const CLASS_KIND: &[(&str, Kind)] = &[
    ("CIFButton", Kind::Button),
    ("CIFCloseButton", Kind::Close),
    ("CIFDropDownButton", Kind::DropDown),
    ("CIFCheckBox", Kind::Check),
    ("CIFRadioButton", Kind::Radio),
    ("CIFGauge", Kind::Gauge),
    ("CIFEdit", Kind::Edit),
    ("CIFSpinButtonCtrl", Kind::Spin),
];

/// The building block of `class`, if a widget group has given it one. A
/// `.2dt` has the class of the later generation in its place, `CNIFButton`
/// for `CIFButton`: it takes the row of that class.
pub fn kind_of(class: &str) -> Option<Kind> {
    let resinfo = class.strip_prefix("CN").map(|rest| format!("C{rest}"));
    let class = resinfo.as_deref().unwrap_or(class);
    CLASS_KIND
        .iter()
        .find(|(name, _)| *name == class)
        .map(|&(_, kind)| kind)
}

#[cfg(test)]
mod test {
    use super::*;

    #[test]
    fn a_2dt_class_takes_the_row_of_its_resinfo_class() {
        assert_eq!(kind_of("CIFButton"), Some(Kind::Button));
        assert_eq!(kind_of("CNIFButton"), Some(Kind::Button));
        assert_eq!(kind_of("CNIFCheckBox"), Some(Kind::Check));
        assert_eq!(kind_of("CIFSpinButtonCtrl"), Some(Kind::Spin));
        assert_eq!(kind_of("CIFStatic"), None);
    }
}
