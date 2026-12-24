//! What a character does with its inventory: it uses what lies there (0x704C).

mod use_item;

use crate::registrar::Registrar;

pub(crate) fn register(r: &mut Registrar) {
    use_item::register(r);
}
