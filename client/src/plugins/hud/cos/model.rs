//! COS (companion) window state: open/closed plus which of the three pages
//! the shell shows.
//!
//! Idea: vanilla's COS shell (`resinfo/ginterface.txt:1330`, `GDR_COS_WND`,
//! id 120) hosts three page controls that all share one rect
//! (`resinfo/ifcos.txt`: `GDR_COS_INFO` id 121, `GGDR_COS_INVENTORY` id 122,
//! `GDR_COS_SETUP` id 123, each `Rect="12,66,331,314"`). The resinfo grammar
//! has no `Visible` key, so "one page at a time" is the inferred reading of
//! that shared rect (`docs/re/ui/cos-pet-window.md` §3, marked `[S]`) and the
//! selection lives here in code, exactly as it does in the original.
//! The Info cell of the command bar opens it, and so does its key
//! (`hud::cos_command`): the vanilla `KeyCOSInfo` shortcut (OptionSet.csv id
//! 3016), which ships on **Insert**: `SROptionSet.dat` stores `0x2D` for that
//! id in both readable installs (`settings/keymap.rs` module note).

use bevy::prelude::*;
use packets::agent::pet::CosKind;

/// The shell's three pages, in the order `ifcos.txt` declares them.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum CosPage {
    /// `GDR_COS_INFO:CIFCOSInfo`, id 121 — `ifcosinfo.txt`.
    #[default]
    Info,
    /// `GGDR_COS_INVENTORY:CIFCOSInventory`, id 122 — `ifcosinventory.txt`.
    Inventory,
    /// `GDR_COS_SETUP:CIFCOSSetup`, id 123 — `ifcossetup.txt`.
    Setup,
}

impl CosPage {
    /// Whether the window has the page for a summon of `kind`
    /// [F OpenVSRO, e404152d5: CIFCOS::SetCosId].
    pub fn is_for(self, kind: CosKind) -> bool {
        match self {
            CosPage::Info => true,
            CosPage::Inventory => matches!(kind, CosKind::Transport | CosKind::GrabPet),
            CosPage::Setup => kind == CosKind::GrabPet,
        }
    }
}

/// Open/closed state and page selection of the COS window.
#[derive(Resource, Default)]
pub struct CosWindowState {
    pub open: bool,
    pub page: CosPage,
}

#[cfg(test)]
mod test {
    use super::*;

    /// The declaration order in `ifcos.txt` is info -> inventory -> setup, and
    /// info is the page the shortcut's own name (`KeyCOSInfo`) opens.
    #[test]
    fn default_page_is_the_info_page() {
        assert_eq!(CosPage::default(), CosPage::Info);
    }
}
