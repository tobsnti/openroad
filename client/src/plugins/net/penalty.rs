//! What the operator of the server has taken from the account for a while: to speak, or to trade.
//! The server says so in place of the answer to what the player tried (0x3405)
//! [F OpenVSRO, e404152d5].

use bevy::prelude::*;
use packets::agent::penalty::{penalty_kind, PenaltyNotice};

use super::news::{News, NewsTeller, Row};
use crate::plugins::error_text::Shown;

const SPEECH: Row = Row(
    Shown::Both,
    "UIIT_MSG_GM_PUNISHMENT_CHAT_BLOCK",
    "Chat restricted by GM. Can chat from %dyear %dmonth %ddate %s %dhour %dminute(s).",
);
const TRADE: Row = Row(
    Shown::Both,
    "UIIT_MSG_GM_PUNISHMENT_TRADE_BLOCK",
    "Trading restricted by GM. Can trade from %dyear %dmonth %ddate %s %dhour %dminute(s).",
);

pub struct PenaltyPlugin;

impl Plugin for PenaltyPlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(Update, on_penalty_notice);
    }
}

fn on_penalty_notice(mut notices: MessageReader<PenaltyNotice>, mut news: NewsTeller) {
    for PenaltyNotice { kind, ends } in notices.read() {
        let row = match *kind {
            penalty_kind::SPEECH => SPEECH,
            penalty_kind::TRADE => TRADE,
            _ => continue,
        };
        let (half, hour) = match ends.hour() {
            hour @ 0..=11 => (("UIIT_STT_LETTER_FORENOON", "Forenoon"), hour),
            12 => (("UIIT_STT_LETTER_AFTEMOON", "Afternoon"), 12),
            hour => (("UIIT_STT_LETTER_AFTEMOON", "Afternoon"), hour - 12),
        };
        let values = vec![
            ends.year().to_string(),
            ends.month().to_string(),
            ends.day().to_string(),
            news.text(half.0, half.1).to_owned(),
            hour.to_string(),
            ends.minute().to_string(),
        ];
        news.tell(News(row, values));
    }
}

#[cfg(test)]
mod tests {
    use packets::agent::ingame::ServerTime;

    use super::*;
    use crate::plugins::hud::system_message::model::SystemMessageLog;
    use crate::plugins::hud::toast::ShowToast;

    #[test]
    fn who_is_barred_reads_from_when_it_may_again() {
        let mut app = App::new();
        app.add_plugins(PenaltyPlugin)
            .init_resource::<SystemMessageLog>()
            .add_message::<ShowToast>()
            .add_message::<PenaltyNotice>();
        // the 31st of December 2026
        let day = 26 | 12 << 6 | 31 << 10;
        for (kind, hour) in [
            (penalty_kind::SPEECH, 0),
            (penalty_kind::SPEECH, 12),
            (penalty_kind::TRADE, 18),
            (2, 18),
        ] {
            let ends = ServerTime {
                packed: day | hour << 15 | 5 << 20,
            };
            app.world_mut().write_message(PenaltyNotice { kind, ends });
        }
        app.update();
        let log = app.world().resource::<SystemMessageLog>();
        let told: Vec<&str> = log.iter().map(|line| &*line.text).collect();
        assert_eq!(
            told,
            [
                "Chat restricted by GM. Can chat from 2026year 12month 31date Forenoon 0hour 5minute(s).",
                "Chat restricted by GM. Can chat from 2026year 12month 31date Afternoon 12hour 5minute(s).",
                "Trading restricted by GM. Can trade from 2026year 12month 31date Afternoon 6hour 5minute(s).",
            ]
        );
        assert_eq!(app.world().resource::<Messages<ShowToast>>().len(), 3);
    }
}
