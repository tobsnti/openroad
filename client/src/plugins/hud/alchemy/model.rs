//! Alchemy box state: which page is in front, and the five item slots each
//! page holds.
//!
//! Idea: the vanilla alchemy box does not *move* items. A page slot holds a
//! reference to an inventory slot (`CommandID` 0 = the equipment, 1..4 = the
//! stones — `resinfo/ifalchemyenchant.txt`), and the inventory only changes
//! when the server acks a fuse. So placement is pure client state and needs no
//! wire support; only a fuse and its cancel do. A reference ends when its item
//! leaves the bag, not when a fuse does: the same equipment can be fused again
//! with what is left of its stones. The original empties the page instead.
//!
//! The shell hosts two pages at the same rect, so exactly one is visible at a
//! time and each keeps its own placements.

use bevy::prelude::*;

use packets::agent::alchemy::{
    Alchemy7155Request, AlchemyReinforceRequest, AlchemyStoneRequest, ALCHEMY_MIN_FUSE_SLOTS,
};

use crate::net::out::NetOut;
use crate::plugins::hud::chat::model::ChatState;
use crate::plugins::net::inventory::Inventory;
use crate::plugins::player::Player;
use crate::plugins::settings::keymap::KEY_ALCHEMY;
use crate::plugins::settings::options::GameOptions;

/// `GDR_AB_ENCHANT_SLOT_01..04` / `GDR_AB_REINFORCE_SLOT_01..04` — the four
/// stone slots next to the equipment slot (`ifalchemyenchant.txt` ids 38..41 at
/// `164/212/260/308,56,32,32`, `ifalchemyreinforce.txt` identical,
/// `CommandID` 1..4).
pub const STONE_SLOTS: usize = 4;
/// Page-slot index of `GDR_AB_ENCHANT_SLOT_EQUIP` / `_REINFORCE_SLOT_EQUIP`
/// (id 30 at `59,56,32,32`, `CommandID` 0).
pub const EQUIP_SLOT: usize = 0;
/// The most places that a page has next to that one: the eight of the third page.
pub const PLACES: usize = 8;

/// The three pages the shell hosts, one control each at `0,150,376,h`, in
/// `resinfo/ifnewalchemybox.txt` — the description this client loads:
/// `GDR_ALCHEMYBOX_ENCHANT_MAGIC_PARAM` (`CIFAlchemyEnchantMagic`, id 23),
/// `GDR_ALCHEMYBOX_REINFORCE_EQUIPMENT` (`CIFAlchemyReinforce`, id 22) and
/// `GDR_ALCHEMYBOX_ELEMENT_MANUFACTURING` (`CIFAlchemyProcess`, id 21). They
/// share an origin, which is what makes this a page *selection* rather than
/// three windows.
///
/// Default = `EquipEnhance`, from the file's own order: the reinforce host is
/// listed *after* the enchant host, and later in that file means further front —
/// its last three entries are `CLOSE`, `DRAG` and `TITLE`, which are
/// unambiguously on top of the pages. `[S]`: this is the file's own order, not a
/// statement about what the original draws first.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum AlchemyPage {
    /// `GDR_ALCHEMYBOX_REINFORCE_EQUIPMENT` — equipment plus elixir.
    #[default]
    EquipEnhance,
    /// `GDR_ALCHEMYBOX_ENCHANT_MAGIC_PARAM` — equipment plus stone.
    AttGrant,
    /// `GDR_ALCHEMYBOX_ELEMENT_MANUFACTURING` — equipment or material to take apart,
    /// or a tablet to make a stone of.
    Elementation,
}

/// The tallest page host, which is what the window is composed around so that
/// switching pages cannot resize it.
pub const TALLEST_HOST_H: f32 = 228.0;

impl AlchemyPage {
    /// Selector order, left to right: the file's own order of the three hosts.
    pub const ALL: [AlchemyPage; 3] = [
        AlchemyPage::EquipEnhance,
        AlchemyPage::AttGrant,
        AlchemyPage::Elementation,
    ];

    /// Height of the page host, which is also its art's own DDS height:
    /// 228 for the reinforce and element pages, 192 for the enchant page.
    pub fn host_height(self) -> f32 {
        match self {
            AlchemyPage::AttGrant => 192.0,
            AlchemyPage::EquipEnhance | AlchemyPage::Elementation => 228.0,
        }
    }

    /// Index into the per-page slot array.
    fn index(self) -> usize {
        match self {
            AlchemyPage::EquipEnhance => 0,
            AlchemyPage::AttGrant => 1,
            AlchemyPage::Elementation => 2,
        }
    }
}

/// Open/closed state of the alchemy box, which page is in front, and what sits
/// in each page's slots.
#[derive(Resource, Default)]
pub struct AlchemyState {
    pub open: bool,
    /// The page host that is in front.
    pub page: AlchemyPage,
    /// A fuse is out, sent from [`Self::page`], or stacks of material wait to be taken
    /// apart. Until its answer comes, or that to the last of them, the page stays as it
    /// is, and its button cancels.
    pub pending: bool,
    /// Inventory wire slots per page, indexed like the vanilla `CommandID`s:
    /// 0 = equipment, 1..=4 = the stone slots.
    slots: [[Option<u8>; PLACES + 1]; AlchemyPage::ALL.len()],
}

impl AlchemyState {
    /// The slot set of the page that is in front.
    fn current(&self) -> &[Option<u8>; PLACES + 1] {
        &self.slots[self.page.index()]
    }

    /// The inventory wire slot shown in page slot `index` (0 = equipment) of
    /// the page that is in front.
    pub fn slot(&self, index: usize) -> Option<u8> {
        self.current().get(index).copied().flatten()
    }

    /// Whether page slot `index` takes something now: the stones wait for the
    /// equipment.
    pub fn is_open(&self, index: usize) -> bool {
        index == EQUIP_SLOT || self.slot(EQUIP_SLOT).is_some()
    }

    /// Put an inventory item into page slot `index` of the front page. An item
    /// can only sit in one slot, so placing it again moves it rather than
    /// duplicating it — the slots are references, and two references to one
    /// item would let the player "fuse" a stone with itself.
    pub fn place(&mut self, index: usize, inventory_slot: u8) {
        let page = self.page.index();
        if index >= self.slots[page].len() {
            return;
        }
        for slot in self.slots[page].iter_mut() {
            if *slot == Some(inventory_slot) {
                *slot = None;
            }
        }
        self.slots[page][index] = Some(inventory_slot);
    }

    /// Empty page slot `index` of the front page, returning what was in it.
    pub fn take(&mut self, index: usize) -> Option<u8> {
        let page = self.page.index();
        self.slots[page].get_mut(index).and_then(Option::take)
    }

    /// What lies next to the place of the equipment on the front page: the place of
    /// each and its inventory wire slot.
    pub fn laid(&self) -> impl Iterator<Item = (usize, u8)> + '_ {
        let places = self.current().iter().enumerate().skip(1);
        places.filter_map(|(place, slot)| Some((place, (*slot)?)))
    }

    /// Puts an inventory item into the first free place of the front page next to that
    /// of the equipment, if there is one: `beside` what lies there, or instead of it.
    pub fn lay(&mut self, inventory_slot: u8, beside: bool) {
        if !beside {
            self.slots[self.page.index()] = [None; PLACES + 1];
        }
        let takes_it = |place: &usize| self.slot(*place).is_none_or(|own| own == inventory_slot);
        if let Some(place) = (1..=PLACES).find(takes_it) {
            self.place(place, inventory_slot);
        }
    }

    /// Takes an inventory item off the front page, wherever it lies there.
    pub fn release(&mut self, inventory_slot: u8) {
        for slot in &mut self.slots[self.page.index()] {
            slot.take_if(|slot| *slot == inventory_slot);
        }
    }

    /// Drop every placement on *every* page (closing the window releases the
    /// references, and it closes both pages at once).
    pub fn clear(&mut self) {
        self.slots = [[None; PLACES + 1]; AlchemyPage::ALL.len()];
    }

    /// Asks the server to drop the fuse that is out. It answers for one that it
    /// still can drop; any other runs, and its answer comes.
    pub fn cancel(&self, out: &NetOut) {
        match self.page {
            AlchemyPage::EquipEnhance => out.send(AlchemyReinforceRequest::Cancel),
            AlchemyPage::AttGrant => out.send(AlchemyStoneRequest::Cancel),
            AlchemyPage::Elementation => out.send(Alchemy7155Request::Close),
        };
    }

    /// The slots a fuse request carries: the **equipment first**, then the
    /// stones in `CommandID` order as the row reads. `None` when the page cannot
    /// make a request at all — the box needs the equipment plus at least one
    /// material, which is also the count below which the stone body would sit
    /// one byte from the cancel form
    /// (`packets::agent::alchemy::ALCHEMY_MIN_FUSE_SLOTS`).
    pub fn fuse_slots(&self) -> Option<Vec<u8>> {
        let equip = self.slot(EQUIP_SLOT)?;
        let mut slots = vec![equip];
        slots.extend((1..=STONE_SLOTS).filter_map(|index| self.slot(index)));
        (slots.len() >= ALCHEMY_MIN_FUSE_SLOTS).then_some(slots)
    }
}

/// What left the bag leaves the pages too, above all what a fuse used up.
pub fn release_what_left(
    bags: Query<&Inventory, (With<Player>, Changed<Inventory>)>,
    mut state: ResMut<AlchemyState>,
) {
    let Ok(bag) = bags.single() else {
        return;
    };
    let gone = |slot: &Option<u8>| slot.is_some_and(|slot| bag.get(slot).is_none());
    if state.slots.as_flattened().iter().any(gone) {
        for slot in state.slots.as_flattened_mut() {
            slot.take_if(|slot| bag.get(*slot).is_none());
        }
    }
}

/// A closed window fuses nothing: whatever closed it, the server is told to drop
/// the fuse, as in the original `[F OpenVSRO, 3fd41c714]`.
pub fn cancel_when_closed(out: NetOut, mut state: ResMut<AlchemyState>) {
    if state.pending && !state.open {
        state.pending = false;
        state.cancel(&out);
    }
}

/// Toggle with the `KeyAlchemy` shortcut (unless the chat input is capturing
/// keys). Its vanilla default **is** known: `textuisystem.txt` L2273
/// `UIIT_STT_TOGGLE_ENCHANT` reads `Alchemy ( Y )`, so `keymap.rs` binds `Y`
/// (#657 — this comment previously claimed vanilla ships no default, which is
/// what kept the action unbound). A stored `SROptionSet.dat` binding and the
/// options window's Key Map tab both still override it.
pub fn toggle_alchemy_window(
    keys: Res<ButtonInput<KeyCode>>,
    chat: Res<ChatState>,
    options: Res<GameOptions>,
    mut state: ResMut<AlchemyState>,
) {
    let Some(key) = options.key_for(KEY_ALCHEMY) else {
        return;
    };
    if keys.just_pressed(key) && !chat.input_open {
        state.open = !state.open;
        if !state.open {
            state.clear();
        }
    }
}

#[cfg(test)]
mod test {
    use super::*;

    #[test]
    fn alchemy_slots_hold_inventory_references() {
        let mut state = AlchemyState::default();
        state.place(EQUIP_SLOT, 13);
        state.place(1, 20);
        assert_eq!(state.slot(EQUIP_SLOT), Some(13));
        assert_eq!(state.slot(1), Some(20));
        assert_eq!(state.take(1), Some(20));
        assert_eq!(state.slot(1), None);
        assert_eq!(state.take(1), None);
    }

    /// The lids are on the slots for the stones until there is equipment.
    #[test]
    fn the_stones_wait_for_the_equipment() {
        let mut state = AlchemyState::default();
        let open = |state: &AlchemyState| (0..=STONE_SLOTS).filter(|i| state.is_open(*i)).count();
        assert_eq!(open(&state), 1);
        state.place(EQUIP_SLOT, 13);
        assert_eq!(open(&state), 1 + STONE_SLOTS);
    }

    /// One inventory item cannot occupy two page slots at once.
    #[test]
    fn alchemy_placing_the_same_item_twice_moves_it() {
        let mut state = AlchemyState::default();
        state.place(1, 20);
        state.place(3, 20);
        assert_eq!(state.slot(1), None);
        assert_eq!(state.slot(3), Some(20));
    }

    #[test]
    fn alchemy_clear_releases_every_slot() {
        let mut state = AlchemyState::default();
        state.place(EQUIP_SLOT, 13);
        state.place(4, 21);
        state.clear();
        assert!((0..=STONE_SLOTS).all(|i| state.slot(i).is_none()));
    }

    /// Each page host owns its own slot set, so a placement does not follow
    /// the player across a page switch.
    #[test]
    fn alchemy_pages_keep_their_own_slots() {
        let mut state = AlchemyState::default();
        assert_eq!(state.page, AlchemyPage::EquipEnhance);
        state.place(EQUIP_SLOT, 13);
        state.page = AlchemyPage::AttGrant;
        assert_eq!(state.slot(EQUIP_SLOT), None, "the other page is empty");
        state.place(EQUIP_SLOT, 21);
        state.page = AlchemyPage::EquipEnhance;
        assert_eq!(state.slot(EQUIP_SLOT), Some(13));
        // closing releases both pages at once
        state.clear();
        state.page = AlchemyPage::AttGrant;
        assert_eq!(state.slot(EQUIP_SLOT), None);
    }

    /// The wire order is the window order: equipment first, then the stones as
    /// the row reads, and a page that cannot make a request yields nothing.
    #[test]
    fn the_fuse_list_leads_with_the_equipment() {
        let mut state = AlchemyState::default();
        assert_eq!(state.fuse_slots(), None, "an empty page sends nothing");
        state.place(EQUIP_SLOT, 19);
        assert_eq!(
            state.fuse_slots(),
            None,
            "the equipment alone is not a fuse"
        );
        state.place(1, 15);
        assert_eq!(state.fuse_slots(), Some(vec![19, 15]));
        // a gap in the stone row does not reorder what is left
        state.place(3, 16);
        assert_eq!(state.fuse_slots(), Some(vec![19, 15, 16]));
        // and without the equipment there is no request, however many stones
        state.take(EQUIP_SLOT);
        assert_eq!(state.fuse_slots(), None);
    }

    /// Out-of-range indices are ignored rather than panicking (the UI feeds
    /// these from cell components).
    #[test]
    fn alchemy_out_of_range_slot_is_ignored() {
        let mut state = AlchemyState::default();
        state.place(PLACES + 1, 7);
        assert_eq!(state.slot(PLACES + 1), None);
        assert_eq!(state.take(PLACES + 1), None);
    }

    /// What is laid beside the rest fills the first gap, and each stack lies there once.
    /// What is laid instead of it lies alone.
    #[test]
    fn what_is_laid_on_a_page_finds_its_place() {
        let mut state = AlchemyState::default();
        let laid = |state: &AlchemyState| state.laid().collect::<Vec<_>>();
        for slot in 20..30 {
            state.lay(slot, true);
        }
        let all: Vec<_> = (1..=PLACES).zip(20..).collect();
        assert_eq!(laid(&state), all);

        state.release(21);
        state.lay(20, true);
        state.lay(27, true);
        assert_eq!(laid(&state)[..3], [(1, 20), (2, 27), (3, 22)]);
        state.lay(40, false);
        assert_eq!(laid(&state), [(1, 40)]);
    }
}
