//! A server's refusal, in the original's own words.
//!
//! Idea: the original shows an error code through one function. The handler
//! that received it names an error category, and per category a table maps the
//! code to a `textuisystem` key; a code without a row shows nothing at all
//! `[V original handler]`. This is that mechanism once, so a feature that
//! receives a refusal looks its text up here instead of writing its own table.
//! A category holds only the codes some consumer of ours can receive, each
//! with the original's key; the English after it is what a player without
//! the data reads.

use crate::plugins::textdata::ClientUiStrings;

/// One code of a category: its `textuisystem` key and the English fallback.
pub struct ErrorRow {
    pub code: u16,
    pub key: &'static str,
    pub fallback: &'static str,
}

/// Category 1 — an item operation refused, by 0xB034 or, for a buy-back, by
/// 0xB168, and an item that is not used, by 0xB04C. The rows are the codes with
/// a text that our server refuses with what this client can ask for, and the
/// two that a vSRO server refused a pet's scroll with on 2026-08-18 (`0x18A4`,
/// `0x18A5`) [V capture, peer vSRO]. The other codes of ours (`0x0002`,
/// `0x0005`, `0x1806`, `0x1809`, `0x1842`, `0x1869`, `0x1C0D`) have none in the
/// original either [F OpenVSRO, e404152d5].
pub const ITEM_OPERATION: &[ErrorRow] = &[
    ErrorRow {
        code: 0x0003,
        key: "UIIT_MSG_STRGERR_INVALID_TARGET",
        fallback: "Cannot find target",
    },
    ErrorRow {
        code: 0x1807,
        key: "UIIT_MSG_STRGERR_INVENTORY_FULL",
        fallback: "The inventory is full.",
    },
    ErrorRow {
        code: 0x180E,
        key: "UIIT_MSG_STRGERR_EQUIPITEM",
        fallback: "Cannot equip the selected item",
    },
    ErrorRow {
        code: 0x180F,
        key: "UIIT_MSG_STRGERR_NOT_ENOUGH_GOLD",
        fallback: "Not enough gold",
    },
    ErrorRow {
        code: 0x1812,
        key: "UIIT_MSG_STRGERR_LOCKED_BY_OTHER_ONE",
        fallback: "Cannot obtain the selected item because it is other player's.",
    },
    ErrorRow {
        code: 0x1814,
        key: "UIIT_MSG_STRGERR_ENABLEINPUT_FEWERTHAN_REMAIN",
        fallback: "Only a number lower than the number left over can be entered.",
    },
    ErrorRow {
        code: 0x1815,
        key: "UIIT_MSG_STRGERR_ENABLEINPUT_FEWERTHAN_REMAIN",
        fallback: "Only a number lower than the number left over can be entered.",
    },
    ErrorRow {
        code: 0x1816,
        key: "UIIT_MSG_STRGERR_GENDER_MISMATCH",
        fallback: "Cannot equip because of gender difference.",
    },
    ErrorRow {
        code: 0x1829,
        key: "UIIT_MSG_STRGERR_SPECIFY_POSITIVE_NUMBER_ONLY",
        fallback: "Invalid numbers",
    },
    ErrorRow {
        code: 0x182F,
        key: "UIIT_MSG_STRGERR_COUNTRY_MISMATCH",
        fallback: "Cannot equip because of tribe difference.",
    },
    ErrorRow {
        code: 0x1832,
        key: "UIIT_MSG_STRGERR_CANT_MIX_EXCLUSIVE_ARMOR_TYPE",
        fallback: "Armor and garment cannot be worn at the same time.",
    },
    ErrorRow {
        code: 0x1834,
        key: "UIIT_MSG_STRGERR_STORAGE_OPERATION_BLOCKED",
        fallback: "You are now in the state of being unable to move or trade items.",
    },
    ErrorRow {
        code: 0x1837,
        key: "UIIT_MSG_STRGERR_CANT_EQUIP_RAZED_ITEM",
        fallback: "Cannot equip a broken item.",
    },
    ErrorRow {
        code: 0x1838,
        key: "UIIT_MSG_STRGERR_CANNOT_BE_DROPPED",
        fallback: "The selected item is indisposable.",
    },
    ErrorRow {
        code: 0x1839,
        key: "UIIT_MSG_STRGERR_CANNOT_BE_PICKED",
        fallback: "The selected item cannot be obtained.",
    },
    ErrorRow {
        code: 0x183B,
        key: "UIIT_MSG_STRGERR_CANNOT_DEAL_AT_SHOP",
        fallback: "Cannot trade the selected item at the current shop.",
    },
    ErrorRow {
        code: 0x183E,
        key: "UIIT_MSG_STRGERR_CANNOT_BE_USED",
        fallback: "The selected item is unusable.",
    },
    ErrorRow {
        code: 0x183F,
        key: "UIIT_MSG_STRGERR_CANT_SELL_EQUIPED_ITEM",
        fallback: "Cannot sell item when equipped.",
    },
    ErrorRow {
        code: 0x1843,
        key: "UIIT_MSG_STRGERR_INVALID_TARGET_STORAGE",
        fallback: "The selected item cannot be stored.",
    },
    ErrorRow {
        code: 0x1849,
        key: "UIIT_MSG_STRGERR_YOU_CANT_ACTIVATE_CART",
        fallback: "Only trader or thief can summon a transport.",
    },
    ErrorRow {
        code: 0x184A,
        key: "UIIT_MSG_NOT_ENOUGH_COIN",
        fallback: "Not enough gold to purchase that item",
    },
    ErrorRow {
        code: 0x184D,
        key: "UIIT_MGS_ARENA_NOT_ENOUGH_COIN",
        fallback: "Not enough coin to purchase that item",
    },
    ErrorRow {
        code: 0x185B,
        key: "UIIT_MSG_STRGERR_WAIT_FOR_REUSE_DELAY",
        fallback: "Still have time to reuse the item.",
    },
    ErrorRow {
        code: 0x185C,
        key: "UIIT_MSG_STRGERR_CANT_SUMMON_MULTIPLE_COSOBJ",
        fallback: "Cannot summon more than one transport.",
    },
    ErrorRow {
        code: 0x186C,
        key: "UIIT_MSG_STRGERR_HIGHER_LEVEL_REQUIRED_TO_USE_THISITEM",
        fallback: "The selected item is unusable because your character's level is too low.",
    },
    ErrorRow {
        code: 0x186D,
        key: "UIIT_MSG_STRGERR_CANT_DROP_EQUIPED_ITEM_DIRECTLY",
        fallback: "Cannot drop the equipped item.",
    },
    ErrorRow {
        code: 0x1874,
        key: "UIIT_MSG_STRGERR_CANNOT_BE_PICKED_AT_QUEST_ACHIEVE_CONDITION",
        fallback: "Cannot collect quest items anymore since requirements for completion have been met.",
    },
    ErrorRow {
        code: 0x1878,
        key: "UIIT_MSG_COS_CAN_NOT_CREATE_BATTLE",
        fallback: "Cannot summon a vehicle or a pet to move or transport for 20 seconds after the end of combat.",
    },
    ErrorRow {
        code: 0x1879,
        key: "UIIT_MSG_COS_CREATE_DUNGEON",
        fallback: "Cannot summon a vehicle to move or transport in the dungeon.",
    },
    ErrorRow {
        code: 0x1880,
        key: "UIIT_MSG_STRGERR_NOT_ENOUGH_SILK_TO_BUY_ITEM",
        fallback: "This purchase cannot complete due to insufficient silks.",
    },
    ErrorRow {
        code: 0x1889,
        key: "UIIT_SKILL_USE_FAIL_CHAR_DEAD",
        fallback: "Cannot the use selected item while dead.",
    },
    ErrorRow {
        code: 0x18A4,
        key: "UIIT_MSG_COS_STATE_IS_NOT_SUMMONABLE",
        fallback: "Cannot summon because the period of summon item has expired, or pet of the summon item is dead.",
    },
    ErrorRow {
        code: 0x18A5,
        key: "UIIT_MSG_COSPETERR_CANT_PETSUM_HIGHLEVEL",
        fallback: "Cannot summon a pet because its lvl is higher than yours.",
    },
    ErrorRow {
        code: 0x18C4,
        key: "UIIT_MSG_GUILD_STORE_BUY_LIMIT",
        fallback: "You are not qualified to purchase the item.",
    },
    ErrorRow {
        code: 0x18D3,
        key: "UIIT_MSG_ERROR_RE_BUY_OBJECT_CANT",
        fallback: "This item cannot be repurchased.",
    },
    ErrorRow {
        code: 0x18D4,
        key: "UIIT_MSG_TC_LACK_HONOR_POINT",
        fallback: "Selected item cannot be purchased due to insufficient amount of honor points.",
    },
    ErrorRow {
        code: 0x18DA,
        key: "UIIT_MSG_STRGERR_PARTY_INVENTORY_FULL",
        fallback: "Inventory slot of the target to be distributed to is full, thus item distribution has failed.",
    },
];

/// Category 13 — an NPC interaction refused: a teleport (0x705A), a repair
/// (0x703E) and their kin. The rows are the codes with a text that the original
/// server answers these two with; their other codes (1, 2, 3, 5, `0x1C09`,
/// `0x1C0F`) have none in the original either.
pub const INTERACTION: &[ErrorRow] = &[
    ErrorRow {
        code: 0x0000,
        key: "UIIT_STT_ERR_COMMON_INVALID_TARGET",
        fallback: "Invalid object",
    },
    ErrorRow {
        code: 0x0004,
        key: "UIIT_MSG_INTERACTION_FAIL_TOO_FAR",
        fallback: "The object is too far.",
    },
    ErrorRow {
        code: 0x1C07,
        key: "UIIT_MSG_INTERACTION_FAIL_NOT_ENOUGH_MONEY",
        fallback: "Not enough gold",
    },
    ErrorRow {
        code: 0x1C11,
        key: "UIIT_MSG_INTERACTION_FAIL_CANNOT_BE_REPAIRED",
        fallback: "The selected item is unrepairable.",
    },
    ErrorRow {
        code: 0x1C12,
        key: "UIIT_MSG_INTERACTION_FAIL_CANNOT_BE_REVIVED",
        fallback: "The selected item is unreproducable.",
    },
    ErrorRow {
        code: 0x1C14,
        key: "UIIT_MSG_INTERACTION_FAIL_TELESCROLL_ALREADY_WORKING",
        fallback: "Cannot choose another teleport method because you are now being teleported.",
    },
    ErrorRow {
        code: 0x1C21,
        key: "UIIT_MSG_NEWBIE_RETURN_ERROR",
        fallback: "Cannot reverse return because you have not returned or died.",
    },
    ErrorRow {
        code: 0x1C31,
        key: "UIIT_MSG_INSTANCEDUNGEON_ERROR_MSG_02",
        fallback:
            "You are already inside of instance dungeon. Therefore unable to enter other dungeon.",
    },
];

/// Category 4 — a skill or attack refused, by the server's failed 0xB070 or by
/// the client's own checks before a cast goes out; the original raises both
/// through this category `[V original handler]`. The rows are the codes a vSRO
/// server refused actions with `[V capture, peer vSRO]` and the ones our cast
/// gates raise; cooldown (0x3005) is in the capture and has no text in the
/// original. The original shows MP, HP, weapon and obstacle refusals in its
/// warning banner rather than the chat; error_text has one channel, so they
/// are chat lines.
pub const SKILL_USE: &[ErrorRow] = &[
    ErrorRow {
        code: SKILL_NOT_ENOUGH_MP,
        key: "UIIT_SKILL_USE_FAIL_NOTENOUGHMP",
        fallback: "Cannot use due to insufficient MP",
    },
    ErrorRow {
        code: 0x3006,
        key: "UIIT_SKILL_USE_FAIL_WRONGTARGET",
        fallback: "Invalid target",
    },
    ErrorRow {
        code: SKILL_WRONG_WEAPON,
        key: "UIIT_SKILL_USE_FAIL_WRONGWEAPON",
        fallback: "You wear equipment which prohibits you from using the selected skill.",
    },
    ErrorRow {
        code: 0x300F,
        key: "UIIT_SKILL_USE_FAIL_BROKEN_WEAPON",
        fallback: "Cannot attack because the weapon is broken",
    },
    ErrorRow {
        code: 0x3010,
        key: "UIIT_SKILL_USE_FAIL_PATH_INTERRUPTED",
        fallback: "Cannot attack due to an obstacle.",
    },
    ErrorRow {
        code: SKILL_NO_TARGET,
        key: "UIIT_SKILL_USE_FAIL_NONESELECTETARGET",
        fallback: "The target is not selected.",
    },
    ErrorRow {
        code: SKILL_NOT_ENOUGH_HP,
        key: "UIIT_SKILL_USE_FAIL_NOTENOUGHHP",
        fallback: "Cannot use due to insufficient HP",
    },
];

/// The category-4 codes our cast gates raise: the ones the original's server
/// (MP, HP, weapon) or its own client check (no target) gives the same refusal.
pub const SKILL_NOT_ENOUGH_MP: u16 = 0x3004;
pub const SKILL_WRONG_WEAPON: u16 = 0x300D;
pub const SKILL_NO_TARGET: u16 = 0x3011;
pub const SKILL_NOT_ENOUGH_HP: u16 = 0x3013;

/// Category 10 — a stall request refused: open, close, edit, buy or leave
/// `[V original handler]`. The codes are the ones go-sro's stall handler
/// refuses with `[F go-sro agent-server, 6f2b9a94]`; each key is the one the
/// original's category table gives the code `[V original handler]`. That table
/// maps twelve more codes, all above 0x3C41, which go-sro never sends.
pub const STALL: &[ErrorRow] = &[
    ErrorRow {
        code: 0x0005,
        key: "UIIT_STT_ERR_COMMON_INVALID_OPERATION",
        fallback: "Invalid command",
    },
    ErrorRow {
        code: 0x3C08,
        key: "UIIT_MSG_FLEAMARKET_ERR_INVALID_PRICE",
        fallback: "Can set the value only from 1 to 1 billion gold.",
    },
    ErrorRow {
        code: 0x3C0C,
        key: "UIIT_MSG_FLEAMARKET_ERR_NOTHING_TO_SELL",
        fallback: "Cannot open a new shop whithout the registered goods.",
    },
    ErrorRow {
        code: 0x3C0E,
        key: "UIIT_MSG_FLEAMARKET_ERR_MARKET_CLOSED",
        fallback: "Closed the shop.",
    },
    ErrorRow {
        code: 0x3C11,
        key: "UIIT_MSG_FLEAMARKET_ERR_NOT_ENOUGH_GOLD",
        fallback: "Cannot buy due to insufficient gold",
    },
    ErrorRow {
        code: 0x3C12,
        key: "UIIT_MSG_FLEAMARKET_ERR_INVENTORY_FULL",
        fallback: "Cannot buy due to insufficient space in your inventory.",
    },
    ErrorRow {
        code: 0x3C15,
        key: "UIIT_MSG_FLEAMARKET_ERR_HOST_LEFT",
        fallback: "The shop is closed.",
    },
    ErrorRow {
        code: 0x3C16,
        key: "UIIT_MSG_FLEAMARKET_ERR_IM_BUSY",
        fallback: "You are in the status of being unable to open a new shop.",
    },
    ErrorRow {
        code: 0x3C17,
        key: "UIIT_MSG_FLEAMARKET_ERR_CLOSED_BY_HOST",
        fallback: "The shop is closed.",
    },
    ErrorRow {
        code: 0x3C18,
        key: "UIIT_MSG_FLEAMARKET_ERR_MARKET_FULL",
        fallback: "The member limit(8) has been reached.",
    },
    ErrorRow {
        code: 0x3C2B,
        key: "UIIT_MSG_FLEAMARKET_ERR_INVALID_HOST_STATE",
        fallback: "The shop is under construction.",
    },
    ErrorRow {
        code: 0x3C2C,
        key: "UIIT_MSG_FLEAMARKET_ERR_CUSTOMER_BANNED",
        fallback:
            "Banned by the owner from the shop. This function is not yet supported. It is scheduled to be added later…",
    },
    ErrorRow {
        code: 0x3C34,
        key: "UIIT_MSG_FLEAMARKET_ERR_CANT_OPEN_MARKET_IN_RIDESTATE",
        fallback: "Cannot open the shop while boarding the vehicle to move or transport.",
    },
    ErrorRow {
        code: 0x3C38,
        key: "UIIT_MSG_FLEAMARKET_ERR_NOT_ALLOWED_FMARKETNAME",
        fallback: "Invalid letters are included. Invalid name for the shop.",
    },
    ErrorRow {
        code: 0x3C39,
        key: "UIIT_MSG_FLEAMARKET_ERR_CANT_OPEN_MARKET_MURDERER",
        fallback: "Cannot open a new shop during murderer status.",
    },
    ErrorRow {
        code: 0x3C3B,
        key: "UIIT_MSG_FREEMARKET_NOTUSE_JOB",
        fallback: "Cannot open a stall under job status.",
    },
    ErrorRow {
        code: 0x3C41,
        key: "UIIT_MSG_WARENETWORK_ERROR_FAIL",
        fallback: "Registraion of item on stall network has failed.",
    },
];

/// The line for `code` in `category`, or `None` where the original says
/// nothing.
pub fn error_line(category: &[ErrorRow], code: u16, ui: &ClientUiStrings) -> Option<String> {
    let row = category.iter().find(|row| row.code == code)?;
    Some(ui.get_message_or(row.key, row.fallback))
}

#[cfg(test)]
mod test {
    use super::*;

    /// The stall's codes reach their keys by the original's table, not by name:
    /// 0x0005 and 0x3C3B read keys that share no word with go-sro's names for
    /// them (`InvalidOperation`, `NotUseJob`).
    #[test]
    fn a_stall_code_reads_the_key_of_the_originals_table() {
        let ui = ClientUiStrings::from_rows(&[
            ("UIIT_STT_ERR_COMMON_INVALID_OPERATION", "row 0005"),
            ("UIIT_MSG_FREEMARKET_NOTUSE_JOB", "row 3C3B"),
        ]);
        assert_eq!(error_line(STALL, 0x0005, &ui).as_deref(), Some("row 0005"));
        assert_eq!(error_line(STALL, 0x3C3B, &ui).as_deref(), Some("row 3C3B"));
        assert_eq!(error_line(STALL, 0x3C42, &ui), None);
    }

    /// A coded row reads through the player's data; a code the original shows
    /// no text for stays silent rather than getting one of ours.
    #[test]
    fn a_row_reads_its_key_and_an_unlisted_code_is_silent() {
        let ui = ClientUiStrings::from_rows(&[(
            "UIIT_MSG_INTERACTION_FAIL_NOT_ENOUGH_MONEY",
            "Not enough gold!",
        )]);
        assert_eq!(
            error_line(INTERACTION, 0x1C07, &ui).as_deref(),
            Some("Not enough gold!")
        );
        assert_eq!(
            error_line(INTERACTION, 0x0004, &ClientUiStrings::default()).as_deref(),
            Some("The object is too far.")
        );
        assert_eq!(error_line(INTERACTION, 1, &ui), None);
        assert_eq!(error_line(INTERACTION, 0x1C0F, &ui), None);
    }
}
