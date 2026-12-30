//! The resinfo grammar's sprite-sheet animation lives in [`sro_ui::flipbook`].
//! The windows here that draw a sheet themselves read it from a layout file of
//! ours as a [`Sheet`], or still describe it in code with a [`Flipbook`].

pub use sro_ui::flipbook::{Flipbook, Sheet};
