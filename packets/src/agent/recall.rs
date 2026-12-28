//! The recall: a character calls others to where it stands, and each of them says whether it
//! comes. The scroll of a guild's leader calls the guild so.
//!
//! No capture has one of these. What stands here is the original's
//! [F OpenVSRO, e404152d5].

use crate::Message;

use sro_macro::ByteSize;
use sro_macro::Deserialize;
use sro_macro::SerializationError;
use sro_macro::Serialize;
use sro_macro_derive::*;

/// 0x7030 — server → client: the guild's leader calls the player.
#[derive(Message, Serialize, Deserialize, ByteSize, Clone, Debug, PartialEq)]
pub struct RecallQuestion {
    /// This and the next go back with the [`RecallAnswer`].
    pub call_id: u32,
    /// The account of who calls.
    pub caller_id: u32,
    /// How long the client's gauge runs after a yes.
    pub seconds: u32,
}

/// 0x7031 — client → server: the answer to a [`RecallQuestion`].
#[derive(Message, Serialize, Deserialize, ByteSize, Clone, Debug, PartialEq)]
pub struct RecallAnswer {
    pub call_id: u32,
    pub caller_id: u32,
    /// 1 yes, 0 no.
    pub accept: u8,
}

/// 0xB030 — server → client: why nobody is called.
#[derive(Message, Serialize, Deserialize, ByteSize, Clone, Debug, PartialEq)]
pub struct RecallFailure {
    pub result: u8,
    #[sro_packet(when = "result == 2")]
    pub error_code: Option<u16>,
}

/// 0xB031 — server → client: the answer has come, be it a yes or a no, or why the player
/// cannot go now.
#[derive(Message, Serialize, Deserialize, ByteSize, Clone, Debug, PartialEq)]
pub struct RecallAnswerAck {
    pub result: u8,
    #[sro_packet(when = "result == 2")]
    pub error_code: Option<u16>,
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::judge::decode_exact_as;

    /// Witness: OpenVSRO alone, `[F OpenVSRO, e404152d5]`; no capture.
    #[test]
    fn who_is_called_answers_with_both_numbers() {
        let question = RecallQuestion {
            call_id: 7,
            caller_id: 21,
            seconds: 30,
        };
        let wire = [7, 0, 0, 0, 21, 0, 0, 0, 30, 0, 0, 0];
        assert_eq!(decode_exact_as(&wire), Ok(question));

        let yes = RecallAnswer {
            call_id: 7,
            caller_id: 21,
            accept: 1,
        };
        assert_eq!(decode_exact_as(&[7, 0, 0, 0, 21, 0, 0, 0, 1]), Ok(yes));
    }

    /// Witness: OpenVSRO alone, `[F OpenVSRO, e404152d5]`; no capture.
    #[test]
    fn a_failure_has_a_code() {
        let heard = RecallAnswerAck {
            result: 1,
            error_code: None,
        };
        assert_eq!(decode_exact_as(&[1]), Ok(heard));
        let busy = RecallAnswerAck {
            result: 2,
            error_code: Some(0x18C1),
        };
        assert_eq!(decode_exact_as(&[2, 0xC1, 0x18]), Ok(busy));
        let no_guild = RecallFailure {
            result: 2,
            error_code: Some(0x4C0D),
        };
        assert_eq!(decode_exact_as(&[2, 0x0D, 0x4C]), Ok(no_guild));
    }
}
