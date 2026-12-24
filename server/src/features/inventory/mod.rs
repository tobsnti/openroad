//! What a character does with its inventory: it uses what lies there (0x704C)
//! and moves it (0x7034 op 0).

pub(crate) mod api;
mod moving;
mod operation;
#[cfg(test)]
mod tests;
mod use_item;

use crate::registrar::Registrar;

pub(crate) fn register(r: &mut Registrar) {
    moving::register(r);
    use_item::register(r);
}
