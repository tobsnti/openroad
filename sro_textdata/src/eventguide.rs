//! What the hints for new players come with (`eventguidedata.txt`). A hint is a topic of the help
//! book ([`crate::gameguide`]), and several rows can lead to the same one.

use crate::Row;

/// `service \t kind \t note \t kind \t which \t again \t topic`, the first kind in Korean.
#[derive(Debug, Clone, PartialEq, Eq, Row)]
#[row(files = ["eventguidedata.txt"], columns = 7, service)]
pub struct HintRow {
    #[row(skip = 2)]
    pub kind: u8,
    /// A number, or the code name of a quest or an NPC.
    pub which: String,
    /// It comes each time, and not only once.
    pub again: bool,
    pub topic: u32,
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Table;

    #[test]
    fn a_row_says_what_a_hint_comes_with() {
        let file = "1\t레벨\t안내\t1\t5\t0\t50010\r\n\
                    0\t레벨\t안내\t1\t6\t0\t50011\r\n\
                    1\t퀘스트\t안내\t2\tQTUTORIAL2_CH_1\t1\t50026\r\n";
        let rows = Table::<HintRow>::parse(file).unwrap().into_rows();
        let row = |kind, which: &str, again, topic| HintRow {
            kind,
            which: which.to_owned(),
            again,
            topic,
        };
        let party = row(1, "5", false, 50010);
        let actions = row(2, "QTUTORIAL2_CH_1", true, 50026);
        assert_eq!(rows, [party, actions]);
    }
}
