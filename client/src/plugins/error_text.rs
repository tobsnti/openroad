//! A refusal, in the original's own words.
//!
//! Idea: the original shows an error code through one function. The handler
//! that received it names an error category, and per category a table maps the
//! code to a `textuisystem` key and to where it is shown; a code without a row
//! shows nothing at all `[V original handler]`. This is that mechanism once:
//! whoever learns of a refusal writes [`Refusal`], and
//! `hud::system_message::refusals` shows it.
//! A category holds only the codes some consumer of ours can receive, each
//! with the original's key; the English after it is what a player without
//! the data reads.

use bevy::prelude::*;
use packets::agent::cape::cape_error;
use packets::agent::job::job_error;
use packets::agent::quest::ABANDON_TALKING;

use crate::plugins::hud::system_message::model::SystemMessageClass;

/// A refusal to tell the player: the original's category and its code. The
/// server sent it, or a check of ours turned the request down before it went
/// out.
#[derive(Message, Clone, Copy, Debug, PartialEq, Eq)]
pub enum Refusal {
    ItemOperation(u16),
    SkillUse(u16),
    SkillLearn(u16),
    MasteryLearn(u16),
    SkillWithdrawal(u16),
    Stall(u16),
    Interaction(u16),
    Fortress(u16),
    FortressReturn(u16),
    Logout(u16),
    Guild(u16),
    Action(u16),
    Letter(u16),
    QuestReward(u16),
    QuestAbandon(u16),
    Pet(u16),
    Ride(u16),
    Cape(u16),
    Job(u16),
    Notice(u16),
    Consignment(u16),
    Academy(u16),
    MagicOption(u16),
    PartyCall(u16),
}

impl Refusal {
    /// The original's text and place, or `None` where it says nothing.
    pub fn row(self) -> Option<&'static ErrorRow> {
        let (rows, code) = match self {
            Refusal::ItemOperation(code) => (ITEM_OPERATION, code),
            Refusal::SkillUse(code) => (SKILL_USE, code),
            Refusal::SkillLearn(code) => (SKILL_LEARN, code),
            Refusal::MasteryLearn(code) => (MASTERY_LEARN, code),
            Refusal::SkillWithdrawal(code) => (SKILL_WITHDRAWAL, code),
            Refusal::Stall(code) => (STALL, code),
            Refusal::Interaction(code) => (INTERACTION, code),
            Refusal::Fortress(code) => (FORTRESS, code),
            Refusal::FortressReturn(code) => (FORTRESS_RETURN, code),
            Refusal::Logout(code) => (LOGOUT, code),
            Refusal::Guild(code) => (GUILD, code),
            Refusal::Action(code) => (ACTION, code),
            Refusal::Letter(code) => (LETTER, code),
            Refusal::QuestReward(code) => (QUEST_REWARD, code),
            Refusal::QuestAbandon(code) => (QUEST_ABANDON, code),
            Refusal::Pet(code) => (PET, code),
            Refusal::Ride(code) => (RIDE, code),
            Refusal::Cape(code) => (CAPE, code),
            Refusal::Job(code) => (JOB, code),
            Refusal::Notice(code) => (NOTICE, code),
            Refusal::Consignment(code) => (CONSIGNMENT, code),
            Refusal::Academy(code) => (ACADEMY, code),
            Refusal::MagicOption(code) => (MAGIC_OPTION, code),
            Refusal::PartyCall(code) => (PARTY_CALL, code),
        };
        rows.iter().find(|row| row.code == code)
    }

    /// The class of its system message [F OpenVSRO, e404152d5].
    pub fn class(self) -> Option<SystemMessageClass> {
        matches!(self, Refusal::ItemOperation(_)).then_some(SystemMessageClass::Game)
    }
}

/// Where the original shows a refusal, or what happened to the player: as a
/// system message, as a notice over the world, or as both
/// [F OpenVSRO, e404152d5].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Shown {
    Line,
    Notice,
    Both,
    /// In a box to confirm. No refusal of this file has one.
    Alarm,
    /// In the same box, under the title of the answers to what the player did.
    Confirmation,
}

/// One code of a category: its place, its `textuisystem` key and the English
/// fallback.
pub struct ErrorRow {
    code: u16,
    pub shown: Shown,
    pub key: &'static str,
    pub fallback: &'static str,
}

/// Category 1 — an item operation refused, by 0xB034 or, for a buy-back, by
/// 0xB168, an item that is not used, by 0xB04C, a trade between two players
/// refused or called off, by 0xB081 to 0xB084 and 0x3088, and the way out of a part of the
/// Forgotten World, by 0xB51D. The rows are the codes with
/// a text that our server refuses with what this client can ask for, and the codes of
/// the job, the trade and the bag that the original has a text for. Our server's
/// other codes (`0x0002`, `0x0004`, `0x0005`, `0x1806`, `0x1809`, `0x181B`,
/// `0x181D`, `0x1824`, `0x182D`, `0x1842`, `0x1864`, `0x1869`, `0x18AB`, `0x1C0D`, `0x1C10`)
/// have none in the original either [F OpenVSRO, e404152d5].
const ITEM_OPERATION: &[ErrorRow] = &[
    ErrorRow {
        code: 0x0003,
        shown: Shown::Line,
        key: "UIIT_MSG_STRGERR_INVALID_TARGET",
        fallback: "Cannot find target",
    },
    ErrorRow {
        code: 0x1807,
        shown: Shown::Line,
        key: "UIIT_MSG_STRGERR_INVENTORY_FULL",
        fallback: "The inventory is full.",
    },
    ErrorRow {
        code: 0x180B,
        shown: Shown::Both,
        key: "UIIT_MSG_STRGERR_CANT_BE_STORED",
        fallback: "The selected item cannot be saved at the designated place.",
    },
    ErrorRow {
        code: 0x180E,
        shown: Shown::Line,
        key: "UIIT_MSG_STRGERR_EQUIPITEM",
        fallback: "Cannot equip the selected item",
    },
    ErrorRow {
        code: 0x180F,
        shown: Shown::Both,
        key: "UIIT_MSG_STRGERR_NOT_ENOUGH_GOLD",
        fallback: "Not enough gold",
    },
    ErrorRow {
        code: 0x1810,
        shown: Shown::Both,
        key: "UIIT_MSG_STRGERR_HIGHER_LEVEL_REQUIRED",
        fallback: "The selected item cannot be equipped because the character's level is low.",
    },
    ErrorRow {
        code: 0x1812,
        shown: Shown::Both,
        key: "UIIT_MSG_STRGERR_LOCKED_BY_OTHER_ONE",
        fallback: "Cannot obtain the selected item because it is other player's.",
    },
    ErrorRow {
        code: 0x1814,
        shown: Shown::Line,
        key: "UIIT_MSG_STRGERR_ENABLEINPUT_FEWERTHAN_REMAIN",
        fallback: "Only a number lower than the number left over can be entered.",
    },
    ErrorRow {
        code: 0x1815,
        shown: Shown::Line,
        key: "UIIT_MSG_STRGERR_ENABLEINPUT_FEWERTHAN_REMAIN",
        fallback: "Only a number lower than the number left over can be entered.",
    },
    ErrorRow {
        code: 0x1816,
        shown: Shown::Both,
        key: "UIIT_MSG_STRGERR_GENDER_MISMATCH",
        fallback: "Cannot equip because of gender difference.",
    },
    ErrorRow {
        code: 0x1818,
        shown: Shown::Line,
        key: "UIIT_MSG_COLLECTION_WINDOW_RECORD_ERR",
        fallback: "Which talisman is already registered",
    },
    ErrorRow {
        code: 0x1819,
        shown: Shown::Line,
        key: "UIIT_MSG_STRGERR_CAN_NOT_BE_MERGED",
        fallback: "The selected item cannot be combined.",
    },
    ErrorRow {
        code: 0x181A,
        shown: Shown::Line,
        key: "UIIT_MSG_STRGERR_TARGET_ITEM_STOCK_FULL",
        fallback: "Cannot combine the selected items because they are already combined.",
    },
    ErrorRow {
        code: 0x181E,
        shown: Shown::Line,
        key: "UIIT_MSG_STRGERR_BUSY",
        fallback: "User is busy.",
    },
    ErrorRow {
        code: 0x181F,
        shown: Shown::Both,
        key: "UIIT_MSG_STRGERR_CANNOT_DEAL_NORMALCY",
        fallback: "The trade cannot be made normally.",
    },
    ErrorRow {
        code: 0x1820,
        shown: Shown::Both,
        key: "UIIT_MSG_STRGERR_CANNOT_DEAL_NORMALCY",
        fallback: "The trade cannot be made normally.",
    },
    ErrorRow {
        code: 0x1821,
        shown: Shown::Both,
        key: "UIIT_MSG_STRGERR_TRADE_BAY_FULL",
        fallback: "Cannot add the selected item because the exchange window is full.",
    },
    ErrorRow {
        code: 0x1822,
        shown: Shown::Both,
        key: "UIIT_MSG_STRGERR_INVENTORY_FULL_DEAL_CANCEL",
        fallback: "Cannot trade because the inventory is full.",
    },
    ErrorRow {
        code: 0x1823,
        shown: Shown::Line,
        key: "UIIT_MSG_STRGERR_DEAL_FAIL_NON_ITEM",
        fallback: "Trade cannot be carried out because there is no item to be traded.",
    },
    ErrorRow {
        code: 0x1826,
        shown: Shown::Line,
        key: "UIIT_MSG_STRGERR_TIMEOUT",
        fallback: "Trade request is automatically canceled due to no response from the other player.",
    },
    ErrorRow {
        code: 0x1827,
        shown: Shown::Line,
        key: "UIIT_MSG_STRGERR_CANNOT_FIND_TARGET",
        fallback: "Cannot find the other player.",
    },
    ErrorRow {
        code: 0x1828,
        shown: Shown::Line,
        key: "UIIT_MSG_STRGERR_TRADING_DENIED",
        fallback: "The request for a private trade has been cancelled.",
    },
    ErrorRow {
        code: 0x1829,
        shown: Shown::Line,
        key: "UIIT_MSG_STRGERR_SPECIFY_POSITIVE_NUMBER_ONLY",
        fallback: "Invalid numbers",
    },
    ErrorRow {
        code: 0x182B,
        shown: Shown::Line,
        key: "UIIT_MSG_STRGERR_EXCHANGE_CANCEL",
        fallback: "The exchange has been canceled.",
    },
    ErrorRow {
        code: 0x182C,
        shown: Shown::Line,
        key: "UIIT_MSG_STRGERR_TRADING_CANCELED_BY_USER",
        fallback: "The trade has been cancelled.",
    },
    ErrorRow {
        code: 0x182F,
        shown: Shown::Both,
        key: "UIIT_MSG_STRGERR_COUNTRY_MISMATCH",
        fallback: "Cannot equip because of tribe difference.",
    },
    ErrorRow {
        code: 0x1830,
        shown: Shown::Both,
        key: "UIIT_MSG_STRGERR_HIGHER_STRENGTH_REQUIRED",
        fallback: "Cannot equip due to insufficient power.",
    },
    ErrorRow {
        code: 0x1831,
        shown: Shown::Both,
        key: "UIIT_MSG_STRGERR_HIGHER_INTELLECT_REQUIRED",
        fallback: "Cannot equip because of low intelligence.",
    },
    ErrorRow {
        code: 0x1832,
        shown: Shown::Both,
        key: "UIIT_MSG_STRGERR_CANT_MIX_EXCLUSIVE_ARMOR_TYPE",
        fallback: "Armor and garment cannot be worn at the same time.",
    },
    ErrorRow {
        code: 0x1834,
        shown: Shown::Line,
        key: "UIIT_MSG_STRGERR_STORAGE_OPERATION_BLOCKED",
        fallback: "You are now in the state of being unable to move or trade items.",
    },
    ErrorRow {
        code: 0x1835,
        shown: Shown::Both,
        key: "UIIT_MSG_STRGERR_CANT_USEITEM_WHILE_INTERACT",
        fallback: "Cannot use item during trade or talking to NPC.",
    },
    ErrorRow {
        code: 0x1836,
        shown: Shown::Line,
        key: "UIIT_MSG_STRGERR_NOT_ENOUGH_OPPONENT_INV_SPACE",
        fallback: "Cannot add the selected item to the exchange window because the other player's inventory is full.",
    },
    ErrorRow {
        code: 0x1837,
        shown: Shown::Both,
        key: "UIIT_MSG_STRGERR_CANT_EQUIP_RAZED_ITEM",
        fallback: "Cannot equip a broken item.",
    },
    ErrorRow {
        code: 0x1838,
        shown: Shown::Both,
        key: "UIIT_MSG_STRGERR_CANNOT_BE_DROPPED",
        fallback: "The selected item is indisposable.",
    },
    ErrorRow {
        code: 0x1839,
        shown: Shown::Both,
        key: "UIIT_MSG_STRGERR_CANNOT_BE_PICKED",
        fallback: "The selected item cannot be obtained.",
    },
    ErrorRow {
        code: 0x183A,
        shown: Shown::Both,
        key: "UIIT_MSG_STRGERR_CANNOT_BE_TRADED",
        fallback: "The selected item cannot be traded.",
    },
    ErrorRow {
        code: 0x183B,
        shown: Shown::Both,
        key: "UIIT_MSG_STRGERR_CANNOT_DEAL_AT_SHOP",
        fallback: "Cannot trade the selected item at the current shop.",
    },
    ErrorRow {
        code: 0x183C,
        shown: Shown::Both,
        key: "UIIT_STT_RENT_EQ_ITEM_USED_ERORR",
        fallback: "Not in use or time period is over.",
    },
    ErrorRow {
        code: 0x183D,
        shown: Shown::Both,
        key: "UIIT_STT_RENT_EXP_ITEM_USED_ERORR",
        fallback: "Not in use or time period is over.",
    },
    ErrorRow {
        code: 0x183E,
        shown: Shown::Both,
        key: "UIIT_MSG_STRGERR_CANNOT_BE_USED",
        fallback: "The selected item is unusable.",
    },
    ErrorRow {
        code: 0x183F,
        shown: Shown::Both,
        key: "UIIT_MSG_STRGERR_CANT_SELL_EQUIPED_ITEM",
        fallback: "Cannot sell item when equipped.",
    },
    ErrorRow {
        code: 0x1843,
        shown: Shown::Both,
        key: "UIIT_MSG_STRGERR_INVALID_TARGET_STORAGE",
        fallback: "The selected item cannot be stored.",
    },
    ErrorRow {
        code: 0x1845,
        shown: Shown::Line,
        key: "UIIT_MSG_STRGERR_DEALER_DONT_TREAT_THIS_ITEM",
        fallback: "Cannot trade the selected item at the current shop.",
    },
    ErrorRow {
        code: 0x1846,
        shown: Shown::Both,
        key: "UIIT_MSG_STRGERR_CANT_SWAP_JOBITEM",
        fallback: "Have to unequip the previous job item before wearing a new job item.",
    },
    ErrorRow {
        code: 0x1847,
        shown: Shown::Both,
        key: "UIIT_MSG_STRGERR_WAIT_FOR_JOBCHANGE_COMPLETE",
        fallback: "Cannot unequip job equipment for 10 seconds after wearing it.",
    },
    ErrorRow {
        code: 0x1848,
        shown: Shown::Both,
        key: "UIIT_MSG_STRGERR_CANT_DETACH_JOBITEM_IN_BATTLESTATE",
        fallback: "Cannot unarm for 20 seconds after the end of combat.",
    },
    ErrorRow {
        code: 0x1849,
        shown: Shown::Both,
        key: "UIIT_MSG_STRGERR_YOU_CANT_ACTIVATE_CART",
        fallback: "Only trader or thief can summon a transport.",
    },
    ErrorRow {
        code: 0x184A,
        shown: Shown::Line,
        key: "UIIT_MSG_NOT_ENOUGH_COIN",
        fallback: "Not enough gold to purchase that item",
    },
    ErrorRow {
        code: 0x184D,
        shown: Shown::Line,
        key: "UIIT_MGS_ARENA_NOT_ENOUGH_COIN",
        fallback: "Not enough coin to purchase that item",
    },
    ErrorRow {
        code: 0x184E,
        shown: Shown::Line,
        key: "UIIT_MSG_SPECIALTY_ERR_NOTTRADE",
        fallback: "Unable to buy from current level.",
    },
    ErrorRow {
        code: 0x1850,
        shown: Shown::Line,
        key: "UIIT_MSG_STRGERR_YOU_CANT_DEAL_SPECIALTY",
        fallback: "Cannot trade special products at the current shop.",
    },
    ErrorRow {
        code: 0x185A,
        shown: Shown::Line,
        key: "UIIT_MSG_STRGERR_CANT_HAVE_CART",
        fallback: "Cannot unequip job equipment while summoning a transport.",
    },
    ErrorRow {
        code: 0x185B,
        shown: Shown::Line,
        key: "UIIT_MSG_STRGERR_WAIT_FOR_REUSE_DELAY",
        fallback: "Still have time to reuse the item.",
    },
    ErrorRow {
        code: 0x185C,
        shown: Shown::Line,
        key: "UIIT_MSG_STRGERR_CANT_SUMMON_MULTIPLE_COSOBJ",
        fallback: "Cannot summon more than one transport.",
    },
    ErrorRow {
        code: 0x185D,
        shown: Shown::Both,
        key: "UIIT_MSG_STRGERR_PREV_TELESCROLL_ALREADY_WORKING",
        fallback: "Cannot choose another teleport method because you are now being teleported.",
    },
    ErrorRow {
        code: 0x185E,
        shown: Shown::Line,
        key: "UIIT_MSG_STRGERR_CANT_TELEPORT_WITH_CART",
        fallback: "Cannot teleport in the case of having already summoned a transport. (Can use a ferry)",
    },
    ErrorRow {
        code: 0x185F,
        shown: Shown::Both,
        key: "UIIT_MSG_STRGERR_REQUESTED_JOB_BLOCKED_BY_QUEST",
        fallback: "The requested order cannot be carried out.",
    },
    ErrorRow {
        code: 0x1860,
        shown: Shown::Line,
        key: "UIIT_MSG_STRGERR_ONLY_TRADER_CAN_BUY_SPECIALTY",
        fallback: "Can use special products only when the trader job is activated.",
    },
    ErrorRow {
        code: 0x1861,
        shown: Shown::Both,
        key: "UIIT_MSG_STRGERR_DONT_HAVE_ANY_TRADECART_TO_PICK_SPECIALTY",
        fallback: "Cannot obtain special products without a summoned transport.",
    },
    ErrorRow {
        code: 0x1862,
        shown: Shown::Line,
        key: "UIIT_MSG_STRGERR_YOUR_CARAVAN_ISNT_OWNER_OF_THIS_SPECIALTY",
        fallback: "Cannot obtain special products because nobody in this party posseses them.",
    },
    ErrorRow {
        code: 0x1863,
        shown: Shown::Line,
        key: "UIIT_MSG_STRGERR_YOU_ARENT_BUYER_OF_THIS_SPECIALTY",
        fallback: "You cannot obtain another players' special trade items.",
    },
    ErrorRow {
        code: 0x1865,
        shown: Shown::Line,
        key: "UIIT_MSG_STRGERR_CANT_DEAL_SPECIALTY_SINCE_TOO_FAR_FROM_CART",
        fallback: "Cannot trade special products because you are too far from your transport.",
    },
    ErrorRow {
        code: 0x1866,
        shown: Shown::Line,
        key: "UIIT_MSG_STRGERR_ALL_JOB_ACTIVATION_PROHIBITED",
        fallback: "You are in penalty status, so you cannot activate the job till you pay the penalty.",
    },
    ErrorRow {
        code: 0x1867,
        shown: Shown::Line,
        key: "UIIT_MSG_STRGERR_CAN_ACTIVATE_ROBBER_ONLY",
        fallback: "Can activate thief job only because you are in the wanted status.",
    },
    ErrorRow {
        code: 0x1868,
        shown: Shown::Line,
        key: "UIIT_MSG_STRGERR_DEALER_DONT_TREAT_STOLEN_ITEM",
        fallback: "Cannot trade the stolen goods at the special products shop. They can only be traded at the swag shop.",
    },
    ErrorRow {
        code: 0x186A,
        shown: Shown::Line,
        key: "UIIT_MSG_STRGERR_ONLY_ROBBER_CAN_USE_THIS_ITEM",
        fallback: "The selected item can be used only by a thief.",
    },
    ErrorRow {
        code: 0x186B,
        shown: Shown::Line,
        key: "UIIT_MSG_STRGERR_CANT_OPERATE_REQUESTED_JOB_DURING_LOGOUT",
        fallback: "Cannot be performed during logout countdown.",
    },
    ErrorRow {
        code: 0x186C,
        shown: Shown::Both,
        key: "UIIT_MSG_STRGERR_HIGHER_LEVEL_REQUIRED_TO_USE_THISITEM",
        fallback: "The selected item is unusable because your character's level is too low.",
    },
    ErrorRow {
        code: 0x186D,
        shown: Shown::Line,
        key: "UIIT_MSG_STRGERR_CANT_DROP_EQUIPED_ITEM_DIRECTLY",
        fallback: "Cannot drop the equipped item.",
    },
    ErrorRow {
        code: 0x186E,
        shown: Shown::Line,
        key: "UIIT_MSG_STRGERR_CANT_PICK_ITEM_WHILE_TELEPORT_WORK",
        fallback: "Cannot obtain the dropped special items after using returning scroll to thief town.",
    },
    ErrorRow {
        code: 0x186F,
        shown: Shown::Line,
        key: "UIIT_MSG_STRGERR_ROBBER_CANT_PICK_HIS_ITEM",
        fallback: "Cannot obtain the items that you bought in the thief status.",
    },
    ErrorRow {
        code: 0x1870,
        shown: Shown::Both,
        key: "UIIT_MSG_STRGERR_WAIT_FOR_JOBITEM_DETACH_COMPLETE",
        fallback: "Cannot equip any job item for 10 minuites after unequipping it.",
    },
    ErrorRow {
        code: 0x1871,
        shown: Shown::Notice,
        key: "UIIT_MSG_CANNOT_BE_USED_ITEM_CART",
        fallback: "Cannot use without a transport.",
    },
    ErrorRow {
        code: 0x1872,
        shown: Shown::Both,
        key: "UIIT_MSG_STRGERR_POSSESSION_LIMIT_EXCEEDED",
        fallback: "Cannot have more than the number limit.",
    },
    ErrorRow {
        code: 0x1873,
        shown: Shown::Line,
        key: "UIIT_MSG_STRGERR_TO_USE_ITEM_TARGET_MUSTBE_SELECTED",
        fallback: "Cannot find target.",
    },
    ErrorRow {
        code: 0x1874,
        shown: Shown::Line,
        key: "UIIT_MSG_STRGERR_CANNOT_BE_PICKED_AT_QUEST_ACHIEVE_CONDITION",
        fallback: "Cannot collect quest items anymore since requirements for completion have been met.",
    },
    ErrorRow {
        code: 0x1875,
        shown: Shown::Both,
        key: "UIIT_MSG_STRGERR_MURDERER_CANT_USE_PORTAL_SCROLL",
        fallback: "Cannot use return scroll with murderer status.",
    },
    ErrorRow {
        code: 0x1876,
        shown: Shown::Both,
        key: "UIIT_MSG_STRGERR_MURDERER_CANT_SUMMON_VEHICLE",
        fallback: "Cannot use a transport with murderer status.",
    },
    ErrorRow {
        code: 0x1878,
        shown: Shown::Both,
        key: "UIIT_MSG_COS_CAN_NOT_CREATE_BATTLE",
        fallback: "Cannot summon a vehicle or a pet to move or transport for 20 seconds after the end of combat.",
    },
    ErrorRow {
        code: 0x1879,
        shown: Shown::Both,
        key: "UIIT_MSG_COS_CREATE_DUNGEON",
        fallback: "Cannot summon a vehicle to move or transport in the dungeon.",
    },
    ErrorRow {
        code: 0x187A,
        shown: Shown::Both,
        key: "UIIT_MSG_COSPETERR_CANT_USEITEM",
        fallback: "The item cannot be used at the moment.",
    },
    ErrorRow {
        code: 0x1880,
        shown: Shown::Both,
        key: "UIIT_MSG_STRGERR_NOT_ENOUGH_SILK_TO_BUY_ITEM",
        fallback: "This purchase cannot complete due to insufficient silks.",
    },
    ErrorRow {
        code: 0x1882,
        shown: Shown::Line,
        key: "UIIT_MSG_STRGERR_CANT_MUTATE_EQUIPED_ITEM",
        fallback: "It is unusable on the equipped item.",
    },
    ErrorRow {
        code: 0x1885,
        shown: Shown::Line,
        key: "UIIT_MSG_STRGERR_CANT_FIND_LAST_TELEPOS",
        fallback: "Cannot find the place where you selected as recall point.",
    },
    ErrorRow {
        code: 0x1886,
        shown: Shown::Line,
        key: "UIIT_MSG_STRGERR_CANT_FIND_LAST_DIEDPOS",
        fallback: "Cannot find the place where you died.",
    },
    ErrorRow {
        code: 0x1887,
        shown: Shown::Line,
        key: "UIIT_MSG_STRGERR_ONLY_THE_DEAD_CAN_USE_RESURRECT_SCROLL",
        fallback: "Can use it only in the state of death.",
    },
    ErrorRow {
        code: 0x1888,
        shown: Shown::Line,
        key: "UIIT_MSG_STRGERR_THERE_IS_NO_ITEM_TO_REPAIR",
        fallback: "No item needs repairing.",
    },
    ErrorRow {
        code: 0x1889,
        shown: Shown::Line,
        key: "UIIT_SKILL_USE_FAIL_CHAR_DEAD",
        fallback: "Cannot the use selected item while dead.",
    },
    ErrorRow {
        code: 0x1892,
        shown: Shown::Line,
        key: "UIIT_MSG_CHAR_SKIN_ERR_ARMOR",
        fallback: "To transgend your character, you must first unarm and empty your equipment and extended equipment slots(avatar slots).",
    },
    ErrorRow {
        code: 0x1893,
        shown: Shown::Line,
        key: "UIIT_MSG_STRGERR_MAX_TRADING_LIMIT_EXCEEDED",
        fallback: "Can only buy up to trade level 3 of special products on the current server.",
    },
    ErrorRow {
        code: 0x1894,
        shown: Shown::Line,
        key: "UIIT_SKILL_USE_FAIL_OVERLAP",
        fallback: "The selected item cannot be used together or the skill is already in use.",
    },
    ErrorRow {
        code: 0x1895,
        shown: Shown::Line,
        key: "UIIT_MSG_STRGERR_ROBBER_CANT_SUMMON_CART_IN_TOWN",
        fallback: "A thief cannot recall transport in the town.",
    },
    ErrorRow {
        code: 0x189D,
        shown: Shown::Line,
        key: "UIIT_MSG_CANT_STRIP_TIME_COS_RECALL",
        fallback: "During this restricted time, transport cannot be used.",
    },
    ErrorRow {
        code: 0x189E,
        shown: Shown::Line,
        key: "UIIT_MSG_JOBITEM_WEAR_ERR_NOJOB",
        fallback: "Must join the corresponding job league to equip job items.",
    },
    ErrorRow {
        code: 0x189F,
        shown: Shown::Line,
        key: "UIIT_MSG_JOBITEM_WEAR_ERR_NOALIAS",
        fallback: "Can equip the job item after creating alias.",
    },
    ErrorRow {
        code: 0x18A0,
        shown: Shown::Line,
        key: "UIIT_MSG_JOBITEM_WEAR_ERR_PARTY",
        fallback: "Cannot equip/unequip job items during the party.",
    },
    ErrorRow {
        code: 0x18A1,
        shown: Shown::Line,
        key: "UIIT_MSG_JOBITEM_WEAR_ERR_CHAO",
        fallback: "Murderer status users cannot equip job items.",
    },
    ErrorRow {
        code: 0x18A2,
        shown: Shown::Line,
        key: "UIIT_MSG_JOBITEM_WEAR_ERR_NOPOSITION",
        fallback: "Can equip/unequip job item only in towns.",
    },
    ErrorRow {
        code: 0x18A3,
        shown: Shown::Line,
        key: "UIIT_MSG_JOBITEM_WEAR_ERR_WEARLIMIT",
        fallback: "Cannot equip job item.",
    },
    ErrorRow {
        code: 0x18A4,
        shown: Shown::Both,
        key: "UIIT_MSG_COS_STATE_IS_NOT_SUMMONABLE",
        fallback: "Cannot summon because the period of summon item has expired, or pet of the summon item is dead.",
    },
    ErrorRow {
        code: 0x18A5,
        shown: Shown::Both,
        key: "UIIT_MSG_COSPETERR_CANT_PETSUM_HIGHLEVEL",
        fallback: "Cannot summon a pet because its lvl is higher than yours.",
    },
    ErrorRow {
        code: 0x18A9,
        shown: Shown::Both,
        key: "UIIT_MSG_COS_CANT_SUMMON_DUPLICATE_PETTYPE",
        fallback: "Same type of summon items cannot be used.",
    },
    ErrorRow {
        code: 0x18AA,
        shown: Shown::Both,
        key: "UIIT_MSG_SILKMALL_SOLDOUT_ITEM",
        fallback: "Already sold out",
    },
    ErrorRow {
        code: 0x18AD,
        shown: Shown::Line,
        key: "UIIT_MGS_ERR_FRPVP_DURING_CHANGE",
        fallback: "Cannot take this action while entering/exiting Free PvP mode.",
    },
    ErrorRow {
        code: 0x18AF,
        shown: Shown::Line,
        key: "UIIT_MSG_SPECIALTY_ERR_NOTSELL",
        fallback: "At the moment there is no selling of bargain priced special goods.",
    },
    ErrorRow {
        code: 0x18B0,
        shown: Shown::Line,
        key: "UIIT_MSG_SPECIALTY_ERR_QUEST_NOTCOMPLETE",
        fallback: "Have not completed trade related quest.",
    },
    ErrorRow {
        code: 0x18B1,
        shown: Shown::Both,
        key: "UIIT_MSG_COSPETERR_CANT_MOVETO_SUMITEM",
        fallback: "The item cannot be stored in the pet's inventory.",
    },
    ErrorRow {
        code: 0x18B2,
        shown: Shown::Both,
        key: "UIIT_MSG_COSPETERR_CANT_MOVETO_CHEST2",
        fallback: "Summon item cannot be stored at storage because pet is summoned.",
    },
    ErrorRow {
        code: 0x18B3,
        shown: Shown::Both,
        key: "UIIT_MSG_COSPETERR_HGPFULL_NODRINK",
        fallback: "HGP recovery potion cannot be used because the pet is not hungry.",
    },
    ErrorRow {
        code: 0x18B6,
        shown: Shown::Both,
        key: "UIIT_MSG_COSPETERR_CANT_TRADE",
        fallback: "Summon item cannot be traded because pet is summoned.",
    },
    ErrorRow {
        code: 0x18B7,
        shown: Shown::Both,
        key: "UIIT_MSG_COSPETERR_CANT_SELL_ACTIVATED_COSITEM",
        fallback: "Summon item cannot be sold because pet is summoned.",
    },
    ErrorRow {
        code: 0x18B8,
        shown: Shown::Line,
        key: "UIIT_MSG_STRGERR_CANNOT_BE_USED",
        fallback: "The selected item is unusable.",
    },
    ErrorRow {
        code: 0x18BB,
        shown: Shown::Both,
        key: "UIIT_MSG_GUILD_ITEM_RIGHT_LIMIT",
        fallback: "You are not qualified to use the item.",
    },
    ErrorRow {
        code: 0x18BC,
        shown: Shown::Both,
        key: "UIIT_MSG_GUILD_ITEM_RIGHT_LIMIT",
        fallback: "You are not qualified to use the item.",
    },
    ErrorRow {
        code: 0x18BD,
        shown: Shown::Line,
        key: "UIIT_MSG_UNION_NOT_ERROR",
        fallback: "The command cannot be carried out because you are not under union state.",
    },
    ErrorRow {
        code: 0x18BF,
        shown: Shown::Line,
        key: "UIIT_MSG_STRGERR_WAIT_FOR_REUSE_DELAY",
        fallback: "Still have time to reuse the item.",
    },
    ErrorRow {
        code: 0x18C1,
        shown: Shown::Line,
        key: "UIIT_MSG_GUILD_RECALL_ERROR",
        fallback:
            "Currently guild member recall will not work, or guild members are unable to return.",
    },
    ErrorRow {
        code: 0x18C2,
        shown: Shown::Line,
        key: "UIIT_MSG_GUILD_RECALL_ERROR",
        fallback:
            "Currently guild member recall will not work, or guild members are unable to return.",
    },
    ErrorRow {
        code: 0x18C4,
        shown: Shown::Line,
        key: "UIIT_MSG_GUILD_STORE_BUY_LIMIT",
        fallback: "You are not qualified to purchase the item.",
    },
    ErrorRow {
        code: 0x18C5,
        shown: Shown::Line,
        key: "UIIT_MSG_GUILD_LACK_GP",
        fallback: "Item cannot be purchased due to lack of guild points.",
    },
    ErrorRow {
        code: 0x18C7,
        shown: Shown::Both,
        key: "UIIT_MSG_GUILD_RECALL_LIMIT",
        fallback: "Guild member recall scroll can only be used at towns.",
    },
    ErrorRow {
        code: 0x18C8,
        shown: Shown::Line,
        key: "UIIT_MSG_GUILD_SOLDIER_FREEPK_ERROR",
        fallback: "Guild mercenary cannot be summoned when equipping a PvP Suit.",
    },
    ErrorRow {
        code: 0x18C9,
        shown: Shown::Line,
        key: "UIIT_MSG_GUILD_SOLDIER_SAME_SUMMON_LIMIT",
        fallback: "A different mercenary cannot be summoned at the moment because a guild mercenary has already been summoned.",
    },
    ErrorRow {
        code: 0x18CA,
        shown: Shown::Line,
        key: "UIIT_MSG_JOBITEM_WEAR_ERR_RIDE",
        fallback: "When using transport/movement methods you cannot equip/unequip job items.",
    },
    ErrorRow {
        code: 0x18CB,
        shown: Shown::Line,
        key: "UIIT_MSG_GUILD_SOLDIER_NOT_RIGHT",
        fallback: "You do not have the authority to purchase or use.",
    },
    ErrorRow {
        code: 0x18D1,
        shown: Shown::Line,
        key: "UIIT_MSG_SPECIALTY_ERR_TRADESHOP",
        fallback: "You cannot purchase bargain priced special goods because 10 minutes have not passed since the purchase of bargain priced special goods.",
    },
    ErrorRow {
        code: 0x18D2,
        shown: Shown::Line,
        key: "UIIT_MSG_GUILD_SOLDIER_RACE_DIFFERENT",
        fallback: "Only guild mercenaries the same race as guild master can be summoned.",
    },
    ErrorRow {
        code: 0x18D3,
        shown: Shown::Line,
        key: "UIIT_MSG_ERROR_RE_BUY_OBJECT_CANT",
        fallback: "This item cannot be repurchased.",
    },
    ErrorRow {
        code: 0x18D4,
        shown: Shown::Line,
        key: "UIIT_MSG_TC_LACK_HONOR_POINT",
        fallback: "Selected item cannot be purchased due to insufficient amount of honor points.",
    },
    ErrorRow {
        code: 0x18D6,
        shown: Shown::Line,
        key: "UIIT_MSG_FORT_NOT_USE_ITEM",
        fallback: "You are not allowed to use the items.",
    },
    ErrorRow {
        code: 0x18D7,
        shown: Shown::Line,
        key: "UIIT_MSG_FORT_NOT_USE_ITEM",
        fallback: "You are not allowed to use the items.",
    },
    ErrorRow {
        code: 0x18D8,
        shown: Shown::Line,
        key: "UIIT_MSG_FORT_NOT_USE_ITEM",
        fallback: "You are not allowed to use the items.",
    },
    ErrorRow {
        code: 0x18D9,
        shown: Shown::Line,
        key: "UIIT_MSG_FORT_NOT_USE_ITEM",
        fallback: "You are not allowed to use the items.",
    },
    ErrorRow {
        code: 0x18DA,
        shown: Shown::Line,
        key: "UIIT_MSG_STRGERR_PARTY_INVENTORY_FULL",
        fallback: "Inventory slot of the target to be distributed to is full, thus item distribution has failed.",
    },
    ErrorRow {
        code: 0x18E0,
        shown: Shown::Line,
        key: "UIIT_STT_FORT_ITEMUSE_ERROR_POSITION",
        fallback: "You don't have a position to use the items.",
    },
    ErrorRow {
        code: 0x18E1,
        shown: Shown::Line,
        key: "UIIT_STT_FORT_ITEMUSE_ERROR_FORTIN",
        fallback: "The items are available only within the fortress.",
    },
    ErrorRow {
        code: 0x18E2,
        shown: Shown::Line,
        key: "UIIT_STT_FORT_ITEMUSE_ERROR_FORTPERIOD",
        fallback: "The items can be used only during the fortress war.",
    },
    ErrorRow {
        code: 0x18E3,
        shown: Shown::Line,
        key: "UIIT_STT_FORT_ITEMUSE_ERROR_ONLY_ATTGUILD",
        fallback: "Defending guild is not allowed to use this item.",
    },
    ErrorRow {
        code: 0x18E4,
        shown: Shown::Line,
        key: "UIIT_STT_FORT_ITEMUSE_ERROR_ONLY_DEFENGUILD",
        fallback: "Siege guild is not allowed to use this item.",
    },
    ErrorRow {
        code: 0x18E5,
        shown: Shown::Line,
        key: "UIIT_MSG_FORT_POSITION_GRANT_FAIL_05",
        fallback: "You don't own any fortress.",
    },
    ErrorRow {
        code: 0x18E6,
        shown: Shown::Line,
        key: "UIIT_MSG_GUILDERR_PERMISSION_DENIED",
        fallback: "You are not authorized.",
    },
    ErrorRow {
        code: 0x18E7,
        shown: Shown::Line,
        key: "UIIT_MSG_GUILDERR_PERMISSION_DENIED",
        fallback: "You are not authorized.",
    },
    ErrorRow {
        code: 0x18E8,
        shown: Shown::Line,
        key: "UIIT_MSG_FORT_STRUCTURE_ACTION_ERROR_NOTBUILD",
        fallback: "You are not allowed to install more structures.",
    },
    ErrorRow {
        code: 0x18EA,
        shown: Shown::Line,
        key: "UIIT_MSG_FORT_NOT_USE_ITEM",
        fallback: "You are not allowed to use the items.",
    },
    ErrorRow {
        code: 0x18EB,
        shown: Shown::Line,
        key: "UIIT_MSG_FORT_ITEMUSE_ERR_NOTPORTAL",
        fallback:
            "It is not allowed to use any return scroll within the fortress during the fortress war.",
    },
    ErrorRow {
        code: 0x18EC,
        shown: Shown::Line,
        key: "UIIT_SKILL_USE_FAIL_WRONGTARGET",
        fallback: "Invalid target",
    },
    ErrorRow {
        code: 0x18ED,
        shown: Shown::Line,
        key: "UIIT_SKILL_USE_FAIL_WRONGTARGET",
        fallback: "Invalid target",
    },
    ErrorRow {
        code: 0x18EE,
        shown: Shown::Line,
        key: "UIIT_MSG_FORT_SCROLL_FAIL",
        fallback: "Unable to summon during fortress war.",
    },
    ErrorRow {
        code: 0x18EF,
        shown: Shown::Line,
        key: "UIIT_MSG_FORT_ITEMUSE_ERR_NUMLIMIT",
        fallback: "You are not allowed to assign the guards and the obstacles exceeding the defined quota.",
    },
    ErrorRow {
        code: 0x18F1,
        shown: Shown::Line,
        key: "UIIT_MSG_FORT_STRUCTURE_ACTION_ERROR_ALREADY_BUILD",
        fallback: "The structure has already been installed.",
    },
    ErrorRow {
        code: 0x18F4,
        shown: Shown::Line,
        key: "UIIT_MSG_FORT_NOT_USE_ITEM",
        fallback: "You are not allowed to use the items.",
    },
    ErrorRow {
        code: 0x18F5,
        shown: Shown::Line,
        key: "UIIT_MSG_ITEM_USE_REVERSE_PORTAL_RETRUN_TO_INS",
        fallback: "Unable to use that item at this area.",
    },
    ErrorRow {
        code: 0x18F8,
        shown: Shown::Line,
        key: "UIIT_MSG_NASRUN_EXTENSION_ITEM_USE_AFTER_AWAKE",
        fallback: "You can wear devil's spirit, after awaken.",
    },
    ErrorRow {
        code: 0x18F9,
        shown: Shown::Line,
        key: "UIIT_MSG_NASRUN_NOT_AWAKE_WEAR_ERROR",
        fallback: "If Devil's spirit's awaken period is passed or not awaken, you can not wear it.",
    },
    ErrorRow {
        code: 0x18FA,
        shown: Shown::Both,
        key: SPIRIT_IS_AWAKE.0,
        fallback: SPIRIT_IS_AWAKE.1,
    },
    ErrorRow {
        code: 0x18FE,
        shown: Shown::Line,
        key: "UIIT_STT_STORAGE_EXPANSION_USE_ERORR",
        fallback: "Limit is reached, unable to use it.",
    },
];

/// A devil's spirit that is awake goes neither into a trade nor into a stall.
const SPIRIT_IS_AWAKE: (&str, &str) = (
    "UIIT_CTL_NASRUN_NOT_TRADE",
    "You can't trade Devil's Spirit during awaken period. Try again when the awaken period is \
     finished.",
);

/// What two codes of [`INTERACTION`] are told with, for a gate that wants a key and no suit.
const NOT_TO_THE_ROC: &str =
    "Either, wearing Job suit, missing Key of bloodline, or not met the require level.";

/// Category 13 — an NPC interaction refused: a teleport (0x705A), a repair
/// (0x703E) and their kin, the question of the war for the shrines (0xB4DF) that an NPC of
/// the other side refuses, who of a party can be called into a part of the Forgotten World
/// (0xB519), and the yes to such a call (0xB51C). The rows are the codes with a text that the
/// original server answers these with; their other codes (1, 2, 3, 5, `0x1C09`,
/// `0x1C0F`) have none in the original either. The row `0x1C17` is a job request that
/// a quest blocks [F OpenVSRO, e404152d5].
const INTERACTION: &[ErrorRow] = &[
    ErrorRow {
        code: 0x0000,
        shown: Shown::Both,
        key: "UIIT_STT_ERR_COMMON_INVALID_TARGET",
        fallback: "Invalid object",
    },
    ErrorRow {
        code: 0x0004,
        shown: Shown::Line,
        key: "UIIT_MSG_INTERACTION_FAIL_TOO_FAR",
        fallback: "The object is too far.",
    },
    ErrorRow {
        code: 0x1C07,
        shown: Shown::Both,
        key: "UIIT_MSG_INTERACTION_FAIL_NOT_ENOUGH_MONEY",
        fallback: "Not enough gold",
    },
    ErrorRow {
        code: 0x1C0B,
        shown: Shown::Both,
        key: "UIIT_MSG_INTERACTION_FAIL_IM_BUSY",
        fallback: "User is on other business.",
    },
    ErrorRow {
        code: 0x1C10,
        shown: Shown::Both,
        key: "UIIT_MSG_INTERACTION_FAIL_CANT_USE_TELEPORT_WITH_TRADECART",
        fallback: "Cannot teleport while utilizing a transport.",
    },
    ErrorRow {
        code: 0x1C11,
        shown: Shown::Both,
        key: "UIIT_MSG_INTERACTION_FAIL_CANNOT_BE_REPAIRED",
        fallback: "The selected item is unrepairable.",
    },
    ErrorRow {
        code: 0x1C12,
        shown: Shown::Both,
        key: "UIIT_MSG_INTERACTION_FAIL_CANNOT_BE_REVIVED",
        fallback: "The selected item is unreproducable.",
    },
    ErrorRow {
        code: 0x1C13,
        shown: Shown::Both,
        key: "UIIT_MSG_INTERACTION_FAIL_TOO_FAR_FROM_TRADECART",
        fallback: "Cannot use a riverside ferry. Too far from the dock.",
    },
    ErrorRow {
        code: 0x1C14,
        shown: Shown::Both,
        key: "UIIT_MSG_INTERACTION_FAIL_TELESCROLL_ALREADY_WORKING",
        fallback: "Cannot choose another teleport method because you are now being teleported.",
    },
    ErrorRow {
        code: 0x1C15,
        shown: Shown::Both,
        key: "UIIT_MSG_INTERACTION_FAIL_OUT_OF_REQUIRED_LEVEL_FOR_TELEPORT",
        fallback: "Cannot transport because your level is too low.",
    },
    ErrorRow {
        code: 0x1C16,
        shown: Shown::Both,
        key: "UIIT_MSG_INTERACTION_FAIL_MURDERER_CAN_USE_PORTAL_STRUCTURE",
        fallback: "Cannot teleport through the dimensional gate with murderer status.",
    },
    ErrorRow {
        code: 0x1C17,
        shown: Shown::Both,
        key: "UIIT_MSG_INTERACTION_FAIL__REQUESTED_JOB_BLOCKED_BY_QUEST",
        fallback: "The requested order cannot be carried out.",
    },
    ErrorRow {
        code: 0x1C18,
        shown: Shown::Both,
        key: "UIIT_INTERACTION_FAIL_ONLY_ROBBER_CAN_TELEPORT_TO_THIEFDEN",
        fallback: "Only players with the thief job or no job at all can be teleported to the thieves' town.",
    },
    ErrorRow {
        code: 0x1C1A,
        shown: Shown::Both,
        key: "UIIT_MSG_FORT_ENTRANCE_FORTRESS_FAIL_01",
        fallback: "It is not allowed to enter the fortress wearing the uniform indicating your job.",
    },
    ErrorRow {
        code: 0x1C1B,
        shown: Shown::Both,
        key: "UIIT_MSG_FORT_PORTALSTONE_FAIL_04",
        fallback: "There are too many people inside the fortress, so you can't enter. Retry later.",
    },
    ErrorRow {
        code: 0x1C1C,
        shown: Shown::Both,
        key: "UIIT_MSG_FORT_ENTRANCE_FORTRESS_FAIL_02",
        fallback: "The fortress-owning guild member or the guild members applied for the fortress war are only allowed to enter the fortress during the fortress war.",
    },
    ErrorRow {
        code: 0x1C1E,
        shown: Shown::Both,
        key: "UIIT_MSG_FORT_ETC_ERR_CANT_ENTER_5MINBEFORE",
        fallback: "It is allowed to enter the fortress five minutes after temporarily occupying the fortress.",
    },
    ErrorRow {
        code: 0x1C20,
        shown: Shown::Both,
        key: "UIIT_MSG_NEWBIE_RETURN_LV20_OVER",
        fallback: "Cannot use because your level is over 20.",
    },
    ErrorRow {
        code: 0x1C21,
        shown: Shown::Both,
        key: "UIIT_MSG_NEWBIE_RETURN_ERROR",
        fallback: "Cannot reverse return because you have not returned or died.",
    },
    ErrorRow {
        code: 0x1C23,
        shown: Shown::Both,
        key: "UIIT_MSG_QUEST_ROC_CANNOT_ENTRANCE",
        fallback: NOT_TO_THE_ROC,
    },
    ErrorRow {
        code: 0x1C24,
        shown: Shown::Both,
        key: "UIIT_MSG_QUEST_ROC_CANNOT_ENTRANCE",
        fallback: NOT_TO_THE_ROC,
    },
    ErrorRow {
        code: 0x1C25,
        shown: Shown::Both,
        key: "UIIT_MSG_INTERACTION_FAIL_OUT_OF_REQUIRED_NUMBER_FOR_TELEPORT",
        fallback: "Max number is reached therefore unable to enter.",
    },
    ErrorRow {
        code: 0x1C26,
        shown: Shown::Line,
        key: "UIIT_MSG_EGYPT_MENU_ERROR_UNIONMEMBER",
        fallback: "Only members are able to use this.",
    },
    ErrorRow {
        code: 0x1C2B,
        shown: Shown::Line,
        key: "UIIT_MSG_FLAGWAR_GAME_JOB_NOT_ENTER",
        fallback: "Cannot enter while in Free PvP mode or wearing Job outfit.",
    },
    ErrorRow {
        code: 0x1C2C,
        shown: Shown::Line,
        key: "UIIT_MSG_EGYPT_SHRINE_ENTRANCE_CONDITION_ERROR_01",
        fallback: "Unable to move. Level requirement does not match.",
    },
    ErrorRow {
        code: 0x1C2D,
        shown: Shown::Line,
        key: "UIIT_MSG_EGYPT_SHRINE_ENTRANCE_CONDITION_ERROR_04",
        fallback: "Team ratio does not match. Therefore unable to move.",
    },
    ErrorRow {
        code: 0x1C2E,
        shown: Shown::Line,
        key: "UIIT_MSG_EGYPT_SHRINE_ENTRANCE_CONDITION_ERROR_03",
        fallback: "Character is not wearing Job suit. Therefore unable to move.",
    },
    ErrorRow {
        code: 0x1C2F,
        shown: Shown::Line,
        key: "UIIT_MSG_EGYPT_SHRINE_ENTRANCE_CONDITION_ERROR_02",
        fallback: "Has no right to move on.",
    },
    ErrorRow {
        code: 0x1C30,
        shown: Shown::Line,
        key: "UIIT_MSG_INTERACTION_FAIL_CANT_USE_TELEPORT_WITH_RIDE",
        fallback: "Unable to use teleport while using COS.",
    },
    ErrorRow {
        code: 0x1C31,
        shown: Shown::Line,
        key: "UIIT_MSG_INSTANCEDUNGEON_ERROR_MSG_02",
        fallback:
            "You are already inside of instance dungeon. Therefore unable to enter other dungeon.",
    },
    ErrorRow {
        code: 0x1C32,
        shown: Shown::Line,
        key: "UIIT_MGS_ERR_GOD_LIMIT_TIME",
        fallback: "Unable to enter instance dungeon, because re-entering time limit is not over.",
    },
    ErrorRow {
        code: 0x1C33,
        shown: Shown::Line,
        key: "UIIT_MGS_ERR_GOD_TELEPORT_HOLE_NOT_PARTY",
        fallback: "Dimensions Holes can only be used in a party.",
    },
    ErrorRow {
        code: 0x1C34,
        shown: Shown::Line,
        key: "UIIT_MSG_PARTYMATCH_RECORD_ERROR_PARTYLEADER",
        fallback: "Only party leader has this option.",
    },
];

/// Category 30 — a request to the NPC of a fortress refused, by 0xB05E. The rows are the codes of
/// the application for the war, of the tax, of the gates, of what is built and taken down and of
/// the cave; the codes of the other requests come with them.
/// The original's server refuses a request that went to the wrong official with 0x283A, which
/// the original's client has no text for [F OpenVSRO, e404152d5].
const FORTRESS: &[ErrorRow] = &[
    ErrorRow {
        code: 0x0003,
        shown: Shown::Line,
        key: "UIIT_MSG_STRGERR_INVALID_TARGET",
        fallback: "Cannot find target",
    },
    ErrorRow {
        code: 0x2806,
        shown: Shown::Line,
        key: "UIIT_MSG_FORT_POSITION_GRANT_FAIL_05",
        fallback: "You don't own any fortress.",
    },
    ErrorRow {
        code: 0x2807,
        shown: Shown::Line,
        key: "UIIT_MSG_FORT_ETC_ERROR_ONLYGUILDMASTER_ACTION",
        fallback: "The action is allowed to the chief of the guild only.",
    },
    ErrorRow {
        code: 0x2808,
        shown: Shown::Line,
        key: "UIIT_MSG_FORT_MANAGER_TAX_ERROR_01",
        fallback: "Business relevant to tax is not allowed in this period.",
    },
    ErrorRow {
        code: 0x2809,
        shown: Shown::Line,
        key: "UIIT_MSG_FORT_MANAGER_EMPLOY_DUPLICATE",
        fallback: "The NPC has already been employed.",
    },
    ErrorRow {
        code: 0x280B,
        shown: Shown::Line,
        key: "UIIT_MSG_FORT_ETC_ERROR_NOTJOINGUILD",
        fallback: "You haven't joined the guild.",
    },
    ErrorRow {
        code: 0x280C,
        shown: Shown::Line,
        key: "UIIT_MSG_FORT_ETC_ERROR_TOOLESSGUILDLV",
        fallback: "The guild level is insufficient.",
    },
    ErrorRow {
        code: 0x280D,
        shown: Shown::Line,
        key: "UIIT_MSG_FORT_ETC_ERROR_TOOLESSGUILDMB",
        fallback: "Number of the guild member is insufficient.",
    },
    ErrorRow {
        code: 0x280F,
        shown: Shown::Line,
        key: "UIIT_MSG_INTERACTION_FAIL_NOT_ENOUGH_MONEY",
        fallback: "Not enough gold",
    },
    ErrorRow {
        code: 0x2810,
        shown: Shown::Line,
        key: "UIIT_MSG_FORT_OFFICIAL_FORTWAR_APPLY_ERROR_03",
        fallback: "You have already applied for the fortress war.",
    },
    ErrorRow {
        code: 0x2811,
        shown: Shown::Line,
        key: "UIIT_MSG_FORT_ETC_ERROR_ALREADYPOSSESSFORT",
        fallback: "The guild member owns a fortress.",
    },
    ErrorRow {
        code: 0x2812,
        shown: Shown::Line,
        key: "UIIT_MSG_FORT_ETC_ERROR_WRONGALLIANCE",
        fallback: "Wrong alliance relation",
    },
    ErrorRow {
        code: 0x2814,
        shown: Shown::Line,
        key: "UIIT_MSG_FORT_OFFICIAL_FORTWAR_APPLY_ERROR_02",
        fallback: "It is not the period for application for fortress war.",
    },
    ErrorRow {
        code: 0x2815,
        shown: Shown::Line,
        key: "UIIT_MSG_FORT_MANAGER_TAX_ERROR_02",
        fallback: "Incorrect tax rate",
    },
    ErrorRow {
        code: 0x2838,
        shown: Shown::Line,
        key: "UIIT_MSG_FORT_MANAGER_TAX_ERROR_03",
        fallback: "You are not allowed to change the tax rate to an identical rate.",
    },
    ErrorRow {
        code: 0x2813,
        shown: Shown::Line,
        key: "UIIT_MSG_FORT_OFFICIAL_FORTWAR_APPLY_ERROR_01",
        fallback: "There is no data of application for fortress war.",
    },
    ErrorRow {
        code: 0x2827,
        shown: Shown::Line,
        key: "UIIT_MSG_FORT_STRUCTURE_ACTION_ERROR_02",
        fallback: "You are not allowed to operate the structures.",
    },
    ErrorRow {
        code: 0x2828,
        shown: Shown::Line,
        key: "UIIT_MSG_FORT_STRUCTURE_ACTION_ERROR_02",
        fallback: "You are not allowed to operate the structures.",
    },
    ErrorRow {
        code: 0x283C,
        shown: Shown::Line,
        key: "UIIT_MSG_FORT_STRUCTURE_ACTION_ERROR_02",
        fallback: "You are not allowed to operate the structures.",
    },
    ErrorRow {
        code: 0x2829,
        shown: Shown::Line,
        key: "UIIT_MSG_FORT_STRUCTURE_ACTION_ERROR_03",
        fallback: "The structure is not available of targeting.",
    },
    ErrorRow {
        code: 0x282A,
        shown: Shown::Line,
        key: "UIIT_MSG_FORT_STRUCTURE_ACTION_ERROR_04",
        fallback: "The behaviors are allowed to the fortress flags and the guards only.",
    },
    ErrorRow {
        code: 0x282B,
        shown: Shown::Line,
        key: "UIIT_MSG_FORT_STRUCTURE_ACTION_ERROR_05",
        fallback: "The behaviors are allowed to the command post and the obstacles.",
    },
    ErrorRow {
        code: 0x282C,
        shown: Shown::Line,
        key: "UIIT_MSG_FORT_STRUCTURE_ACTION_ERROR_06",
        fallback: "The behavior is not allowed.",
    },
    ErrorRow {
        code: 0x282D,
        shown: Shown::Line,
        key: "UIIT_MSG_FORT_STRUCTURE_ACTION_ERROR_06",
        fallback: "The behavior is not allowed.",
    },
    ErrorRow {
        code: 0x282E,
        shown: Shown::Line,
        key: "UIIT_MSG_FORT_STRUCTURE_ACTION_ERROR_06",
        fallback: "The behavior is not allowed.",
    },
    ErrorRow {
        code: 0x282F,
        shown: Shown::Line,
        key: "UIIT_MSG_FORT_STRUCTURE_ACTION_ERROR_06",
        fallback: "The behavior is not allowed.",
    },
    ErrorRow {
        code: 0x2818,
        shown: Shown::Line,
        key: "UIIT_MSG_FORT_ETC_ERROR_WRONGACTION_FORTWAR",
        fallback: "The action is not allowed during the fortress war.",
    },
    ErrorRow {
        code: 0x280A,
        shown: Shown::Line,
        key: "UIIT_MSG_FORT_SMITH_PRODUCT_ERROR_01",
        fallback: "Production (training) of the items is already under progress.",
    },
    ErrorRow {
        code: 0x280E,
        shown: Shown::Line,
        key: "UIIT_MSG_ERROR_GUILD_LEVEL_UP_GP_DEFICIT",
        fallback: "Cannot promote the guild due to insufficient GP.",
    },
    ErrorRow {
        code: 0x2816,
        shown: Shown::Line,
        key: "UIIT_MSG_FORT_SMITH_PRODUCT_ERROR_02",
        fallback: "You applied too many number of the items for production/training.",
    },
    ErrorRow {
        code: 0x2817,
        shown: Shown::Line,
        key: "UIIT_MSG_GUILDERR_PERMISSION_DENIED",
        fallback: "You are not authorized.",
    },
    ErrorRow {
        code: 0x2819,
        shown: Shown::Line,
        key: "UIIT_MSG_FORT_SMITH_PRODUCT_ERROR_03",
        fallback: "There is no item under production.",
    },
    ErrorRow {
        code: 0x281A,
        shown: Shown::Line,
        key: "UIIT_MSG_FORT_SMITH_PRODUCT_ERROR_04",
        fallback: "Production of the item has not been completed.",
    },
    ErrorRow {
        code: 0x281B,
        shown: Shown::Line,
        key: "UIIT_MSG_FORT_SMITH_PRODUCT_ERROR_05",
        fallback: "You applied too many number of the items for acquiring.",
    },
    ErrorRow {
        code: 0x281C,
        shown: Shown::Line,
        key: "UIIT_MSG_STRGERR_INVENTORY_FULL",
        fallback: "The inventory is full.",
    },
    ErrorRow {
        code: 0x281D,
        shown: Shown::Line,
        key: "UIIT_MSG_FORT_SMITH_PRODUCT_ERROR_06",
        fallback: "You have failed to receive the items.",
    },
    ErrorRow {
        code: 0x281E,
        shown: Shown::Line,
        key: "UIIT_MSG_FORT_STRUCTURE_ACTION_ERROR_01",
        fallback: "It is not allowed to construct, repair and upgrade the structures.",
    },
    ErrorRow {
        code: 0x281F,
        shown: Shown::Line,
        key: "UIIT_MSG_FORT_STRUCTURE_ACTION_ERROR_01",
        fallback: "It is not allowed to construct, repair and upgrade the structures.",
    },
    ErrorRow {
        code: 0x2820,
        shown: Shown::Line,
        key: "UIIT_MSG_FORT_STRUCTURE_ACTION_ERROR_01",
        fallback: "It is not allowed to construct, repair and upgrade the structures.",
    },
    ErrorRow {
        code: 0x2821,
        shown: Shown::Line,
        key: "UIIT_MSG_FORT_STRUCTURE_ACTION_ERROR_01",
        fallback: "It is not allowed to construct, repair and upgrade the structures.",
    },
    ErrorRow {
        code: 0x2822,
        shown: Shown::Line,
        key: "UIIT_MSG_FORT_STRUCTURE_ACTION_ERROR_01",
        fallback: "It is not allowed to construct, repair and upgrade the structures.",
    },
    ErrorRow {
        code: 0x2823,
        shown: Shown::Line,
        key: "UIIT_MSG_FORT_STRUCTURE_ACTION_ERROR_01",
        fallback: "It is not allowed to construct, repair and upgrade the structures.",
    },
    ErrorRow {
        code: 0x2824,
        shown: Shown::Line,
        key: "UIIT_MSG_FORT_STRUCTURE_ACTION_ERROR_01",
        fallback: "It is not allowed to construct, repair and upgrade the structures.",
    },
    ErrorRow {
        code: 0x2825,
        shown: Shown::Line,
        key: "UIIT_MSG_FORT_STRUCTURE_ACTION_ERROR_01",
        fallback: "It is not allowed to construct, repair and upgrade the structures.",
    },
    ErrorRow {
        code: 0x2826,
        shown: Shown::Line,
        key: "UIIT_MSG_FORT_STRUCTURE_ACTION_ERROR_01",
        fallback: "It is not allowed to construct, repair and upgrade the structures.",
    },
    ErrorRow {
        code: 0x2831,
        shown: Shown::Line,
        key: "UIIT_MSG_FORT_STRUCTURE_ACTION_ERROR_01",
        fallback: "It is not allowed to construct, repair and upgrade the structures.",
    },
    ErrorRow {
        code: 0x2832,
        shown: Shown::Line,
        key: "UIIT_MSG_FORT_STRUCTURE_ACTION_ERROR_01",
        fallback: "It is not allowed to construct, repair and upgrade the structures.",
    },
    ErrorRow {
        code: 0x2830,
        shown: Shown::Line,
        key: "UIIT_MSG_FORT_BATTLEAIDE_REPAIR_FAIL",
        fallback: "You don't have enough money for repair.",
    },
    ErrorRow {
        code: 0x2833,
        shown: Shown::Line,
        key: "UIIT_MSG_GUILDERR_PERMISSION_DENIED",
        fallback: "You are not authorized.",
    },
    ErrorRow {
        code: 0x2834,
        shown: Shown::Line,
        key: "UIIT_MSG_FORT_BATTLEAIDE_UPGRADE_FAIL2",
        fallback: "Your level is not high enough for the application.",
    },
    ErrorRow {
        code: 0x2835,
        shown: Shown::Line,
        key: "UIIT_MSG_FORT_BATTLEAIDE_UPGRADE_FAIL",
        fallback: "You have paid insufficient upgrade charge.",
    },
    ErrorRow {
        code: 0x2836,
        shown: Shown::Line,
        key: "UIIT_MSG_FORT_BATTLEAIDE_UPGRADE_FAIL",
        fallback: "You have paid insufficient upgrade charge.",
    },
    ErrorRow {
        code: 0x2837,
        shown: Shown::Line,
        key: "UIIT_MSG_FORT_BATTLEAIDE_UPGRADE_FAIL3",
        fallback: "It is not allowed to upgrade the structures yet.",
    },
    ErrorRow {
        code: 0x2839,
        shown: Shown::Line,
        key: "UIIT_MSG_FORT_BATTLEAIDE_UPGRADE_FAIL4",
        fallback: "Upgrade is allowed only when the structures are in normal conditions.",
    },
    ErrorRow {
        code: 0x2842,
        shown: Shown::Line,
        key: "UIIT_MSG_FORTRESS_ERR_NOT_FOUND_DUNGEON",
        fallback: "The fortress instance dungeon information could not be found.",
    },
    ErrorRow {
        code: 0x2843,
        shown: Shown::Line,
        key: "UIIT_MSG_FORTRESS_ERR_CANT_CREATE_DUNGEON_BY_MAX_COUNT",
        fallback: "The Cave of Discipline can no longer be generated.",
    },
    ErrorRow {
        code: 0x2844,
        shown: Shown::Line,
        key: "UIIT_MSG_FORTRESS_ERR_ALREADY_CREATED_DUNGEON",
        fallback: "The Cave of Discipline has already been generated.",
    },
    ErrorRow {
        code: 0x2845,
        shown: Shown::Line,
        key: "UIIT_MSG_FORTRESS_ERR_FAILED_CREATE_DUNGEON",
        fallback: "You have failed to generate the Cave of Discipline.",
    },
    ErrorRow {
        code: 0x2846,
        shown: Shown::Line,
        key: "UIIT_MSG_FORTRESS_ERR_FAILED_ENTRY_DUNGEON",
        fallback: "You have failed to enter the Cave of Discipline.",
    },
    ErrorRow {
        code: 0x2847,
        shown: Shown::Line,
        key: "UIIT_MSG_FORTRESS_ERR_NOT_CREATED_DUNGEON",
        fallback: "The Cave of Discipline has not yet been generated.",
    },
    ErrorRow {
        code: 0x2848,
        shown: Shown::Line,
        key: "UIIT_MSG_FORTRESS_ERR_IMPOSSIBLE_ENTRY_DUNGEON",
        fallback: "Cannot enter the Cave of Discipline.",
    },
    ErrorRow {
        code: 0x2849,
        shown: Shown::Line,
        key: "UIIT_MSG_FORTRESS_ERR_IMPOSSIBLE_ENTRY_DUNGEON_BY_FULL",
        fallback: "The Cave of Discipline is full.",
    },
    ErrorRow {
        code: 0x284A,
        shown: Shown::Line,
        key: "UIIT_SKILL_USE_FAIL_TIMEDELAY_COOL_TIME",
        fallback: "Still have time to reuse the skill.",
    },
    ErrorRow {
        code: 0x284B,
        shown: Shown::Line,
        key: "UIIT_MSG_FORTRESS_ERR_NOT_CREATED_TIME_DUNGEON",
        fallback: "You cannot generate the Cave of Discipline at this time.",
    },
];

/// Category 31 — the way back to the fortress that the guild holds, refused by 0xB05D. The
/// refusal that a vSRO server gave to a probe, 1 [V capture, peer vSRO], has no text in the
/// original either.
const FORTRESS_RETURN: &[ErrorRow] = &[
    ErrorRow {
        code: 0x7C06,
        shown: Shown::Line,
        key: "UIIT_MSG_FORT_PORTALSTONE_FAIL_02",
        fallback: "Cannot return to the fortress wearing the uniform indicating your job.",
    },
    ErrorRow {
        code: 0x7C07,
        shown: Shown::Line,
        key: "UIIT_MSG_FORT_PORTALSTONE_FAIL_03",
        fallback: "Cannot return to the fortress if there is no occupied fortress.",
    },
    ErrorRow {
        code: 0x7C08,
        shown: Shown::Line,
        key: "UIIT_MSG_FORT_PORTALSTONE_FAIL_01",
        fallback: "Cannot to return to the fortress yet.",
    },
    ErrorRow {
        code: 0x7C09,
        shown: Shown::Line,
        key: "UIIT_MSG_FORT_STRUCTURE_ACTION_ERROR_06",
        fallback: "The behavior is not allowed.",
    },
];

/// Category 4 — a skill or attack refused, by the server's failed 0xB070 or by
/// the client's own checks before a cast goes out; the original raises both
/// through this category `[V original handler]`. The rows are the codes a vSRO
/// server refused actions with `[V capture, peer vSRO]`, the ones our cast gates
/// raise, and our own server's; their texts are the original's
/// `[F OpenVSRO, e404152d5]`. Cooldown (0x3005) is in the capture and has no text
/// in the original.
const SKILL_USE: &[ErrorRow] = &[
    ErrorRow {
        code: SKILL_NOT_ENOUGH_MP,
        shown: Shown::Notice,
        key: "UIIT_SKILL_USE_FAIL_NOTENOUGHMP",
        fallback: "Cannot use due to insufficient MP",
    },
    ErrorRow {
        code: 0x3006,
        shown: Shown::Line,
        key: "UIIT_SKILL_USE_FAIL_WRONGTARGET",
        fallback: "Invalid target",
    },
    ErrorRow {
        code: 0x3008,
        shown: Shown::Notice,
        key: "UIIT_SKILL_USE_FAIL_NOTENOUGHLEVEL",
        fallback: "Cannot use because your level is low",
    },
    ErrorRow {
        code: 0x300C,
        shown: Shown::Line,
        key: "UIIT_SKILL_USE_FAIL_OVERLAP",
        fallback: "The selected item cannot be used together or the skill is already in use.",
    },
    ErrorRow {
        code: SKILL_WRONG_WEAPON,
        shown: Shown::Notice,
        key: "UIIT_SKILL_USE_FAIL_WRONGWEAPON",
        fallback: "You wear equipment which prohibits you from using the selected skill.",
    },
    ErrorRow {
        code: 0x300E,
        shown: Shown::Notice,
        key: "UIIT_SKILL_USE_FAIL_RUNOUT_AMMO",
        fallback: "Insufficient arrows.",
    },
    ErrorRow {
        code: 0x300F,
        shown: Shown::Notice,
        key: "UIIT_SKILL_USE_FAIL_BROKEN_WEAPON",
        fallback: "Cannot attack because the weapon is broken",
    },
    ErrorRow {
        code: 0x3010,
        shown: Shown::Notice,
        key: "UIIT_SKILL_USE_FAIL_PATH_INTERRUPTED",
        fallback: "Cannot attack due to an obstacle.",
    },
    ErrorRow {
        code: SKILL_NO_TARGET,
        shown: Shown::Line,
        key: "UIIT_SKILL_USE_FAIL_NONESELECTETARGET",
        fallback: "The target is not selected.",
    },
    ErrorRow {
        code: 0x3012,
        shown: Shown::Notice,
        key: "UIIT_SKILL_USE_FAIL_RESURRECT",
        fallback: "Cannot resurrect the other player because his level is higher than you.",
    },
    ErrorRow {
        code: SKILL_NOT_ENOUGH_HP,
        shown: Shown::Notice,
        key: "UIIT_SKILL_USE_FAIL_NOTENOUGHHP",
        fallback: "Cannot use due to insufficient HP",
    },
    ErrorRow {
        code: 0x3014,
        shown: Shown::Line,
        key: "UIIT_MSG_SKILL_USE_FAIL_DAILY_PKLIMIT_EXCEEDED",
        fallback:
            "Cannot attack first because you have exceeded the daily cumulative PK(15 point)limit.",
    },
    ErrorRow {
        code: 0x3015,
        shown: Shown::Line,
        key: "UIIT_MSG_SKILL_USE_FAIL_TOTAL_PKLIMIT_EXCEEDED",
        fallback: "Cannot attack the opponent due to high murderer reputation.",
    },
    ErrorRow {
        code: 0x3016,
        shown: Shown::Line,
        key: "UIIT_MSG_SKILL_USE_FAIL_YOUR_LEVEL_TOO_LOW_TO_PK",
        fallback: "Cannot PK at your level.",
    },
    ErrorRow {
        code: 0x3017,
        shown: Shown::Line,
        key: "UIIT_MSG_SKILL_USE_FAIL_TARGET_LEVEL_TOO_LOW_TO_PK",
        fallback: "Cannot attack because your level is too low.",
    },
    ErrorRow {
        code: 0x3018,
        shown: Shown::Both,
        key: "UIIT_MSG_SKILL_USE_FAIL_ITS_NOT_A_BATTLE_FIELD",
        fallback: "Cannot attack in the safe zone.",
    },
    ErrorRow {
        code: 0x3020,
        shown: Shown::Both,
        key: "UIIT_MSG_SKILL_USE_FAIL_CANT_ATTACK_TEMPORARILY",
        fallback: "Cannot attack or be attacked for 5 seconds during untouchable status.",
    },
    ErrorRow {
        code: 0x3022,
        shown: Shown::Both,
        key: "UIIT_MSG_SKILL_USE_FAIL_CANT_ATTACK_PARTY_MEMBER",
        fallback: "Cannot attack the member of the same party.",
    },
    ErrorRow {
        code: 0x3024,
        shown: Shown::Both,
        key: "UIIT_MSG_SKILL_USE_FAIL_CANT_ATTACK_CARAVAN_LEVEL1",
        fallback:
            "In the case that the trade level is just one star, you are not allowed to attack traders nor transports.",
    },
    ErrorRow {
        code: 0x3029,
        shown: Shown::Line,
        key: "UIIT_STT_SKILL_USE_FAIL_OVERLAP_COUNT",
        fallback: "The available number of people for this skill is maxed.",
    },
    // Who goes about as a monster has no skills, and a berserk one goes about as nobody else.
    ErrorRow {
        code: 0x3030,
        shown: Shown::Line,
        key: "UIIT_STT_EU_BAN_TRANS_SKILL",
        fallback: "Selected skill cannot be used under the transformation state",
    },
    ErrorRow {
        code: 0x3031,
        shown: Shown::Line,
        key: "UIIT_STT_EU_BAN_HAWN_TRANS",
        fallback: "Selected skill cannot be used under berserk state.",
    },
    ErrorRow {
        code: 0x3032,
        shown: Shown::Line,
        key: "UIIT_STT_SKILL_USE_FAIL_MUSICAL_RANGE",
        fallback: "Can only be used within music play area.",
    },
    ErrorRow {
        code: 0x3033,
        shown: Shown::Line,
        key: "UIIT_STT_SKILL_USE_FAIL_MONSTER_CLASS",
        fallback: "The skill can be used on general monsters.",
    },
    ErrorRow {
        code: 0x3035,
        shown: Shown::Line,
        key: "UIIT_STT_SKILL_USE_FAIL_TARGET_LV",
        fallback: "Skill cannot be used because the target's level is too high.",
    },
    ErrorRow {
        code: 0x3039,
        shown: Shown::Line,
        key: "UIIT_SKILL_USE_FAIL_DUPLICATE",
        fallback: "Cannot be used when you or the opponent is under job or free",
    },
    ErrorRow {
        code: 0x303C,
        shown: Shown::Line,
        key: "UIIT_MSG_FORT_BATTLE_ERR_CANT_ATTACK_ALLYGUILD",
        fallback: "It is not allowed to attack the allied guild during the fortress war.",
    },
    ErrorRow {
        code: 0x303E,
        shown: Shown::Line,
        key: "UIIT_MSG_FORT_BATTLE_ERR_CAN_ATTACK_DEFGUILD",
        fallback: "It is allowed to attack the defending guild only.",
    },
    ErrorRow {
        code: 0x303F,
        shown: Shown::Line,
        key: "UIIT_MSG_FORT_BATTLE_ERR_CAN_ATTACK_ATTGUILD",
        fallback: "It is allowed to attack the siege guild only.",
    },
    ErrorRow {
        code: 0x3040,
        shown: Shown::Line,
        key: "UIIT_MSG_FORT_STRUCTURE_ACTION_ERROR_NOTDESTROYGUARD",
        fallback: "It is not allowed to attack the heart of the fortress since all of the guard towers forming the seal has not been destroyed.",
    },
    ErrorRow {
        code: 0x3041,
        shown: Shown::Line,
        key: "UIIT_MSG_FORT_BATTLE_ERR_CAN_ONLYPERIODFORT",
        fallback: "It is not allowed to attack the fortress structures in any period other than the fortress war.",
    },
    ErrorRow {
        code: 0x3042,
        shown: Shown::Line,
        key: "UIIT_SKILL_USE_FAIL_WRONGTARGET",
        fallback: "Invalid target",
    },
    ErrorRow {
        code: 0x3046,
        shown: Shown::Line,
        key: "UIIT_MSG_FORT_STRUCTURE_ACTION_ERROR_DELAYTIME",
        fallback: "It is not allowed to attack the heart of the fortress, since the seal of the heart is now being released.",
    },
];

/// The category-4 codes our cast gates raise: the ones the original's server
/// (MP, HP, weapon) or its own client check (no target) gives the same refusal.
pub const SKILL_NOT_ENOUGH_MP: u16 = 0x3004;
pub const SKILL_WRONG_WEAPON: u16 = 0x300D;
pub const SKILL_NO_TARGET: u16 = 0x3011;
pub const SKILL_NOT_ENOUGH_HP: u16 = 0x3013;

/// Category 5 — a skill is not learned, by 0xB0A1. The other codes of our server (`0x3401`,
/// `0x3402`, `0x3405` to `0x340C`), which this client gives no cause for, have no text in the
/// original either [F OpenVSRO, e404152d5].
const SKILL_LEARN: &[ErrorRow] = &[
    ErrorRow {
        code: 0x3403,
        shown: Shown::Line,
        key: "UIIT_STT_SKILL_LEARN_STR_INSUFFICIENCY",
        fallback: "Cannot learn the skill due to insufficient strength.",
    },
    ErrorRow {
        code: 0x3404,
        shown: Shown::Line,
        key: "UIIT_STT_SKILL_LEARN_INT_INSUFFICIENCY",
        fallback: "Cannot learn the skill due to insufficient intelligence.",
    },
    ErrorRow {
        code: 0x340A,
        shown: Shown::Line,
        key: "UIIT_STT_SKILL_POINT_INSUFFICIENCY",
        fallback: "You can't learn the current skill due to insufficient skill points.",
    },
];

/// Category 7 — a mastery does not rise, by 0xB0A2 [F OpenVSRO, e404152d5].
const MASTERY_LEARN: &[ErrorRow] = &[
    ErrorRow {
        code: 0x3802,
        shown: Shown::Line,
        key: "UIIT_STT_SKILL_POINT_INSUFFICIENCY_MASTERY",
        fallback: "You can't learn mastery due to insufficient skill points.",
    },
    ErrorRow {
        code: 0x3804,
        shown: Shown::Line,
        key: "UIIT_STT_SKILL_LEARN_MASTERY_LIMIT",
        fallback: "Cannot learn it any longer due to mastery limit.",
    },
    ErrorRow {
        code: 0x3805,
        shown: Shown::Both,
        key: "UIIT_STT_SKILL_LEARN_MASTERY_TOTAL_LIMIT",
        fallback: "Cannot learn due to total mastery limit.",
    },
];

/// Category 8 — a potion does not take a skill or a mastery back, by 0xB202 and 0xB203
/// [F OpenVSRO, e404152d5].
const SKILL_WITHDRAWAL: &[ErrorRow] = &[
    ErrorRow {
        code: 0x7801,
        shown: Shown::Line,
        key: "UIIT_MSG_WITHDRAW_SKILL_FAIL_NOT_LEARN",
        fallback: "Cannot withdraw the skill that you have not yet learned.",
    },
    ErrorRow {
        code: 0x7802,
        shown: Shown::Line,
        key: "UIIT_MSG_WITHDRAW_SKILL_FAIL_INVALID_LEVEL",
        fallback: "Cannot withdraw the skill because your current skill level is lower than the requested skill level.",
    },
    ErrorRow {
        code: 0x7803,
        shown: Shown::Line,
        key: "UIIT_MSG_WITHDRAW_SKILL_FAIL_UNKNOWN",
        fallback: "Cannot withdraw the skill due to an unknown error.",
    },
    ErrorRow {
        code: 0x7804,
        shown: Shown::Line,
        key: "UIIT_MSG_WITHDRAW_SKILL_FAIL_NOT_ENOUGH_GOLD",
        fallback: "Cannot withdraw the skill due to insufficient gold.",
    },
    ErrorRow {
        code: 0x7805,
        shown: Shown::Line,
        key: "UIIT_MSG_WITHDRAW_SKILL_FAIL_NOT_ENOUGH_POTION",
        fallback: "Cannot withdraw the skill due to insufficient liquid of refreshment.",
    },
    ErrorRow {
        code: 0x7806,
        shown: Shown::Line,
        key: "UIIT_MSG_WITHDRAW_SKILL_FAIL_DEPENDANCY_LIMIT",
        fallback: "Cannot withdraw the skill because it is required by other skill.",
    },
];

const NO_LONGER_THE_SAME: &str =
    "Purchase has failed because search result and current item data does not match.";

/// Category 10 — a stall request refused: open, close, edit, visit, buy or
/// leave `[V original handler]`. The codes are the ones go-sro's stall handler
/// refuses with `[F go-sro agent-server, 6f2b9a94]`; each key is the one the
/// original's category table gives the code `[V original handler]`. The two of a
/// visit to nobody or from afar are the original's [F OpenVSRO, 3fd41c714]. The
/// codes from 0x3C46 on are of the stall network
/// [F OpenVSRO, e404152d5: CIFSystemMessage].
const STALL: &[ErrorRow] = &[
    ErrorRow {
        code: 0x0003,
        shown: Shown::Line,
        key: "UIIT_STT_ERR_COMMON_INVALID_TARGET",
        fallback: "Invalid object",
    },
    ErrorRow {
        code: 0x0004,
        shown: Shown::Line,
        key: "UIIT_STT_ERR_COMMON_TOO_FAR",
        fallback: "The object is too far.",
    },
    ErrorRow {
        code: 0x0005,
        shown: Shown::Line,
        key: "UIIT_STT_ERR_COMMON_INVALID_OPERATION",
        fallback: "Invalid command",
    },
    ErrorRow {
        code: 0x3C08,
        shown: Shown::Line,
        key: "UIIT_MSG_FLEAMARKET_ERR_INVALID_PRICE",
        fallback: "Can set the value only from 1 to 1 billion gold.",
    },
    ErrorRow {
        code: 0x3C0C,
        shown: Shown::Line,
        key: "UIIT_MSG_FLEAMARKET_ERR_NOTHING_TO_SELL",
        fallback: "Cannot open a new shop whithout the registered goods.",
    },
    ErrorRow {
        code: 0x3C0E,
        shown: Shown::Line,
        key: "UIIT_MSG_FLEAMARKET_ERR_MARKET_CLOSED",
        fallback: "Closed the shop.",
    },
    ErrorRow {
        code: 0x3C11,
        shown: Shown::Line,
        key: "UIIT_MSG_FLEAMARKET_ERR_NOT_ENOUGH_GOLD",
        fallback: "Cannot buy due to insufficient gold",
    },
    ErrorRow {
        code: 0x3C12,
        shown: Shown::Line,
        key: "UIIT_MSG_FLEAMARKET_ERR_INVENTORY_FULL",
        fallback: "Cannot buy due to insufficient space in your inventory.",
    },
    ErrorRow {
        code: 0x3C15,
        shown: Shown::Line,
        key: "UIIT_MSG_FLEAMARKET_ERR_HOST_LEFT",
        fallback: "The shop is closed.",
    },
    ErrorRow {
        code: 0x3C16,
        shown: Shown::Both,
        key: "UIIT_MSG_FLEAMARKET_ERR_IM_BUSY",
        fallback: "You are in the status of being unable to open a new shop.",
    },
    ErrorRow {
        code: 0x3C17,
        shown: Shown::Line,
        key: "UIIT_MSG_FLEAMARKET_ERR_CLOSED_BY_HOST",
        fallback: "The shop is closed.",
    },
    ErrorRow {
        code: 0x3C18,
        shown: Shown::Line,
        key: "UIIT_MSG_FLEAMARKET_ERR_MARKET_FULL",
        fallback: "The member limit(8) has been reached.",
    },
    ErrorRow {
        code: 0x3C2B,
        shown: Shown::Line,
        key: "UIIT_MSG_FLEAMARKET_ERR_INVALID_HOST_STATE",
        fallback: "The shop is under construction.",
    },
    ErrorRow {
        code: 0x3C2C,
        shown: Shown::Line,
        key: "UIIT_MSG_FLEAMARKET_ERR_CUSTOMER_BANNED",
        fallback:
            "Banned by the owner from the shop. This function is not yet supported. It is scheduled to be added later…",
    },
    ErrorRow {
        code: 0x3C34,
        shown: Shown::Line,
        key: "UIIT_MSG_FLEAMARKET_ERR_CANT_OPEN_MARKET_IN_RIDESTATE",
        fallback: "Cannot open the shop while boarding the vehicle to move or transport.",
    },
    ErrorRow {
        code: 0x3C38,
        shown: Shown::Line,
        key: "UIIT_MSG_FLEAMARKET_ERR_NOT_ALLOWED_FMARKETNAME",
        fallback: "Invalid letters are included. Invalid name for the shop.",
    },
    ErrorRow {
        code: 0x3C39,
        shown: Shown::Both,
        key: "UIIT_MSG_FLEAMARKET_ERR_CANT_OPEN_MARKET_MURDERER",
        fallback: "Cannot open a new shop during murderer status.",
    },
    ErrorRow {
        code: 0x3C3B,
        shown: Shown::Line,
        key: "UIIT_MSG_FREEMARKET_NOTUSE_JOB",
        fallback: "Cannot open a stall under job status.",
    },
    ErrorRow {
        code: 0x3C41,
        shown: Shown::Line,
        key: "UIIT_MSG_WARENETWORK_ERROR_FAIL",
        fallback: "Registraion of item on stall network has failed.",
    },
    ErrorRow {
        code: 0x3C46,
        shown: Shown::Both,
        key: "UIIT_MSG_WARENETWORK_SCAN_FAIL",
        fallback: "Searching has failed because too many users are in use.",
    },
    ErrorRow {
        code: 0x3C49,
        shown: Shown::Both,
        key: "UIIT_MSG_WARENETWORK_USE_CITY",
        fallback: "Stall network can only be used in town.",
    },
    ErrorRow {
        code: 0x3C4A,
        shown: Shown::Line,
        key: "UIIT_MSG_WARENETWORK_USE_CITY",
        fallback: "Stall network can only be used in town.",
    },
    ErrorRow {
        code: 0x3C4C,
        shown: Shown::Line,
        key: "UIIT_STT_ERR_COMMON_INVALID_OPERATION",
        fallback: "Invalid command",
    },
    ErrorRow {
        code: 0x3C4F,
        shown: Shown::Line,
        key: "UIIT_MSG_WARENETWORK_BUY_ERROR",
        fallback: NO_LONGER_THE_SAME,
    },
    ErrorRow {
        code: 0x3C50,
        shown: Shown::Line,
        key: "UIIT_MSG_WARENETWORK_BUY_ERROR",
        fallback: NO_LONGER_THE_SAME,
    },
    ErrorRow {
        code: 0x3C51,
        shown: Shown::Line,
        key: "UIIT_MSG_WARENETWORK_BUY_ERROR",
        fallback: NO_LONGER_THE_SAME,
    },
    ErrorRow {
        code: 0x3C52,
        shown: Shown::Line,
        key: "UIIT_MSG_FLEAMARKET_ERR_NOT_ENOUGH_GOLD",
        fallback: "Cannot buy due to insufficient gold",
    },
    ErrorRow {
        code: 0x3C53,
        shown: Shown::Line,
        key: "UIIT_MSG_FLEAMARKET_ERR_INVENTORY_FULL",
        fallback: "Cannot buy due to insufficient space in your inventory.",
    },
    ErrorRow {
        code: 0x3C55,
        shown: Shown::Both,
        key: SPIRIT_IS_AWAKE.0,
        fallback: SPIRIT_IS_AWAKE.1,
    },
    // The client's own refusal of a stall while the box of alchemy is open, which no server sends
    // [F OpenVSRO, e404152d5: `CGInterface`, `CIFSystemMessage`].
    ErrorRow {
        code: 0x5416,
        shown: Shown::Line,
        key: "UIIT_MSG_REINFORCERR_CANNOT_OPEN_FLEAMARKET",
        fallback: "Cannot open a shop while conducting alchemy.",
    },
];

/// Category 15 — a logout, or the end of its countdown, refused by 0xB005 or
/// 0xB006. The original has these two and no other [F OpenVSRO, e404152d5].
const LOGOUT: &[ErrorRow] = &[
    ErrorRow {
        code: 0x0801,
        shown: Shown::Notice,
        key: "UIIT_MSG_LOGOUT_ERR_CANT_LOGOUT_IN_BATTLE_STATE",
        fallback: "Cannot close the game during combat.",
    },
    ErrorRow {
        code: 0x0802,
        shown: Shown::Both,
        key: "UIIT_MSG_LOGOUT_ERR_CANT_LOGOUT_WHILE_TELEPORT_WORKING",
        fallback: "Cannot exit the game while teleporting.",
    },
];

/// Category 16 — a guild action refused, by the codes our server sends and those a check
/// of ours refuses with before a request goes out. The original has more, and is silent
/// about a wrong NPC [F OpenVSRO, e404152d5].
const GUILD: &[ErrorRow] = &[
    ErrorRow {
        code: 0x4C06,
        shown: Shown::Line,
        key: "UIIT_MSG_GUILDERR_TARGET_BUSY",
        fallback: "The current player is busy",
    },
    ErrorRow {
        code: 0x4C0A,
        shown: Shown::Line,
        key: "UIIT_MSG_GUILDERR_TOO_LOW_CREATOR_LEVEL",
        fallback: "Cannot create a new guild because your level is too low.",
    },
    ErrorRow {
        code: 0x4C0C,
        shown: Shown::Line,
        key: "UIIT_MSG_GUILDERR_NOT_ENOUGH_GOLD",
        fallback: "Cannot create a new guild due to insufficient gold.",
    },
    ErrorRow {
        code: 0x4C12,
        shown: Shown::Line,
        key: "UIIT_MSG_GUILDERR_EXISTING_MEMBER",
        fallback: "The current player belongs to the same guild.",
    },
    ErrorRow {
        code: 0x4C13,
        shown: Shown::Line,
        key: "UIIT_MSG_GUILDERR_MEMBER_FULL",
        fallback: "Cannot join the guild due to the maximum member limit.",
    },
    ErrorRow {
        code: GUILD_JOIN_REFUSED,
        shown: Shown::Line,
        key: "UIIT_MSG_GUILDERR_JOIN_GUILD_REFUSED",
        fallback: "Canceled the application for the guild.",
    },
    ErrorRow {
        code: 0x4C17,
        shown: Shown::Line,
        key: "UIIT_MSG_GUILDERR_MEMBER_OF_ANOTHER_GUILD",
        fallback: "The current player belongs to another guild.",
    },
    ErrorRow {
        code: GUILD_NAME_LENGTH,
        shown: Shown::Line,
        key: "UIIT_MSG_GUILDERR_INVALID_GUILDNAME_LEN",
        fallback: "Guild name must consist of 2~12 English letters.",
    },
    ErrorRow {
        code: GUILD_NAME_NOT_ALLOWED,
        shown: Shown::Line,
        key: "UIIT_MSG_GUILDERR_NOT_ALLOWED_GUILDNAME",
        fallback: "Cannot create a new guild due to an invalid name.",
    },
    ErrorRow {
        code: 0x4C1A,
        shown: Shown::Line,
        key: "UIIT_MSG_GUILDERR_SAME_GUILDNAME_EXIST",
        fallback: "The selected guild name already exsists.",
    },
    ErrorRow {
        code: 0x4C1D,
        shown: Shown::Line,
        key: "UIIT_MSG_GUILDERR_CANT_FIND_MEMBER",
        fallback: "The guild task has not been carried out.\nPlease try again.",
    },
    ErrorRow {
        code: GUILD_NOT_PERMITTED,
        shown: Shown::Line,
        key: "UIIT_MSG_GUILDERR_PERMISSION_DENIED",
        fallback: "You are not authorized.",
    },
    ErrorRow {
        code: 0x4C1F,
        shown: Shown::Line,
        key: "UIIT_MSG_GUILD_EXPULSION_NOTEXP",
        fallback: "You are the leader of the guild and you cannot be banned",
    },
    ErrorRow {
        code: GUILD_HIGHEST_LEVEL,
        shown: Shown::Line,
        key: "UIIT_MSG_ERROR_GUILD_LEVEL_UP_FULL",
        fallback: "Cannot promote the guild anymore",
    },
    ErrorRow {
        code: GUILD_NO_NOTICE_TITLE,
        shown: Shown::Line,
        key: "UIIT_MSG_GUILDERR_INVALID_MASTER_COMMENT_TITLE",
        fallback: "The title has no entry.",
    },
    ErrorRow {
        code: GUILD_NO_NOTICE_TEXT,
        shown: Shown::Line,
        key: "UIIT_MSG_GUILDERR_INVALID_MASTER_COMMENT",
        fallback: "The title has no entry.",
    },
    ErrorRow {
        code: 0x4C24,
        shown: Shown::Line,
        key: "UIIT_MSG_GUILDERR_TARGET_PERMISSION_DENIED",
        fallback: "The other player is not authorized.",
    },
    ErrorRow {
        code: 0x4C25,
        shown: Shown::Both,
        key: "UIIT_MSG_GUILDERR_CANT_FIND_TARGET_GUILD",
        fallback: "The selected guild doesn't exist.",
    },
    ErrorRow {
        code: 0x4C26,
        shown: Shown::Line,
        key: "UIIT_MSG_GUILDERR_CANT_ALLY_TO_OWN_GUILD",
        fallback: "Cannot form an alliance with your own guild.",
    },
    ErrorRow {
        code: 0x4C28,
        shown: Shown::Line,
        key: "UIIT_MSG_GUILDERR_TARGET_GUILD_HAS_ALLIANCE_ALREADY",
        fallback:
            "Cannot propose an alliance because the selected player belongs to your alliance.",
    },
    ErrorRow {
        code: 0x4C29,
        shown: Shown::Line,
        key: "UIIT_MSG_GUILDERR_ALLIANCE_FULL",
        fallback: "You have already reached the max amount of guilds that can form an alliance.",
    },
    ErrorRow {
        code: 0x4C2A,
        shown: Shown::Line,
        key: "UIIT_MSG_GUILDERR_TOO_LOW_CREATOR_ALLIANCE",
        fallback: "Your guild level is below the minimum level required to create an alliance.",
    },
    ErrorRow {
        code: 0x4C2B,
        shown: Shown::Line,
        key: "UIIT_MSG_GUILDERR_TOO_LOW_JOINER_ALLIANCE",
        fallback:
            "Level of invited guild is below the required level to participate in the alliance.",
    },
    ErrorRow {
        code: 0x4C31,
        shown: Shown::Line,
        key: "UIIT_MSG_ERROR_GUILD_LEVEL_UP_GOLD_DEFICIT",
        fallback: "Cannot promote the guild due to insufficient gold.",
    },
    ErrorRow {
        code: 0x4C32,
        shown: Shown::Line,
        key: "UIIT_MSG_ERROR_GUILD_LEVEL_UP_GP_DEFICIT",
        fallback: "Cannot promote the guild due to insufficient GP.",
    },
    ErrorRow {
        code: 0x4C36,
        shown: Shown::Line,
        key: "UIIT_MSG_GUILD_EXPULSION_NOTEXP",
        fallback: "You are the leader of the guild and you cannot be banned",
    },
    ErrorRow {
        code: 0x4C38,
        shown: Shown::Line,
        key: "UIIT_MSG_MRELEASEERR_NOTSECEDE",
        fallback: "Voters and candidates cannot leave the guild during the election.",
    },
    ErrorRow {
        code: 0x4C39,
        shown: Shown::Line,
        key: "UIIT_MSG_MRELEASEERR_NOTREMOVE",
        fallback: "Voters and candidates cannot be banned from the guild during the election.",
    },
    ErrorRow {
        code: 0x4C3A,
        shown: Shown::Both,
        key: "UIIT_MSG_GUILDWARERR_ENEMYGUILD",
        fallback: "The selected guild and you are already in hostile relationship.",
    },
    ErrorRow {
        code: 0x4C3D,
        shown: Shown::Both,
        key: "UIIT_MSG_GUILD_PENALTY",
        fallback: "Currently, this user is not allowed to join a guild.",
    },
    ErrorRow {
        code: 0x4C3E,
        shown: Shown::Both,
        key: "UIIT_MSG_GUILDWARERR_MAX_HOSTILE_GUILD",
        fallback: "Can not make more hostile guild.",
    },
    ErrorRow {
        code: 0x4C3F,
        shown: Shown::Both,
        key: "UIIT_MSG_GUILDWARERR_TARGET_MAX_HOSTILE_GUILD",
        fallback: "Opposite guild can not make more hostile guilds.",
    },
    ErrorRow {
        code: 0x4C41,
        shown: Shown::Both,
        key: "UIIT_MSG_GUILDWARERR_ALLYGUILD",
        fallback: "The selected guild is your ally, so you can't be hostile against it.",
    },
    ErrorRow {
        code: 0x4C42,
        shown: Shown::Both,
        key: "UIIT_MSG_QUESTION_GUILD_RESPECT_ALLY_NOTALLY",
        fallback: "Cannot propose an alliance to a hostile guild.",
    },
    ErrorRow {
        code: 0x4C46,
        shown: Shown::Both,
        key: "UIIT_MSG_GUILD_ERROR_BREAK_WAR",
        fallback: "Cannot disband the guild during a war",
    },
    // Who asks for the storage reads the name of the member instead (`hud::guild_storage`).
    ErrorRow {
        code: 0x4C48,
        shown: Shown::Both,
        key: "UIIT_MSG_GUILD_WAREHOUSE_INTERRUPT",
        fallback:
            "Guild member is using guild storage, so corresponding command cannot be carried out.",
    },
    ErrorRow {
        code: 0x4C4A,
        shown: Shown::Both,
        key: "UIIT_MSG_GUILD_WAREHOUSE_LIMIT",
        fallback: "Guild level must be 2 or higher to use guild storage.",
    },
    ErrorRow {
        code: 0x4C4B,
        shown: Shown::Both,
        key: "UIIT_MSG_GUILD_UNION_CHAT_FULL",
        fallback: "Max allowed number of union chatting privileges is full.",
    },
    ErrorRow {
        code: 0x4C4C,
        shown: Shown::Both,
        key: "UIIT_MSG_GUILD_WAREHOUSE_USE_ING",
        fallback:
            "At the moment corresponding guild member is using guild storage, so authority cannot be changed.",
    },
    ErrorRow {
        code: GUILD_NICKNAME_NOT_ALLOWED,
        shown: Shown::Both,
        key: "UIIT_MSG_GUILD_ERROR_NAME_GRANT_SPECIAL_LETTER",
        fallback: "The current name is invalid because it includes special or invalid letters",
    },
    ErrorRow {
        code: GUILD_TOO_LOW_FOR_ABILITIES,
        shown: Shown::Both,
        key: "UIIT_MSG_GUILDERR_PERMISSION_DENIED",
        fallback: "You are not authorized.",
    },
    ErrorRow {
        code: GUILD_TWO_ABILITIES,
        shown: Shown::Both,
        key: "UIIT_MSG_GUILD_SOLDIER_ABILITY_OVER",
        fallback: "Only 2 abilities can be added to a mercenary, so no more can be added.",
    },
    ErrorRow {
        code: GUILD_HAS_THE_ABILITY,
        shown: Shown::Both,
        key: "UIIT_MSG_GUILD_SOLDIER_ABILITY_SELECT_ERROR",
        fallback: "The ability has already been added. Choose another ability.",
    },
    ErrorRow {
        code: 0x4C55,
        shown: Shown::Both,
        key: "UIIT_MSG_GUILD_SOLDIER_LEAVE_MASTER_ERROR",
        fallback: "When guild mercenary is summoned, guild master cannot pass its authority.",
    },
    ErrorRow {
        code: 0x4C56,
        shown: Shown::Both,
        key: "UIIT_CTL_GUILD_JOIN_JOB_ERROR",
        fallback: "Guild registration cannot be proceeded when job item is equipped.",
    },
    ErrorRow {
        code: 0x4C57,
        shown: Shown::Both,
        key: "UIIT_CTL_GUILD_CREATE_JOB_ERROR",
        fallback: "Guild creation cannot be proceeded when job item is equipped.",
    },
    ErrorRow {
        code: 0x4C58,
        shown: Shown::Both,
        key: "UIIT_MSG_FORT_POSITION_GRANT_FAIL_04",
        fallback: "You are not allowed to change the position of the chief of the guild.",
    },
    ErrorRow {
        code: 0x4C59,
        shown: Shown::Both,
        key: "UIIT_MSG_FORT_POSITION_GRANT_FAIL_03",
        fallback: "The concerned position has already been provided to other member of the guild.",
    },
    ErrorRow {
        code: 0x4C5A,
        shown: Shown::Both,
        key: "UIIT_MSG_FORT_POSITION_GRANT_FAIL_02",
        fallback: "No position is provided since you have already been provided with a position.",
    },
    ErrorRow {
        code: 0x4C5B,
        shown: Shown::Both,
        key: "UIIT_MSG_FORT_POSITION_GRANT_FAIL_05",
        fallback: "You don't own any fortress.",
    },
    ErrorRow {
        code: 0x4C5C,
        shown: Shown::Both,
        key: "UIIT_MSG_FORT_POSITION_GRANT_FAIL_06",
        fallback: "The guild member bears no position.",
    },
    ErrorRow {
        code: 0x4C5D,
        shown: Shown::Both,
        key: "UIIT_MSG_FORT_POSITION_GRANT_FAIL_01",
        fallback: "No position is provided while you are participating in the fortress war.",
    },
    ErrorRow {
        code: 0x4C60,
        shown: Shown::Both,
        key: "UIIT_STT_ERR_COMMON_TOO_FAR",
        fallback: "The object is too far.",
    },
    // A guild with a part in the war for a fortress. The original has the text of 0x4C71 for all
    // of them; three have one of their own in its data, which says what the matter is.
    ErrorRow {
        code: 0x4C70,
        shown: Shown::Both,
        key: "UIIT_MSG_FORT_DISSOLUTION_POSFORTGUILD_ERROR",
        fallback: "A guild owning a fortress is not allowed to disassemble.",
    },
    ErrorRow {
        code: 0x4C71,
        shown: Shown::Both,
        key: "UIIT_MSG_FORT_STRUCTURE_ACTION_ERROR_06",
        fallback: "The behavior is not allowed.",
    },
    ErrorRow {
        code: 0x4C72,
        shown: Shown::Both,
        key: "UIIT_MSG_FORT_STRUCTURE_ACTION_ERROR_06",
        fallback: "The behavior is not allowed.",
    },
    ErrorRow {
        code: 0x4C73,
        shown: Shown::Both,
        key: "UIIT_MSG_FORT_STRUCTURE_ACTION_ERROR_06",
        fallback: "The behavior is not allowed.",
    },
    ErrorRow {
        code: 0x4C74,
        shown: Shown::Both,
        key: "UIIT_MSG_GUILD_ERROR_BREAK_SIEGE",
        fallback: "Cannot disband the guild during siege warfare",
    },
    ErrorRow {
        code: 0x4C75,
        shown: Shown::Both,
        key: "UIIT_MSG_FORT_STRUCTURE_ACTION_ERROR_06",
        fallback: "The behavior is not allowed.",
    },
    ErrorRow {
        code: 0x4C76,
        shown: Shown::Both,
        key: "UIIT_MSG_GUILD_ERROR_GUILD_EXIT_SIEGE",
        fallback: "Cannot leave the alliance during the seige.",
    },
    ErrorRow {
        code: 0x4C77,
        shown: Shown::Both,
        key: "UIIT_MSG_FORT_STRUCTURE_ACTION_ERROR_06",
        fallback: "The behavior is not allowed.",
    },
    ErrorRow {
        code: 0x4C7A,
        shown: Shown::Both,
        key: "UIIT_MGS_ARENA_ERR_FREQUEST_WAR_IN_BATTLE_ARENA",
        fallback: "Unable to register for guild war while in the Battle Arena.",
    },
    ErrorRow {
        code: 0x5008,
        shown: Shown::Line,
        key: "UIIT_MSG_MRELEASEERR_NOTVOTING",
        fallback:
            "Voting rights suspended because you have not connected to the server for last three days.",
    },
];

/// Nobody answered the question into a guild in time.
pub const GUILD_QUESTION_EXPIRED: u16 = 0x4C10;
pub const GUILD_JOIN_REFUSED: u16 = 0x4C16;
/// The name of a guild has fewer than 2 letters or more than 12.
pub const GUILD_NAME_LENGTH: u16 = 0x4C18;
pub const GUILD_NAME_NOT_ALLOWED: u16 = 0x4C19;
pub const GUILD_NOT_PERMITTED: u16 = 0x4C1E;
pub const GUILD_HIGHEST_LEVEL: u16 = 0x4C21;
pub const GUILD_NO_NOTICE_TITLE: u16 = 0x4C22;
pub const GUILD_NO_NOTICE_TEXT: u16 = 0x4C23;
/// The master that declares a war has not the gold it wants to lay down, which a
/// box tells it in two lines (`net::guild::war`).
pub const GUILD_NO_STAKE: u16 = 0x4C43;
/// The notice of an academy has no title or no text.
pub const ACADEMY_NO_NOTICE: u16 = 0x6817;
/// A nickname has more than 12 letters, or some that no name may have.
pub const GUILD_NICKNAME_NOT_ALLOWED: u16 = 0x4C4D;
/// A guild below level 4 gives its mercenaries no abilities.
pub const GUILD_TOO_LOW_FOR_ABILITIES: u16 = 0x4C52;
pub const GUILD_TWO_ABILITIES: u16 = 0x4C53;
pub const GUILD_HAS_THE_ABILITY: u16 = 0x4C54;

/// Category 25 — an object action refused by a failed 0xB074. The original's
/// client lets the player follow while a transport is out; the server refuses
/// it with `0x4005`. `0x4003` and `0x4004` have no text there
/// [F OpenVSRO, e404152d5]: our server sends `0x4004` beside a failed 0xB070
/// that names the reason.
const ACTION: &[ErrorRow] = &[
    ErrorRow {
        code: 0x4001,
        shown: Shown::Line,
        key: "UIIT_SKILL_USE_FAIL_SEALED",
        fallback: "Unable to use that skill at this moment",
    },
    ErrorRow {
        code: 0x4002,
        shown: Shown::Line,
        key: "UIIT_SKILL_USE_FAIL_SEALED",
        fallback: "Unable to use that skill at this moment",
    },
    ErrorRow {
        code: 0x4005,
        shown: Shown::Line,
        key: "UIIT_MSG_COS_BAN_FOLLOW_COS",
        fallback: "When a transport is summoned, you cannot use the follow function.",
    },
];

/// The reward of a quest refused, by 0xB515. The original has a text for a wrong
/// choice only [F OpenVSRO, e404152d5].
const QUEST_REWARD: &[ErrorRow] = &[ErrorRow {
    code: 2,
    shown: Shown::Line,
    key: "UIIT_STT_QUESTREWARD_ERROR",
    fallback: "The reward was not given due to an unknown error.",
}];

/// A quest not given up, by 0xB0D9. The original also has a text for a quest that
/// cannot be given up at all, which no server sends [F OpenVSRO, e404152d5].
const QUEST_ABANDON: &[ErrorRow] = &[ErrorRow {
    code: ABANDON_TALKING as u16,
    shown: Shown::Line,
    key: "UIIT_STT_QUEST_GIVEUP_1",
    fallback: "NPC chat window is on. Therefore unable to process other requests.",
}];

/// Category 12 — a pet that does not pick something up, by 0xB0C5, that is not put
/// away, by 0xB116, or that gets no name, by 0xB117 or by the window it is typed in,
/// and a transport that no stable buys, by 0xB0C7.
/// Our server's other codes (`0x0003`, `0x0004`, `0x0005`, and with 0xB0C5 `0x1812`,
/// `0x1839`, `0x1874`, `0x1899`, `0x189C` and `0x18B1`) have no text in the original
/// either [F OpenVSRO, e404152d5].
const PET: &[ErrorRow] = &[
    ErrorRow {
        code: 0x18B4,
        shown: Shown::Both,
        key: "UIIT_MSG_COSPETERR_CANT_PICKITEM1",
        fallback: "The grab setting of the pet has been set OFF because the pet's inventory is full, thus items cannot be grabbed anymore.",
    },
    ErrorRow {
        code: 0x18B5,
        shown: Shown::Both,
        key: "UIIT_MSG_COSPETERR_CANT_PICKITEM2",
        fallback: "The grab setting has been set OFF because the character's inventory is full, thus items cannot be grabbed anymore.",
    },
    ErrorRow {
        code: 0x4409,
        shown: Shown::Both,
        key: "UIIT_MSG_COSERR_CANT_SELL_RIDING_COS",
        fallback: "Cannot sell the transport while boarding on it.",
    },
    ErrorRow {
        code: 0x440A,
        shown: Shown::Both,
        key: "UIIT_MSG_COSERR_CANT_SELL_REQUESTED_COS",
        fallback: "Cannot sell the vehicle.",
    },
    ErrorRow {
        code: 0x440B,
        shown: Shown::Both,
        key: "UIIT_MSG_COSERR_CANT_SELL_COS_HAVE_ITEMS",
        fallback: "Cannot sell the transport while possessing special products.",
    },
    ErrorRow {
        code: 0x440D,
        shown: Shown::Both,
        key: "UIIT_MSG_COSPETERR_CANT_PETRE_BATTLE",
        fallback: "Cannot restore a pet during battle.",
    },
    ErrorRow {
        code: PET_NAME_NOT_ALLOWED,
        shown: Shown::Both,
        key: "UIIT_MSG_COSPETERR_PETNAME_NOTPUT",
        fallback: "Cannot use that name.",
    },
    ErrorRow {
        code: 0x440F,
        shown: Shown::Both,
        key: "UIIT_MSG_COSPETERR_PETNAME_SUMENESS",
        fallback: "Name already exists.",
    },
];

/// The category-12 code that the name window raises: what the server says of a name
/// with a character that none may have.
pub const PET_NAME_NOT_ALLOWED: u16 = 0x440E;

/// Category 14: a horse or a transport that the character does not get on, by 0xB0CB. Our
/// server's other codes (2, 3 and 5) have no text in the original either [F OpenVSRO,
/// e404152d5].
const RIDE: &[ErrorRow] = &[
    ErrorRow {
        code: 4,
        shown: Shown::Line,
        key: "UIIT_MSG_CMSERR_TOO_FAR",
        fallback: "Cannot board because you are too far from the transport to move or transport.",
    },
    ErrorRow {
        code: 7,
        shown: Shown::Line,
        key: "UIIT_MSG_CMSERR_ITS_NOT_MY_COS_OBJ",
        fallback: "Cannot command other's transport to move or transport.",
    },
    ErrorRow {
        code: 8,
        shown: Shown::Line,
        key: "UIIT_MSG_CMSERR_CANT_RIDE_ON_IT",
        fallback: "Unable to board.",
    },
    ErrorRow {
        code: 0xA,
        shown: Shown::Line,
        key: "UIIT_MSG_CMSERR_HUNTER_CANT_RIDE_CART",
        fallback: "Only trader or thief can board a transport.",
    },
    ErrorRow {
        code: 0xB,
        shown: Shown::Both,
        key: "UIIT_MSG_COS_CAN_NOT_RIDE_BATTLE",
        fallback: "Cannot board a transport for 20 seconds after the end of combat.",
    },
];

/// Category 20 — a letter refused, by a failed 0xB309 or by the write window
/// itself. The original tells the sender of a full mailbox in words meant for
/// its owner, and has no text for a letter without a receiver
/// [F OpenVSRO, e404152d5], which the window turns down before.
const LETTER: &[ErrorRow] = &[
    ErrorRow {
        code: 0x640D,
        shown: Shown::Notice,
        key: "UIIT_MSG_MLEAVEERR_USERNOTEXIST",
        fallback: "The name of that character is not listed in the game.",
    },
    ErrorRow {
        code: LETTER_NOT_SENT,
        shown: Shown::Notice,
        key: "UIIT_MSG_LETTERERR_SENDERR",
        fallback: "Failed to send the note",
    },
    ErrorRow {
        code: LETTER_BOX_FULL,
        shown: Shown::Notice,
        key: "UIIT_MSG_LETTERERR_FULLLETTERBOX",
        fallback: "You cannot receive a note anymore because your box is full.",
    },
];

/// The category-20 code the write window raises: what the server says of a text
/// that is too long.
pub const LETTER_NOT_SENT: u16 = 0x6410;
/// The category-20 code for a receiver whose letter box is full.
pub const LETTER_BOX_FULL: u16 = 0x6414;

/// A cape of the free battle refused, by 0xB516, or by the client with one of
/// its codes. They are no category in the original: its handler of 0xB516 names
/// the texts itself, and those for `0x8009` and `0x800B`, which no server sends
/// [F OpenVSRO, e404152d5].
const CAPE: &[ErrorRow] = &[
    ErrorRow {
        code: cape_error::ON,
        shown: Shown::Line,
        key: "UIIT_MGS_ERR_FRPVP_ON",
        fallback: "Cannot enter Free PvP mode right now.",
    },
    ErrorRow {
        code: cape_error::JOB_STATE,
        shown: Shown::Line,
        key: "UIIT_MGS_ERR_FRPVP_JOB_STATE",
        fallback: "Cannot enter Free PvP mode while in Job mode.",
    },
    ErrorRow {
        code: cape_error::OFF,
        shown: Shown::Line,
        key: "UIIT_MGS_ERR_FRPVP_OFF",
        fallback: "Cannot exit Free PvP mode right now.",
    },
    ErrorRow {
        code: cape_error::CHANGE_TEAM,
        shown: Shown::Line,
        key: "UIIT_MGS_ERR_FRPVP_CHANGE_TEAM",
        fallback: "Cannot change teams right now.",
    },
];

/// Category 17: a notice of the server that is only a code, by 0x300C [F OpenVSRO,
/// e404152d5].
const NOTICE: &[ErrorRow] = &[
    ErrorRow {
        code: 0x0C01,
        shown: Shown::Line,
        key: "UIIT_MSG_JSERR_ROBBER_CANT_ENTER_TOWN_WITH_CART",
        fallback: "Under thief status, you are not allowed to trade stolen goods in the towns.",
    },
    ErrorRow {
        code: 0x0C03,
        shown: Shown::Line,
        key: "UIIT_MSG_JSERR_PREVIOUS_TELEPORT_WORKING",
        fallback:
            "Cannot enter the dungeon because the previously used teleport is wating for you.",
    },
    ErrorRow {
        code: 0x0C04,
        shown: Shown::Both,
        key: "UIIT_MSG_COS_CAN_NOT_ENTER_DUNGEON",
        fallback: "Cannot enter the dungeon while being on a vehicle to move or transport.",
    },
    ErrorRow {
        code: 0x0C08,
        shown: Shown::Both,
        key: "UIIT_MSG_SPECIALTY_ANNOUNCE_SELL_READY",
        fallback: "Special trader shops with Bargain goods will start in 30 minutes.",
    },
    ErrorRow {
        code: 0x0C09,
        shown: Shown::Both,
        key: "UIIT_MSG_SPECIALTY_ANNOUNCE_SELL_START",
        fallback: "Special trader shops with Bargain goods has started.",
    },
    ErrorRow {
        code: 0x0C0A,
        shown: Shown::Both,
        key: "UIIT_MSG_SPECIALTY_ANNOUNCE_SELL_END",
        fallback: "Special trader shops with Bargain goods has ended.",
    },
    ErrorRow {
        code: 0x0C10,
        shown: Shown::Both,
        key: "UIIT_TQ_F4_TELEPORT_OPEN",
        fallback: "Gate of Sarin Tribe has opened.",
    },
    ErrorRow {
        code: 0x0C11,
        shown: Shown::Both,
        key: "UIIT_TQ_F4_TELEPORT_CLOSE",
        fallback: "Gate of Sarin Tribe has closed.",
    },
    ErrorRow {
        code: 0x0C12,
        shown: Shown::Both,
        key: "UIIT_MSG_QUEST_ROC_APPEAR",
        fallback: "Gate of Roc Ruler is now open.",
    },
    ErrorRow {
        code: 0x0C13,
        shown: Shown::Both,
        key: "UIIT_MSG_QUEST_ROC_DISAPPEAR",
        fallback: "Gate of Roc Ruler is now close.",
    },
];

/// Category 24 — what the master of a job guild refuses, by 0xB0E1, 0xB0E2, 0xB0E3, 0xB0E5
/// and 0xB0E6, and the job's other refusals: a teleport with a transport (`0x4810`), a job
/// request that a quest blocks (`0x4817`), the thieves' town for another job (`0x4818`)
/// and a job suit without a guild (`0x4821`). Our server's `OTHER_GUILD`, `NO_JOB` and
/// `NO_REWARD`, which this client never asks for, have no text in the original either
/// [F OpenVSRO, e404152d5].
const JOB: &[ErrorRow] = &[
    ErrorRow {
        code: job_error::NOT_NEAR,
        shown: Shown::Line,
        key: "UIIT_MSG_STRGERR_INVALID_TARGET",
        fallback: "Cannot find target",
    },
    ErrorRow {
        code: job_error::NOT_ENOUGH_GOLD,
        shown: Shown::Both,
        key: "UIIT_MSG_INTERACTION_FAIL_NOT_ENOUGH_MONEY",
        fallback: "Not enough gold",
    },
    ErrorRow {
        code: 0x4810,
        shown: Shown::Both,
        key: "UIIT_MSG_INTERACTION_FAIL_CANT_USE_TELEPORT_WITH_TRADECART",
        fallback: "Cannot teleport while utilizing a transport.",
    },
    ErrorRow {
        code: 0x4817,
        shown: Shown::Both,
        key: "UIIT_MSG_INTERACTION_FAIL__REQUESTED_JOB_BLOCKED_BY_QUEST",
        fallback: "The requested order cannot be carried out.",
    },
    ErrorRow {
        code: 0x4818,
        shown: Shown::Both,
        key: "UIIT_INTERACTION_FAIL_ONLY_ROBBER_CAN_TELEPORT_TO_THIEFDEN",
        fallback: "Only players with the thief job or no job at all can be teleported to the thieves' town.",
    },
    ErrorRow {
        code: job_error::LEVEL_TOO_LOW,
        shown: Shown::Line,
        key: "UIIT_MSG_JOBGUILD_JOIN_ERR_LEVEL",
        fallback: "Can join the league from level 20 or above.",
    },
    ErrorRow {
        code: job_error::HAS_JOB,
        shown: Shown::Line,
        key: "UIIT_MSG_JOBGUILD_JOIN_ERR_OVERLAP",
        fallback: "Can only join one job league.",
    },
    ErrorRow {
        code: 0x4821,
        shown: Shown::Line,
        key: "UIIT_MSG_JOBITEM_WEAR_ERR_NOGUILD",
        fallback: "You have not joined a job league yet.",
    },
    ErrorRow {
        code: job_error::IN_SUIT,
        shown: Shown::Line,
        key: "UIIT_CTL_JOBGUILD_WITHD_ERR_WEARITEM",
        fallback: "Have not unequipped job cloth yet.",
    },
    ErrorRow {
        code: job_error::NO_ALIAS,
        shown: Shown::Line,
        key: "UIIT_MSG_ALIAS_CREATE_ERR_NOTRULE",
        fallback: "Name cannot be used.",
    },
    ErrorRow {
        code: job_error::LEFT_LATELY,
        shown: Shown::Line,
        key: "UIIT_MSG_JOBGUILD_JOIN_ERR_EXPIRE",
        fallback: "Cannot join a job league within 7 days after leaving a league.",
    },
    ErrorRow {
        code: job_error::ALIAS_TAKEN,
        shown: Shown::Line,
        key: "UIIT_MSG_ALIAS_CREATE_ERR_NAMEDULPLICATE",
        fallback: "Name already exists. Choose another name.",
    },
    ErrorRow {
        code: job_error::NAME_TAKEN,
        shown: Shown::Line,
        key: "UIIT_MSG_ALIAS_CREATE_ERR_NAMEDULPLICATE",
        fallback: "Name already exists. Choose another name.",
    },
    ErrorRow {
        code: job_error::NO_FORMER_JOB,
        shown: Shown::Line,
        key: "UIIT_MSG_JOBINFO_OLD_NOTEXIST",
        fallback: "There is no past job information.",
    },
    ErrorRow {
        code: job_error::ON_QUEST,
        shown: Shown::Line,
        key: "UIIT_MSG_JOBGUILD_WITHD_ERR_QUEST",
        fallback: "You are unble to withdraw from job guild during association quest.",
    },
];

/// Category 34 — the merchant for consigned goods refuses, by 0xB506 to 0xB50E. The
/// rows are the codes with a text that our server refuses with. Its other codes
/// (`0x0002`, `0x0003`, `0x7009`, `0x700C`, `0x700F`, `0x7010`, `0x7017`, `0x7018`)
/// have none in the original either [F OpenVSRO, e404152d5].
const CONSIGNMENT: &[ErrorRow] = &[
    ErrorRow {
        code: 0x7008,
        shown: Shown::Line,
        key: "UIIT_STT_OPEN_MARKET_ENTER_ERROR",
        fallback: "You have no or insufficient deposit to register the item(s).",
    },
    ErrorRow {
        code: 0x700A,
        shown: Shown::Line,
        key: "UIIT_STT_OPEN_MARKET_SELL_IMPOSSIBLE",
        fallback: "This item cannot be consigned.",
    },
    ErrorRow {
        code: 0x700D,
        shown: Shown::Line,
        key: "UIIT_MSG_GUILD_LACK_GOLD",
        fallback: "Item cannot be purchased due to lack of gold.",
    },
    ErrorRow {
        code: 0x700E,
        shown: Shown::Line,
        key: "UIIT_MSG_STRGERR_INVENTORY_FULL",
        fallback: "The inventory is full.",
    },
    ErrorRow {
        code: 0x7019,
        shown: Shown::Line,
        key: "UIIT_STT_OPEN_MARKET_BUYING_ERROR",
        fallback: "The item has expired or already sold and cannot be purchased.",
    },
    ErrorRow {
        code: 0x701A,
        shown: Shown::Line,
        key: "UIIT_STT_OPEN_MARKET_BUYING_ERROR",
        fallback: "The item has expired or already sold and cannot be purchased.",
    },
    ErrorRow {
        code: 0x701B,
        shown: Shown::Line,
        key: "UIIT_STT_OPEN_MARKET_FIND_ERROR",
        fallback: "Invalid search criteria.  Cannot search items.",
    },
    ErrorRow {
        code: 0x701C,
        shown: Shown::Line,
        key: "UIIT_STT_OPEN_MARKET_COST_OVER_ERROR",
        fallback: "The price range has been exceeded.",
    },
    ErrorRow {
        code: 0x701E,
        shown: Shown::Line,
        key: "UIIT_STT_OPEN_MARKET_RECEIPTED_ITEM_ERROR",
        fallback: "Settlement is in progress, or settlement has already been completed.",
    },
    ErrorRow {
        code: 0x701F,
        shown: Shown::Line,
        key: "UIIT_STT_OPEN_MARKET_CANCEL_ITEM_ERROR",
        fallback: "There are no items to cancel, or there is insufficient space in the inventory.",
    },
    ErrorRow {
        code: 0x7020,
        shown: Shown::Line,
        key: "UIIT_STT_OPEN_MARKET_CANCEL_ITEM_ERROR",
        fallback: "There are no items to cancel, or there is insufficient space in the inventory.",
    },
    ErrorRow {
        code: 0x7022,
        shown: Shown::Line,
        key: "UIIT_STT_OPEN_MARKET_ENTERD_PET_ERROR",
        fallback: "A pet that is being summoned cannot be registered.",
    },
];

/// What the systems of `app` refused.

/// Category 29: an action of an academy refused, by the codes our server sends. A target that is
/// busy (0x6806), a leader that is gone (0x680C) and an invitation that nobody answered (0x680E)
/// have no text in the original either [F OpenVSRO, e404152d5].
const ACADEMY: &[ErrorRow] = &[
    ErrorRow {
        code: 0x0003,
        shown: Shown::Line,
        key: "UIIT_STT_ERR_COMMON_INVALID_TARGET",
        fallback: "Invalid object",
    },
    ErrorRow {
        code: 0x6807,
        shown: Shown::Line,
        key: "UIIT_MSG_TC_ERROR_DIE_PASSING",
        fallback: "Registration approval process cannot be proceeded when dead.",
    },
    ErrorRow {
        code: 0x6809,
        shown: Shown::Line,
        key: "UIIT_MSG_TC_ERROR_OPEN_LEVEL",
        fallback: "Academy cannot be established because you do not meet the level requirements.",
    },
    ErrorRow {
        code: 0x680A,
        shown: Shown::Line,
        key: "UIIT_MSG_TC_ERROR_OPEN_GOLD",
        fallback: "Academy cannot be established due to insufficient amound of gold.",
    },
    ErrorRow {
        code: 0x680B,
        shown: Shown::Line,
        key: "UIIT_MSG_TC_ERROR_TRAININGCAMP_NOTHING",
        fallback: "Academy does not exist.",
    },
    ErrorRow {
        code: 0x680F,
        shown: Shown::Line,
        key: "UIIT_MSG_TC_ERROR_TRAININGCAMP_ALREADY_ENTRY",
        fallback: "You are already registered to an Academy.",
    },
    ErrorRow {
        code: 0x6810,
        shown: Shown::Line,
        key: "UIIT_MSG_TC_ERROR_SECOND_GUARDIAN_COUNT_OVER",
        fallback: "You have exceeded maximum number of Assistants Guardian.",
    },
    ErrorRow {
        code: 0x6811,
        shown: Shown::Line,
        key: "UIIT_MSG_TC_ERROR_INVITE_REJECTION",
        fallback: "Invitation has been refused.",
    },
    ErrorRow {
        code: 0x6812,
        shown: Shown::Line,
        key: "UIIT_MSG_TC_ERROR_OTHER_TRAININGCAMP_ENTRY",
        fallback: "The user belongs to another Academy.",
    },
    ErrorRow {
        code: 0x6815,
        shown: Shown::Line,
        key: "UIIT_MSG_TC_ERROR_ORDER_WORK",
        fallback: "Requested operation has failed.",
    },
    ErrorRow {
        code: 0x6816,
        shown: Shown::Line,
        key: "UIIT_MSG_TC_ERROR_ORDER_WORK",
        fallback: "Requested operation has failed.",
    },
    ErrorRow {
        code: ACADEMY_NO_NOTICE,
        shown: Shown::Line,
        key: "UIIT_MSG_GUILD_COMMON_NOTEXIST",
        fallback: "You have no notes.",
    },
    ErrorRow {
        code: 0x681A,
        shown: Shown::Line,
        key: "UIIT_MSG_TC_ERROR_GRADUATION_LEVER",
        fallback: "Your level does not meet the required level for graduation.",
    },
    ErrorRow {
        code: 0x681C,
        shown: Shown::Line,
        key: "UIIT_MSG_TC_ERROR_NOT_OPEN_7D",
        fallback: "Academy establishment will not be allowed for next 7 days after Academy disbandment.",
    },
    ErrorRow {
        code: 0x681D,
        shown: Shown::Line,
        key: "UIIT_MSG_TC_ERROR_NOT_DISORGANIZATION_7D",
        fallback: "Academy disbandment will not be allowed for next 7 days after Academy establishment.",
    },
    ErrorRow {
        code: 0x681E,
        shown: Shown::Line,
        key: "UIIT_MSG_TC_ERROR_NOT_ENTRY_24T",
        fallback: "After leaving the Academy, Guardian Assistants will not be allowed to rejoin an Academy for 72 hours, and 24 hours for Apprentices.",
    },
    ErrorRow {
        code: 0x681F,
        shown: Shown::Line,
        key: "UIIT_MSG_TC_ERROR_NOT_INVITE_24T",
        fallback: "Recruitment is not allowed for 24 hours after ban.",
    },
    ErrorRow {
        code: 0x6820,
        shown: Shown::Line,
        key: "UIIT_MSG_TC_ERROR_NOT_BAN_24T",
        fallback: "Ban is not allowed for 24 hours after recruitment.",
    },
    ErrorRow {
        code: 0x6821,
        shown: Shown::Line,
        key: "UIIT_MSG_TC_ERROR_NOT_OUT_24T",
        fallback: "Leaving the Academy is not allowed for 24 hours after registration.",
    },
    ErrorRow {
        code: 0x6822,
        shown: Shown::Line,
        key: "UIIT_MSG_TC_ERROR_POSIBLE_41L",
        fallback: "Forced graduation is possible from level 41.",
    },
    ErrorRow {
        code: 0x6823,
        shown: Shown::Line,
        key: "UIIT_MSG_TC_ERROR_JOB_DRESS",
        fallback: "Registration is not possible during equipment and unequipment of job items.",
    },
    ErrorRow {
        code: 0x6825,
        shown: Shown::Line,
        key: "UIIT_MSG_TC_ERROR_ALREADY_OPEN",
        fallback: "Academy has already been established.",
    },
    ErrorRow {
        code: 0x6826,
        shown: Shown::Line,
        key: "UIIT_MSG_TC_ERROR_NOT_INFORMATION",
        fallback: "No Academy information has been registered.",
    },
    ErrorRow {
        code: 0x6828,
        shown: Shown::Line,
        key: "UIIT_MSG_TC_ERROR_STUDENT_COUNT_OVER",
        fallback: "You have exceeded maximum number of Apprentice.",
    },
    ErrorRow {
        code: 0x6829,
        shown: Shown::Line,
        key: "UIIT_STT_TC_BAN_MACHING_ERROR",
        fallback: "To ban, you must first delete your matching registration.",
    },
    ErrorRow {
        code: 0x682A,
        shown: Shown::Line,
        key: "UIIT_MSG_TC_ERROR_INVITE_TYPE_DIFFERENT",
        fallback: "Cannot join due to different recruitment type.",
    },
];

/// Category 32: a smith does not give a costume a magic option (0x34AA), or the client did not
/// ask. The other codes of our server (`0x0002`, `0x0003`, `0x0009`), for what the window never
/// asks, have no text in the original either [F OpenVSRO, e404152d5].
const MAGIC_OPTION: &[ErrorRow] = &[
    ErrorRow {
        code: 0x0006,
        shown: Shown::Line,
        key: "UIIT_MSG_AVATAR_MAGICOPTION_ADD_ERORR",
        fallback: "Additional magic options cannot be granted.",
    },
    ErrorRow {
        code: 0x0008,
        shown: Shown::Line,
        key: "UIIT_STT_AVATAR_MAGICOPTION_ONLY_AVATAR",
        fallback: "Granting of magic option is only possible on avatar items.",
    },
    ErrorRow {
        code: 0x000A,
        shown: Shown::Line,
        key: "UIIT_STT_AVATAR_MAGICOPTION_WRONG",
        fallback: "Incorrect magic option.",
    },
];

/// Category 35 — the leader of a party cannot call a member into its part of the Forgotten World,
/// by 0xB51A. The codes of our server without a row here (2, 3, `0x1C10`, `0x1C32`, `0x1C35`,
/// `0x1C38`) have none in the original either [F OpenVSRO, e404152d5].
const PARTY_CALL: &[ErrorRow] = &[
    ErrorRow {
        code: 0x1C0B,
        shown: Shown::Line,
        key: "UIIT_MSG_INTERACTION_FAIL_IM_BUSY",
        fallback: "User is on other business.",
    },
    ErrorRow {
        code: 0x1C25,
        shown: Shown::Line,
        key: "UIIT_STT_PARTY_SUMMON_IMPOSSILBE_2",
        fallback: "The number of players allowed is at full.",
    },
    ErrorRow {
        code: 0x1C2B,
        shown: Shown::Line,
        key: "UIIT_STT_PARTY_SUMMON_IMPOSSILBE_4",
        fallback: "The target character is currently wearing a Job outfit.",
    },
    ErrorRow {
        code: 0x1C2C,
        shown: Shown::Line,
        key: "UIIT_STT_PARTY_SUMMON_IMPOSSILBE_3",
        fallback: "The level of the target character does not meet the level requirement for the dungeon.",
    },
    ErrorRow {
        code: 0x1C30,
        shown: Shown::Line,
        key: "UIIT_STT_PARTY_SUMMON_IMPOSSILBE_6",
        fallback: "The target character is on a transport.",
    },
    ErrorRow {
        code: 0x1C36,
        shown: Shown::Line,
        key: "UIIT_STT_PARTY_SUMMON_IMPOSSILBE_8",
        fallback: "The target character is dead.",
    },
    ErrorRow {
        code: 0x1C37,
        shown: Shown::Line,
        key: "UIIT_STT_PARTY_SUMMON_IMPOSSILBE_1",
        fallback: "The target character cannot be summoned for entry if the character is outside of a town.",
    },
    ErrorRow {
        code: 0x1C39,
        shown: Shown::Line,
        key: "UIIT_STT_PARTY_SUMMON_IMPOSSILBE_7",
        fallback: "The target character is in a guild war.",
    },
    ErrorRow {
        code: 0x1C3A,
        shown: Shown::Line,
        key: "UIIT_STT_PARTY_SUMMON_WAIT_ERR",
        fallback: "The summoning request is currently pending.",
    },
];

#[cfg(test)]
pub(crate) fn refusals_told(app: &mut App) -> Vec<Refusal> {
    app.world_mut()
        .resource_mut::<Messages<Refusal>>()
        .drain()
        .collect()
}
