//! The trade window as data (KONZEPT/06 §6.4.5, §6.4.8): what the trade writes
//! onto the controls of `ifexchange.txt` (class `CIFExchange`).
//!
//! Idea: the layout says where each control stands, how large it is and what
//! it is cut from; this file says only what each one shows. The model has it
//! ready: whose pane is whose since the trade opened, what each cell shows
//! since the last list, both sums of gold, and the phase that decides the
//! buttons.
//!
//! Not opened yet: the window of `hud/exchange/ui.rs` stays until the renderer
//! carries items and gives a sub-frame its title. No operation of `Bind` can
//! say yet what that window also shows: the color of a gold amount, its grey
//! and the mark over the cells once a side is locked
//! `[F OpenVSRO, e404152d5: CIFExchange]`. The original writes the wait for the
//! partner's approval into a log box, which this layout puts outside the window
//! (x 9999), so this window shows no such line.

// on the struct alone it would leave the names that only `bind` reads unused
#![allow(
    dead_code,
    reason = "registered with `add_window` when this window replaces the one of `ui.rs`"
)]

use sro_ui::bind::{Bind, LayoutRef, WindowSpec};
use sro_ui::command::WindowId;

use super::model::{ExchangeSession, ExchangeState};
use crate::plugins::hud::gold_amount::format_thousands;

/// The title of each pane: whose things lie in it.
const OTHER_TITLE: &str = "GDR_EXCHANGE_OTHER_SUBFRAME";
const MY_TITLE: &str = "GDR_EXCHANGE_MY_SUBFRAME";
/// The partner's bare name, which the original hides when it builds the window
/// and shows only while the pointer is on the partner's title
/// `[F OpenVSRO, e404152d5: CIFExchange::OnCreate, UpdateChildrenAndOrder]`.
/// The renderer has no such rule yet, so it stays hidden; shown, it would cover
/// the partner's grid.
const PARTNER_TIP: &str = "GDR_EXCHANGE_USER_NAME";
/// The two grids of 6 x 2; the slots over them are their cells (§6.2.3).
const OTHER_GRID: &str = "GDR_EXCHANGE_LAT_OTHER";
const MY_GRID: &str = "GDR_EXCHANGE_LAT_MY";
/// The sums of gold (`exc_box.ddj`). `…_MYGOLD` and `…_OTHERGOLD` beside them
/// only say "Gold".
const OTHER_MONEY: &str = "GDR_EXCHANGE_STATIC_OTHERMONEY";
const MY_MONEY: &str = "GDR_EXCHANGE_STATIC_MYMONEY";
/// Gold goes in through it while our offer is open.
const MONEY_BUTTON: &str = "GDR_EXCHANGE_BUTTON_MONEYBTN";
/// The one button: it confirms our offer, then approves the trade.
const ACTION: &str = "GDR_EXCHANGE_BUTTON_EXCHANGE";
/// Its caption, which the original switches once our offer is locked
/// `[F OpenVSRO, e404152d5: CIFExchange]`. `UIIT_CTL_ACKNOWLEDGMENT` reads
/// "Approve" in the player's `textuisystem.txt`.
const CONFIRM: &str = "UIIT_CTL_CONFIRM";
const APPROVE: &str = "UIIT_CTL_ACKNOWLEDGMENT";

pub struct ExchangeWindow;

impl WindowSpec for ExchangeWindow {
    const ID: WindowId = WindowId("exchange");
    const LAYOUT: LayoutRef = LayoutRef::Class("CIFExchange");
    type Zustand = ExchangeState;

    fn bind(z: &ExchangeState, b: &mut Bind) {
        // the window may close a frame after its trade ended: it shows an empty one
        let none = ExchangeSession::default();
        let trade = z.session.as_ref().unwrap_or(&none);
        b.text(OTHER_TITLE, &trade.names.partner_line);
        b.text(MY_TITLE, &trade.names.own_line);
        b.visible(PARTNER_TIP, false);
        for (grid, cells) in [
            (OTHER_GRID, &trade.partner_cells),
            (MY_GRID, &trade.own_cells),
        ] {
            for (i, shown) in (0..).zip(cells) {
                let icon = shown.as_ref().map(|item| item.icon.as_str());
                let count = shown.as_ref().and_then(|item| item.count);
                b.cell(grid, i).icon(icon, count);
            }
        }
        b.text(OTHER_MONEY, format_thousands(trade.partner_gold));
        b.text(MY_MONEY, format_thousands(trade.own_gold));
        b.enabled(MONEY_BUTTON, trade.offer_open());
        b.enabled(ACTION, trade.can_confirm() || trade.can_approve());
        let caption = if trade.awaiting_approve() {
            APPROVE
        } else {
            CONFIRM
        };
        b.text_key(ACTION, caption);
    }
}

#[cfg(test)]
mod test {
    use std::path::PathBuf;

    use sro_layout::preprocess::Defines;
    use sro_layout::resinfo::DEFINE_FILE;
    use sro_layout::tree::{read_resinfo, CtlKey};
    use sro_textdata::decode_textdata;
    use sro_ui::bind::{missing_keys, Op, Target};

    use super::*;
    use crate::features::exchange::model::TradeNames;
    use crate::plugins::hud::slot::ShownItem;

    fn bound(state: &ExchangeState) -> Bind {
        let mut b = Bind::default();
        ExchangeWindow::bind(state, &mut b);
        b
    }

    fn trade(session: ExchangeSession) -> ExchangeState {
        ExchangeState {
            session: Some(session),
        }
    }

    fn ctl(key: &str, op: Op) -> (Target, Op) {
        (Target::Ctl(CtlKey(key.to_string())), op)
    }

    /// The `(cell, picture, number)` of each icon that `bind` wrote to `grid`.
    fn icons(b: &Bind, grid: &str) -> Vec<(u16, Option<String>, Option<u32>)> {
        let icon = |op: &(Target, Op)| match op {
            (Target::Cell(CtlKey(at), i), Op::Icon { path, count, .. }) if at == grid => {
                Some((*i, path.clone(), *count))
            }
            _ => None,
        };
        b.ops().iter().filter_map(icon).collect()
    }

    /// What `bind` wrote to controls, the cells left out.
    fn controls(b: &Bind) -> Vec<(Target, Op)> {
        let control = |(at, _): &&(Target, Op)| matches!(at, Target::Ctl(_));
        b.ops().iter().filter(control).cloned().collect()
    }

    /// A trade just opened: whose panes they are, twelve empty cells on each
    /// side, no gold, and both buttons free. The partner's bare name stays
    /// hidden.
    #[test]
    fn a_new_trade_binds_its_names_empty_cells_and_free_buttons() {
        let names = TradeNames {
            own_line: String::from("[Ann - Foxes]'s item"),
            partner_line: String::from("[Bob - Did not join any guild]'s item"),
        };
        let b = bound(&trade(ExchangeSession {
            names,
            ..ExchangeSession::new(7)
        }));
        let empty: Vec<_> = (0..12).map(|i| (i, None, None)).collect();
        assert_eq!(icons(&b, OTHER_GRID), empty);
        assert_eq!(icons(&b, MY_GRID), empty);
        assert_eq!(
            controls(&b),
            [
                ctl(
                    OTHER_TITLE,
                    Op::Text("[Bob - Did not join any guild]'s item".into())
                ),
                ctl(MY_TITLE, Op::Text("[Ann - Foxes]'s item".into())),
                ctl(PARTNER_TIP, Op::Visible(false)),
                ctl(OTHER_MONEY, Op::Text("0".into())),
                ctl(MY_MONEY, Op::Text("0".into())),
                ctl(MONEY_BUTTON, Op::Enabled(true)),
                ctl(ACTION, Op::Enabled(true)),
                ctl(ACTION, Op::TextKey(CONFIRM.into())),
            ]
        );
    }

    /// Both offers full and locked: every cell shows its picture and pieces,
    /// the gold has its groups, and no more gold goes in.
    #[test]
    fn a_full_locked_trade_binds_every_cell_and_both_sums() {
        let item = |n: u32| {
            Some(ShownItem {
                icon: format!("media://icon/item/{n}.ddj"),
                count: (n > 1).then_some(n),
            })
        };
        let mut session = ExchangeSession {
            partner_gold: 1_234_567,
            own_gold: 25,
            own_confirmed: true,
            partner_confirmed: true,
            ..ExchangeSession::new(7)
        };
        for (n, cell) in (1..).zip(&mut session.partner_cells) {
            *cell = item(n);
        }
        for (n, cell) in (13..).zip(&mut session.own_cells) {
            *cell = item(n);
        }
        let b = bound(&trade(session));
        let (theirs, ours) = (icons(&b, OTHER_GRID), icons(&b, MY_GRID));
        assert_eq!((theirs.len(), ours.len()), (12, 12));
        assert_eq!(theirs[0], (0, Some("media://icon/item/1.ddj".into()), None));
        assert_eq!(
            ours[11],
            (11, Some("media://icon/item/24.ddj".into()), Some(24))
        );
        assert_eq!(
            controls(&b)[3..6],
            [
                ctl(OTHER_MONEY, Op::Text("1,234,567".into())),
                ctl(MY_MONEY, Op::Text("25".into())),
                ctl(MONEY_BUTTON, Op::Enabled(false)),
            ]
        );
    }

    /// The one button through the phases: it confirms while our offer is open,
    /// says approve once it is locked, opens again when the partner has locked
    /// too, and closes after we approved.
    #[test]
    fn the_button_follows_the_phase_of_the_trade() {
        for (own_confirmed, partner_confirmed, own_approved, free, caption) in [
            (false, false, false, true, CONFIRM),
            (false, true, false, true, CONFIRM),
            (true, false, false, false, APPROVE),
            (true, true, false, true, APPROVE),
            (true, true, true, false, APPROVE),
        ] {
            let b = bound(&trade(ExchangeSession {
                own_confirmed,
                partner_confirmed,
                own_approved,
                ..ExchangeSession::new(7)
            }));
            let button = Target::Ctl(CtlKey(ACTION.to_string()));
            let ops: Vec<_> = b
                .ops()
                .iter()
                .filter(|(at, _)| *at == button)
                .map(|(_, op)| op.clone())
                .collect();
            assert_eq!(
                ops,
                [Op::Enabled(free), Op::TextKey(caption.into())],
                "{own_confirmed} {partner_confirmed} {own_approved}"
            );
        }
    }

    /// Without a trade the window writes what an empty one writes, so the
    /// binding system compares the same places.
    #[test]
    fn no_trade_binds_as_an_empty_one() {
        let empty = bound(&trade(ExchangeSession::default()));
        assert_eq!(bound(&ExchangeState::default()), empty);
    }

    /// Run with `SRO_MEDIA_DIR=<dir> cargo test -p client --bins -- exchange::windows --ignored`.
    #[test]
    #[ignore = "reads the player's unpacked Media.pk2 (SRO_MEDIA_DIR)"]
    fn keys_are_in_the_originals_layout() {
        let media = PathBuf::from(std::env::var("SRO_MEDIA_DIR").expect("SRO_MEDIA_DIR"));
        let defines = Defines::parse(&decode_textdata(
            &std::fs::read(media.join(DEFINE_FILE)).unwrap(),
        ));
        let bytes = std::fs::read(media.join("resinfo/ifexchange.txt")).unwrap();
        let doc = read_resinfo("ifexchange.txt", &bytes, &defines).unwrap();
        let window = doc.windows.iter().find(|w| w.section == "Create").unwrap();
        let b = bound(&trade(ExchangeSession::default()));
        assert_eq!(missing_keys(&b, window), Vec::<&Target>::new());
    }
}
