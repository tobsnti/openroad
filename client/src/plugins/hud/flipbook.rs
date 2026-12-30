//! The resinfo grammar's sprite-sheet animation lives in [`sro_ui::flipbook`].
//! The windows here that draw a sheet themselves (the low-vitals warnings, the
//! slot and alchemy glows, the inventory's icon effect) describe it with its
//! [`Flipbook`].

pub use sro_ui::flipbook::Flipbook;
