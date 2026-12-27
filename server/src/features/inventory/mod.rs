//! What a character does with its inventory: it uses what lies there (0x704C)
//! and moves it, puts it on and takes it off (0x7034 op 0).

pub(crate) mod api;
mod deal;
mod giving;
mod gold;
mod hammer;
mod moving;
mod operation;
mod storing;
#[cfg(test)]
mod tests;
mod use_item;
mod wearing;

use crate::registrar::Registrar;

pub(crate) fn register(r: &mut Registrar) {
    hammer::register(r);
    moving::register(r);
    use_item::register(r);
}
