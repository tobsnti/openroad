//! What a refusal tells the player.
//!
//! Idea: the original shows an error code through one function. The handler
//! that received it names an error category, and per category a table maps the
//! code to a `textuisystem` key and to where it is shown; a code without a row
//! shows nothing at all `[V original handler]`. This is that mechanism once:
//! whoever learns of a refusal writes [`Refusal`], and
//! `hud::system_message::refusals` shows it.
//! A category holds only the codes some consumer of ours can receive, each
//! with the original's key. The English after it is ours, for a player without
//! the data.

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
    /// The original's key and place, or `None` where it says nothing.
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
        fallback: "That item does not fit in this place.",
    },
    ErrorRow {
        code: 0x180E,
        shown: Shown::Line,
        key: "UIIT_MSG_STRGERR_EQUIPITEM",
        fallback: "You can't wear this item.",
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
        fallback: "You need a higher level to wear this item.",
    },
    ErrorRow {
        code: 0x1812,
        shown: Shown::Both,
        key: "UIIT_MSG_STRGERR_LOCKED_BY_OTHER_ONE",
        fallback: "That item belongs to another player.",
    },
    ErrorRow {
        code: 0x1814,
        shown: Shown::Line,
        key: "UIIT_MSG_STRGERR_ENABLEINPUT_FEWERTHAN_REMAIN",
        fallback: "Enter a number below what is left.",
    },
    ErrorRow {
        code: 0x1815,
        shown: Shown::Line,
        key: "UIIT_MSG_STRGERR_ENABLEINPUT_FEWERTHAN_REMAIN",
        fallback: "Enter a number below what is left.",
    },
    ErrorRow {
        code: 0x1816,
        shown: Shown::Both,
        key: "UIIT_MSG_STRGERR_GENDER_MISMATCH",
        fallback: "This item is made for the other gender.",
    },
    ErrorRow {
        code: 0x1818,
        shown: Shown::Line,
        key: "UIIT_MSG_COLLECTION_WINDOW_RECORD_ERR",
        fallback: "This talisman is already in your collection.",
    },
    ErrorRow {
        code: 0x1819,
        shown: Shown::Line,
        key: "UIIT_MSG_STRGERR_CAN_NOT_BE_MERGED",
        fallback: "This item does not stack.",
    },
    ErrorRow {
        code: 0x181A,
        shown: Shown::Line,
        key: "UIIT_MSG_STRGERR_TARGET_ITEM_STOCK_FULL",
        fallback: "That stack is already full.",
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
        fallback: "The trade did not go through.",
    },
    ErrorRow {
        code: 0x1820,
        shown: Shown::Both,
        key: "UIIT_MSG_STRGERR_CANNOT_DEAL_NORMALCY",
        fallback: "The trade did not go through.",
    },
    ErrorRow {
        code: 0x1821,
        shown: Shown::Both,
        key: "UIIT_MSG_STRGERR_TRADE_BAY_FULL",
        fallback: "There is no free slot left in the trade.",
    },
    ErrorRow {
        code: 0x1822,
        shown: Shown::Both,
        key: "UIIT_MSG_STRGERR_INVENTORY_FULL_DEAL_CANCEL",
        fallback: "Your bag is full, so the trade is off.",
    },
    ErrorRow {
        code: 0x1823,
        shown: Shown::Line,
        key: "UIIT_MSG_STRGERR_DEAL_FAIL_NON_ITEM",
        fallback: "There is nothing to trade.",
    },
    ErrorRow {
        code: 0x1826,
        shown: Shown::Line,
        key: "UIIT_MSG_STRGERR_TIMEOUT",
        fallback: "The other player did not answer your trade request in time.",
    },
    ErrorRow {
        code: 0x1827,
        shown: Shown::Line,
        key: "UIIT_MSG_STRGERR_CANNOT_FIND_TARGET",
        fallback: "The other player could not be found.",
    },
    ErrorRow {
        code: 0x1828,
        shown: Shown::Line,
        key: "UIIT_MSG_STRGERR_TRADING_DENIED",
        fallback: "The trade request was called off.",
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
        fallback: "The trade was called off.",
    },
    ErrorRow {
        code: 0x182C,
        shown: Shown::Line,
        key: "UIIT_MSG_STRGERR_TRADING_CANCELED_BY_USER",
        fallback: "The trade is off.",
    },
    ErrorRow {
        code: 0x182F,
        shown: Shown::Both,
        key: "UIIT_MSG_STRGERR_COUNTRY_MISMATCH",
        fallback: "This item is made for another race.",
    },
    ErrorRow {
        code: 0x1830,
        shown: Shown::Both,
        key: "UIIT_MSG_STRGERR_HIGHER_STRENGTH_REQUIRED",
        fallback: "You need more strength to wear this.",
    },
    ErrorRow {
        code: 0x1831,
        shown: Shown::Both,
        key: "UIIT_MSG_STRGERR_HIGHER_INTELLECT_REQUIRED",
        fallback: "You need more intellect to wear this.",
    },
    ErrorRow {
        code: 0x1832,
        shown: Shown::Both,
        key: "UIIT_MSG_STRGERR_CANT_MIX_EXCLUSIVE_ARMOR_TYPE",
        fallback: "You can't mix armor and garments.",
    },
    ErrorRow {
        code: 0x1834,
        shown: Shown::Line,
        key: "UIIT_MSG_STRGERR_STORAGE_OPERATION_BLOCKED",
        fallback: "You can't move or trade items right now.",
    },
    ErrorRow {
        code: 0x1835,
        shown: Shown::Both,
        key: "UIIT_MSG_STRGERR_CANT_USEITEM_WHILE_INTERACT",
        fallback: "Finish your trade or your talk before you use an item.",
    },
    ErrorRow {
        code: 0x1836,
        shown: Shown::Line,
        key: "UIIT_MSG_STRGERR_NOT_ENOUGH_OPPONENT_INV_SPACE",
        fallback: "The other player has no room in the bag for this item.",
    },
    ErrorRow {
        code: 0x1837,
        shown: Shown::Both,
        key: "UIIT_MSG_STRGERR_CANT_EQUIP_RAZED_ITEM",
        fallback: "A broken item can't be worn.",
    },
    ErrorRow {
        code: 0x1838,
        shown: Shown::Both,
        key: "UIIT_MSG_STRGERR_CANNOT_BE_DROPPED",
        fallback: "You can't throw this item away.",
    },
    ErrorRow {
        code: 0x1839,
        shown: Shown::Both,
        key: "UIIT_MSG_STRGERR_CANNOT_BE_PICKED",
        fallback: "You can't pick this item up.",
    },
    ErrorRow {
        code: 0x183A,
        shown: Shown::Both,
        key: "UIIT_MSG_STRGERR_CANNOT_BE_TRADED",
        fallback: "This item is not for trading.",
    },
    ErrorRow {
        code: 0x183B,
        shown: Shown::Both,
        key: "UIIT_MSG_STRGERR_CANNOT_DEAL_AT_SHOP",
        fallback: "This shop does not deal in that item.",
    },
    ErrorRow {
        code: 0x183C,
        shown: Shown::Both,
        key: "UIIT_STT_RENT_EQ_ITEM_USED_ERORR",
        fallback: "This rented item is not active or has run out.",
    },
    ErrorRow {
        code: 0x183D,
        shown: Shown::Both,
        key: "UIIT_STT_RENT_EXP_ITEM_USED_ERORR",
        fallback: "This rented item is not active or has run out.",
    },
    ErrorRow {
        code: 0x183E,
        shown: Shown::Both,
        key: "UIIT_MSG_STRGERR_CANNOT_BE_USED",
        fallback: "You can't use this item.",
    },
    ErrorRow {
        code: 0x183F,
        shown: Shown::Both,
        key: "UIIT_MSG_STRGERR_CANT_SELL_EQUIPED_ITEM",
        fallback: "Take the item off before you sell it.",
    },
    ErrorRow {
        code: 0x1843,
        shown: Shown::Both,
        key: "UIIT_MSG_STRGERR_INVALID_TARGET_STORAGE",
        fallback: "This item can't go into storage.",
    },
    ErrorRow {
        code: 0x1845,
        shown: Shown::Line,
        key: "UIIT_MSG_STRGERR_DEALER_DONT_TREAT_THIS_ITEM",
        fallback: "This shop does not deal in that item.",
    },
    ErrorRow {
        code: 0x1846,
        shown: Shown::Both,
        key: "UIIT_MSG_STRGERR_CANT_SWAP_JOBITEM",
        fallback: "Take off the old job item before you put on another.",
    },
    ErrorRow {
        code: 0x1847,
        shown: Shown::Both,
        key: "UIIT_MSG_STRGERR_WAIT_FOR_JOBCHANGE_COMPLETE",
        fallback: "Job gear stays on for 10 seconds after you put it on.",
    },
    ErrorRow {
        code: 0x1848,
        shown: Shown::Both,
        key: "UIIT_MSG_STRGERR_CANT_DETACH_JOBITEM_IN_BATTLESTATE",
        fallback: "You can take this off 20 seconds after a fight.",
    },
    ErrorRow {
        code: 0x1849,
        shown: Shown::Both,
        key: "UIIT_MSG_STRGERR_YOU_CANT_ACTIVATE_CART",
        fallback: "Only traders and thieves can call a transport.",
    },
    ErrorRow {
        code: 0x184A,
        shown: Shown::Line,
        key: "UIIT_MSG_NOT_ENOUGH_COIN",
        fallback: "You don't have the gold for this item.",
    },
    ErrorRow {
        code: 0x184D,
        shown: Shown::Line,
        key: "UIIT_MGS_ARENA_NOT_ENOUGH_COIN",
        fallback: "You don't have the coins for this item.",
    },
    ErrorRow {
        code: 0x184E,
        shown: Shown::Line,
        key: "UIIT_MSG_SPECIALTY_ERR_NOTTRADE",
        fallback: "Your level does not let you buy this.",
    },
    ErrorRow {
        code: 0x1850,
        shown: Shown::Line,
        key: "UIIT_MSG_STRGERR_YOU_CANT_DEAL_SPECIALTY",
        fallback: "This shop does not deal in special goods.",
    },
    ErrorRow {
        code: 0x185A,
        shown: Shown::Line,
        key: "UIIT_MSG_STRGERR_CANT_HAVE_CART",
        fallback: "Job gear stays on while your transport is out.",
    },
    ErrorRow {
        code: 0x185B,
        shown: Shown::Line,
        key: "UIIT_MSG_STRGERR_WAIT_FOR_REUSE_DELAY",
        fallback: "This item is not ready yet.",
    },
    ErrorRow {
        code: 0x185C,
        shown: Shown::Line,
        key: "UIIT_MSG_STRGERR_CANT_SUMMON_MULTIPLE_COSOBJ",
        fallback: "You can have only one transport out.",
    },
    ErrorRow {
        code: 0x185D,
        shown: Shown::Both,
        key: "UIIT_MSG_STRGERR_PREV_TELESCROLL_ALREADY_WORKING",
        fallback: "You are already on your way to another place.",
    },
    ErrorRow {
        code: 0x185E,
        shown: Shown::Line,
        key: "UIIT_MSG_STRGERR_CANT_TELEPORT_WITH_CART",
        fallback: "You can't teleport while your transport is out. A ferry will do.",
    },
    ErrorRow {
        code: 0x185F,
        shown: Shown::Both,
        key: "UIIT_MSG_STRGERR_REQUESTED_JOB_BLOCKED_BY_QUEST",
        fallback: "That can't be done right now.",
    },
    ErrorRow {
        code: 0x1860,
        shown: Shown::Line,
        key: "UIIT_MSG_STRGERR_ONLY_TRADER_CAN_BUY_SPECIALTY",
        fallback: "Special goods are only for active traders.",
    },
    ErrorRow {
        code: 0x1861,
        shown: Shown::Both,
        key: "UIIT_MSG_STRGERR_DONT_HAVE_ANY_TRADECART_TO_PICK_SPECIALTY",
        fallback: "You need a transport to pick up special goods.",
    },
    ErrorRow {
        code: 0x1862,
        shown: Shown::Line,
        key: "UIIT_MSG_STRGERR_YOUR_CARAVAN_ISNT_OWNER_OF_THIS_SPECIALTY",
        fallback: "Nobody in your party owns these special goods.",
    },
    ErrorRow {
        code: 0x1863,
        shown: Shown::Line,
        key: "UIIT_MSG_STRGERR_YOU_ARENT_BUYER_OF_THIS_SPECIALTY",
        fallback: "These special goods belong to another player.",
    },
    ErrorRow {
        code: 0x1865,
        shown: Shown::Line,
        key: "UIIT_MSG_STRGERR_CANT_DEAL_SPECIALTY_SINCE_TOO_FAR_FROM_CART",
        fallback: "Your transport is too far away to trade special goods.",
    },
    ErrorRow {
        code: 0x1866,
        shown: Shown::Line,
        key: "UIIT_MSG_STRGERR_ALL_JOB_ACTIVATION_PROHIBITED",
        fallback: "Pay your penalty before you take up a job.",
    },
    ErrorRow {
        code: 0x1867,
        shown: Shown::Line,
        key: "UIIT_MSG_STRGERR_CAN_ACTIVATE_ROBBER_ONLY",
        fallback: "You are wanted, so you can only work as a thief.",
    },
    ErrorRow {
        code: 0x1868,
        shown: Shown::Line,
        key: "UIIT_MSG_STRGERR_DEALER_DONT_TREAT_STOLEN_ITEM",
        fallback: "This shop does not take stolen goods. Sell them at the swag shop.",
    },
    ErrorRow {
        code: 0x186A,
        shown: Shown::Line,
        key: "UIIT_MSG_STRGERR_ONLY_ROBBER_CAN_USE_THIS_ITEM",
        fallback: "Only thieves can use this item.",
    },
    ErrorRow {
        code: 0x186B,
        shown: Shown::Line,
        key: "UIIT_MSG_STRGERR_CANT_OPERATE_REQUESTED_JOB_DURING_LOGOUT",
        fallback: "You can't do this while you are logging out.",
    },
    ErrorRow {
        code: 0x186C,
        shown: Shown::Both,
        key: "UIIT_MSG_STRGERR_HIGHER_LEVEL_REQUIRED_TO_USE_THISITEM",
        fallback: "You need a higher level to use this item.",
    },
    ErrorRow {
        code: 0x186D,
        shown: Shown::Line,
        key: "UIIT_MSG_STRGERR_CANT_DROP_EQUIPED_ITEM_DIRECTLY",
        fallback: "Take the item off before you drop it.",
    },
    ErrorRow {
        code: 0x186E,
        shown: Shown::Line,
        key: "UIIT_MSG_STRGERR_CANT_PICK_ITEM_WHILE_TELEPORT_WORK",
        fallback: "You can't pick up special goods once a return scroll takes you to the thief town.",
    },
    ErrorRow {
        code: 0x186F,
        shown: Shown::Line,
        key: "UIIT_MSG_STRGERR_ROBBER_CANT_PICK_HIS_ITEM",
        fallback: "As a thief you can't pick up goods you bought yourself.",
    },
    ErrorRow {
        code: 0x1870,
        shown: Shown::Both,
        key: "UIIT_MSG_STRGERR_WAIT_FOR_JOBITEM_DETACH_COMPLETE",
        fallback: "Wait 10 minutes after taking off job gear before you wear it again.",
    },
    ErrorRow {
        code: 0x1871,
        shown: Shown::Notice,
        key: "UIIT_MSG_CANNOT_BE_USED_ITEM_CART",
        fallback: "You need a transport for this.",
    },
    ErrorRow {
        code: 0x1872,
        shown: Shown::Both,
        key: "UIIT_MSG_STRGERR_POSSESSION_LIMIT_EXCEEDED",
        fallback: "You already have as many as you may carry.",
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
        fallback: "You already have all the quest items you need.",
    },
    ErrorRow {
        code: 0x1875,
        shown: Shown::Both,
        key: "UIIT_MSG_STRGERR_MURDERER_CANT_USE_PORTAL_SCROLL",
        fallback: "Murderers can't use a return scroll.",
    },
    ErrorRow {
        code: 0x1876,
        shown: Shown::Both,
        key: "UIIT_MSG_STRGERR_MURDERER_CANT_SUMMON_VEHICLE",
        fallback: "Murderers can't use a transport.",
    },
    ErrorRow {
        code: 0x1878,
        shown: Shown::Both,
        key: "UIIT_MSG_COS_CAN_NOT_CREATE_BATTLE",
        fallback: "Wait 20 seconds after a fight before you call a mount or a transport.",
    },
    ErrorRow {
        code: 0x1879,
        shown: Shown::Both,
        key: "UIIT_MSG_COS_CREATE_DUNGEON",
        fallback: "You can't call a mount or a transport in a dungeon.",
    },
    ErrorRow {
        code: 0x187A,
        shown: Shown::Both,
        key: "UIIT_MSG_COSPETERR_CANT_USEITEM",
        fallback: "You can't use this item right now.",
    },
    ErrorRow {
        code: 0x1880,
        shown: Shown::Both,
        key: "UIIT_MSG_STRGERR_NOT_ENOUGH_SILK_TO_BUY_ITEM",
        fallback: "You don't have enough silk to buy this.",
    },
    ErrorRow {
        code: 0x1882,
        shown: Shown::Line,
        key: "UIIT_MSG_STRGERR_CANT_MUTATE_EQUIPED_ITEM",
        fallback: "Take the item off before you use this on it.",
    },
    ErrorRow {
        code: 0x1885,
        shown: Shown::Line,
        key: "UIIT_MSG_STRGERR_CANT_FIND_LAST_TELEPOS",
        fallback: "Your recall point could not be found.",
    },
    ErrorRow {
        code: 0x1886,
        shown: Shown::Line,
        key: "UIIT_MSG_STRGERR_CANT_FIND_LAST_DIEDPOS",
        fallback: "The place of your last death is not known.",
    },
    ErrorRow {
        code: 0x1887,
        shown: Shown::Line,
        key: "UIIT_MSG_STRGERR_ONLY_THE_DEAD_CAN_USE_RESURRECT_SCROLL",
        fallback: "This only works when you are dead.",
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
        fallback: "You can't use this while you are dead.",
    },
    ErrorRow {
        code: 0x1892,
        shown: Shown::Line,
        key: "UIIT_MSG_CHAR_SKIN_ERR_ARMOR",
        fallback: "Take off all your gear and your avatar items before you change your character's gender.",
    },
    ErrorRow {
        code: 0x1893,
        shown: Shown::Line,
        key: "UIIT_MSG_STRGERR_MAX_TRADING_LIMIT_EXCEEDED",
        fallback: "On this server you can buy special goods up to trade level 3.",
    },
    ErrorRow {
        code: 0x1894,
        shown: Shown::Line,
        key: "UIIT_SKILL_USE_FAIL_OVERLAP",
        fallback: "This does not work with what is already active.",
    },
    ErrorRow {
        code: 0x1895,
        shown: Shown::Line,
        key: "UIIT_MSG_STRGERR_ROBBER_CANT_SUMMON_CART_IN_TOWN",
        fallback: "Thieves can't call a transport in town.",
    },
    ErrorRow {
        code: 0x189D,
        shown: Shown::Line,
        key: "UIIT_MSG_CANT_STRIP_TIME_COS_RECALL",
        fallback: "Transports are not allowed at this time.",
    },
    ErrorRow {
        code: 0x189E,
        shown: Shown::Line,
        key: "UIIT_MSG_JOBITEM_WEAR_ERR_NOJOB",
        fallback: "Join the job league before you wear its gear.",
    },
    ErrorRow {
        code: 0x189F,
        shown: Shown::Line,
        key: "UIIT_MSG_JOBITEM_WEAR_ERR_NOALIAS",
        fallback: "Create an alias before you wear job gear.",
    },
    ErrorRow {
        code: 0x18A0,
        shown: Shown::Line,
        key: "UIIT_MSG_JOBITEM_WEAR_ERR_PARTY",
        fallback: "Leave your party before you change job gear.",
    },
    ErrorRow {
        code: 0x18A1,
        shown: Shown::Line,
        key: "UIIT_MSG_JOBITEM_WEAR_ERR_CHAO",
        fallback: "Murderers can't wear job gear.",
    },
    ErrorRow {
        code: 0x18A2,
        shown: Shown::Line,
        key: "UIIT_MSG_JOBITEM_WEAR_ERR_NOPOSITION",
        fallback: "You can change job gear only in town.",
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
        fallback: "This pet is dead or its time has run out.",
    },
    ErrorRow {
        code: 0x18A5,
        shown: Shown::Both,
        key: "UIIT_MSG_COSPETERR_CANT_PETSUM_HIGHLEVEL",
        fallback: "This pet's level is higher than yours.",
    },
    ErrorRow {
        code: 0x18A9,
        shown: Shown::Both,
        key: "UIIT_MSG_COS_CANT_SUMMON_DUPLICATE_PETTYPE",
        fallback: "You already have a pet of this kind out.",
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
        fallback: "Not while your Free PvP mode is changing.",
    },
    ErrorRow {
        code: 0x18AF,
        shown: Shown::Line,
        key: "UIIT_MSG_SPECIALTY_ERR_NOTSELL",
        fallback: "There are no bargains on special goods right now.",
    },
    ErrorRow {
        code: 0x18B0,
        shown: Shown::Line,
        key: "UIIT_MSG_SPECIALTY_ERR_QUEST_NOTCOMPLETE",
        fallback: "Finish the trade quest first.",
    },
    ErrorRow {
        code: 0x18B1,
        shown: Shown::Both,
        key: "UIIT_MSG_COSPETERR_CANT_MOVETO_SUMITEM",
        fallback: "This item can't go into the pet's bag.",
    },
    ErrorRow {
        code: 0x18B2,
        shown: Shown::Both,
        key: "UIIT_MSG_COSPETERR_CANT_MOVETO_CHEST2",
        fallback: "Send your pet away before you store its summon item.",
    },
    ErrorRow {
        code: 0x18B3,
        shown: Shown::Both,
        key: "UIIT_MSG_COSPETERR_HGPFULL_NODRINK",
        fallback: "Your pet is not hungry, so it needs no HGP potion.",
    },
    ErrorRow {
        code: 0x18B6,
        shown: Shown::Both,
        key: "UIIT_MSG_COSPETERR_CANT_TRADE",
        fallback: "Send your pet away before you trade its summon item.",
    },
    ErrorRow {
        code: 0x18B7,
        shown: Shown::Both,
        key: "UIIT_MSG_COSPETERR_CANT_SELL_ACTIVATED_COSITEM",
        fallback: "Send your pet away before you sell its summon item.",
    },
    ErrorRow {
        code: 0x18B8,
        shown: Shown::Line,
        key: "UIIT_MSG_STRGERR_CANNOT_BE_USED",
        fallback: "You can't use this item.",
    },
    ErrorRow {
        code: 0x18BB,
        shown: Shown::Both,
        key: "UIIT_MSG_GUILD_ITEM_RIGHT_LIMIT",
        fallback: "You don't have the right to use this item.",
    },
    ErrorRow {
        code: 0x18BC,
        shown: Shown::Both,
        key: "UIIT_MSG_GUILD_ITEM_RIGHT_LIMIT",
        fallback: "You don't have the right to use this item.",
    },
    ErrorRow {
        code: 0x18BD,
        shown: Shown::Line,
        key: "UIIT_MSG_UNION_NOT_ERROR",
        fallback: "Your guild is not in a union.",
    },
    ErrorRow {
        code: 0x18BF,
        shown: Shown::Line,
        key: "UIIT_MSG_STRGERR_WAIT_FOR_REUSE_DELAY",
        fallback: "This item is not ready yet.",
    },
    ErrorRow {
        code: 0x18C1,
        shown: Shown::Line,
        key: "UIIT_MSG_GUILD_RECALL_ERROR",
        fallback:
            "The guild recall is not possible now, or the members can't follow it.",
    },
    ErrorRow {
        code: 0x18C2,
        shown: Shown::Line,
        key: "UIIT_MSG_GUILD_RECALL_ERROR",
        fallback:
            "The guild recall is not possible now, or the members can't follow it.",
    },
    ErrorRow {
        code: 0x18C4,
        shown: Shown::Line,
        key: "UIIT_MSG_GUILD_STORE_BUY_LIMIT",
        fallback: "You don't have the right to buy this item.",
    },
    ErrorRow {
        code: 0x18C5,
        shown: Shown::Line,
        key: "UIIT_MSG_GUILD_LACK_GP",
        fallback: "Your guild has too few points for this item.",
    },
    ErrorRow {
        code: 0x18C7,
        shown: Shown::Both,
        key: "UIIT_MSG_GUILD_RECALL_LIMIT",
        fallback: "The guild recall scroll only works in town.",
    },
    ErrorRow {
        code: 0x18C8,
        shown: Shown::Line,
        key: "UIIT_MSG_GUILD_SOLDIER_FREEPK_ERROR",
        fallback: "You can't call a guild mercenary in a PvP suit.",
    },
    ErrorRow {
        code: 0x18C9,
        shown: Shown::Line,
        key: "UIIT_MSG_GUILD_SOLDIER_SAME_SUMMON_LIMIT",
        fallback: "Another guild mercenary is already out.",
    },
    ErrorRow {
        code: 0x18CA,
        shown: Shown::Line,
        key: "UIIT_MSG_JOBITEM_WEAR_ERR_RIDE",
        fallback: "Get off before you change job gear.",
    },
    ErrorRow {
        code: 0x18CB,
        shown: Shown::Line,
        key: "UIIT_MSG_GUILD_SOLDIER_NOT_RIGHT",
        fallback: "You don't have the right to buy or use this.",
    },
    ErrorRow {
        code: 0x18D1,
        shown: Shown::Line,
        key: "UIIT_MSG_SPECIALTY_ERR_TRADESHOP",
        fallback: "Wait 10 minutes between two purchases of bargain goods.",
    },
    ErrorRow {
        code: 0x18D2,
        shown: Shown::Line,
        key: "UIIT_MSG_GUILD_SOLDIER_RACE_DIFFERENT",
        fallback: "A guild mercenary must be of the guild master's race.",
    },
    ErrorRow {
        code: 0x18D3,
        shown: Shown::Line,
        key: "UIIT_MSG_ERROR_RE_BUY_OBJECT_CANT",
        fallback: "You can't buy this item back.",
    },
    ErrorRow {
        code: 0x18D4,
        shown: Shown::Line,
        key: "UIIT_MSG_TC_LACK_HONOR_POINT",
        fallback: "You have too few honor points for this item.",
    },
    ErrorRow {
        code: 0x18D6,
        shown: Shown::Line,
        key: "UIIT_MSG_FORT_NOT_USE_ITEM",
        fallback: "You may not use these items.",
    },
    ErrorRow {
        code: 0x18D7,
        shown: Shown::Line,
        key: "UIIT_MSG_FORT_NOT_USE_ITEM",
        fallback: "You may not use these items.",
    },
    ErrorRow {
        code: 0x18D8,
        shown: Shown::Line,
        key: "UIIT_MSG_FORT_NOT_USE_ITEM",
        fallback: "You may not use these items.",
    },
    ErrorRow {
        code: 0x18D9,
        shown: Shown::Line,
        key: "UIIT_MSG_FORT_NOT_USE_ITEM",
        fallback: "You may not use these items.",
    },
    ErrorRow {
        code: 0x18DA,
        shown: Shown::Line,
        key: "UIIT_MSG_STRGERR_PARTY_INVENTORY_FULL",
        fallback: "The item was not handed out: that member's bag is full.",
    },
    ErrorRow {
        code: 0x18E0,
        shown: Shown::Line,
        key: "UIIT_STT_FORT_ITEMUSE_ERROR_POSITION",
        fallback: "You hold no position that allows these items.",
    },
    ErrorRow {
        code: 0x18E1,
        shown: Shown::Line,
        key: "UIIT_STT_FORT_ITEMUSE_ERROR_FORTIN",
        fallback: "These items only work inside the fortress.",
    },
    ErrorRow {
        code: 0x18E2,
        shown: Shown::Line,
        key: "UIIT_STT_FORT_ITEMUSE_ERROR_FORTPERIOD",
        fallback: "These items only work during a fortress war.",
    },
    ErrorRow {
        code: 0x18E3,
        shown: Shown::Line,
        key: "UIIT_STT_FORT_ITEMUSE_ERROR_ONLY_ATTGUILD",
        fallback: "Only the attackers can use this item.",
    },
    ErrorRow {
        code: 0x18E4,
        shown: Shown::Line,
        key: "UIIT_STT_FORT_ITEMUSE_ERROR_ONLY_DEFENGUILD",
        fallback: "Only the defenders can use this item.",
    },
    ErrorRow {
        code: 0x18E5,
        shown: Shown::Line,
        key: "UIIT_MSG_FORT_POSITION_GRANT_FAIL_05",
        fallback: "Your guild holds no fortress.",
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
        fallback: "You can't build any more structures.",
    },
    ErrorRow {
        code: 0x18EA,
        shown: Shown::Line,
        key: "UIIT_MSG_FORT_NOT_USE_ITEM",
        fallback: "You may not use these items.",
    },
    ErrorRow {
        code: 0x18EB,
        shown: Shown::Line,
        key: "UIIT_MSG_FORT_ITEMUSE_ERR_NOTPORTAL",
        fallback:
            "Return scrolls don't work in the fortress during the war.",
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
        fallback: "You can't summon anything during the fortress war.",
    },
    ErrorRow {
        code: 0x18EF,
        shown: Shown::Line,
        key: "UIIT_MSG_FORT_ITEMUSE_ERR_NUMLIMIT",
        fallback: "You already have as many guards and obstacles as you may place.",
    },
    ErrorRow {
        code: 0x18F1,
        shown: Shown::Line,
        key: "UIIT_MSG_FORT_STRUCTURE_ACTION_ERROR_ALREADY_BUILD",
        fallback: "This structure is already built.",
    },
    ErrorRow {
        code: 0x18F4,
        shown: Shown::Line,
        key: "UIIT_MSG_FORT_NOT_USE_ITEM",
        fallback: "You may not use these items.",
    },
    ErrorRow {
        code: 0x18F5,
        shown: Shown::Line,
        key: "UIIT_MSG_ITEM_USE_REVERSE_PORTAL_RETRUN_TO_INS",
        fallback: "This item does not work here.",
    },
    ErrorRow {
        code: 0x18F8,
        shown: Shown::Line,
        key: "UIIT_MSG_NASRUN_EXTENSION_ITEM_USE_AFTER_AWAKE",
        fallback: "Awaken the Devil's Spirit before you wear it.",
    },
    ErrorRow {
        code: 0x18F9,
        shown: Shown::Line,
        key: "UIIT_MSG_NASRUN_NOT_AWAKE_WEAR_ERROR",
        fallback: "This Devil's Spirit is asleep or its time is over.",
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
        fallback: "Your storage can't grow any further.",
    },
];

/// A devil's spirit that is awake goes neither into a trade nor into a stall.
const SPIRIT_IS_AWAKE: (&str, &str) = (
    "UIIT_CTL_NASRUN_NOT_TRADE",
    "An awake Devil's Spirit can't be traded. Wait until its time is over.",
);

/// What two codes of [`INTERACTION`] are told with, for a gate that wants a key and no suit.
const NOT_TO_THE_ROC: &str =
    "You can't enter: you wear a job suit, lack the Key of Bloodline or need a higher level.";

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
        fallback: "That is too far away.",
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
        fallback: "Busy with something else right now.",
    },
    ErrorRow {
        code: 0x1C10,
        shown: Shown::Both,
        key: "UIIT_MSG_INTERACTION_FAIL_CANT_USE_TELEPORT_WITH_TRADECART",
        fallback: "You can't teleport while you use a transport.",
    },
    ErrorRow {
        code: 0x1C11,
        shown: Shown::Both,
        key: "UIIT_MSG_INTERACTION_FAIL_CANNOT_BE_REPAIRED",
        fallback: "This item can't be repaired.",
    },
    ErrorRow {
        code: 0x1C12,
        shown: Shown::Both,
        key: "UIIT_MSG_INTERACTION_FAIL_CANNOT_BE_REVIVED",
        fallback: "This item can't be revived.",
    },
    ErrorRow {
        code: 0x1C13,
        shown: Shown::Both,
        key: "UIIT_MSG_INTERACTION_FAIL_TOO_FAR_FROM_TRADECART",
        fallback: "The dock is too far away to take the ferry.",
    },
    ErrorRow {
        code: 0x1C14,
        shown: Shown::Both,
        key: "UIIT_MSG_INTERACTION_FAIL_TELESCROLL_ALREADY_WORKING",
        fallback: "You are already on your way to another place.",
    },
    ErrorRow {
        code: 0x1C15,
        shown: Shown::Both,
        key: "UIIT_MSG_INTERACTION_FAIL_OUT_OF_REQUIRED_LEVEL_FOR_TELEPORT",
        fallback: "You need a higher level to travel there.",
    },
    ErrorRow {
        code: 0x1C16,
        shown: Shown::Both,
        key: "UIIT_MSG_INTERACTION_FAIL_MURDERER_CAN_USE_PORTAL_STRUCTURE",
        fallback: "Murderers can't pass the dimensional gate.",
    },
    ErrorRow {
        code: 0x1C17,
        shown: Shown::Both,
        key: "UIIT_MSG_INTERACTION_FAIL__REQUESTED_JOB_BLOCKED_BY_QUEST",
        fallback: "That can't be done right now.",
    },
    ErrorRow {
        code: 0x1C18,
        shown: Shown::Both,
        key: "UIIT_INTERACTION_FAIL_ONLY_ROBBER_CAN_TELEPORT_TO_THIEFDEN",
        fallback: "The thief town is open only to thieves and to players without a job.",
    },
    ErrorRow {
        code: 0x1C1A,
        shown: Shown::Both,
        key: "UIIT_MSG_FORT_ENTRANCE_FORTRESS_FAIL_01",
        fallback: "Take off your job suit before you enter the fortress.",
    },
    ErrorRow {
        code: 0x1C1B,
        shown: Shown::Both,
        key: "UIIT_MSG_FORT_PORTALSTONE_FAIL_04",
        fallback: "The fortress is full. Try again later.",
    },
    ErrorRow {
        code: 0x1C1C,
        shown: Shown::Both,
        key: "UIIT_MSG_FORT_ENTRANCE_FORTRESS_FAIL_02",
        fallback: "During the war only the guilds that hold or attack the fortress may enter.",
    },
    ErrorRow {
        code: 0x1C1E,
        shown: Shown::Both,
        key: "UIIT_MSG_FORT_ETC_ERR_CANT_ENTER_5MINBEFORE",
        fallback: "You can enter the fortress five minutes after it was taken.",
    },
    ErrorRow {
        code: 0x1C20,
        shown: Shown::Both,
        key: "UIIT_MSG_NEWBIE_RETURN_LV20_OVER",
        fallback: "This is only for players up to level 20.",
    },
    ErrorRow {
        code: 0x1C21,
        shown: Shown::Both,
        key: "UIIT_MSG_NEWBIE_RETURN_ERROR",
        fallback: "There is no return or death to go back to.",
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
        fallback: "It is full in there. You can't enter.",
    },
    ErrorRow {
        code: 0x1C26,
        shown: Shown::Line,
        key: "UIIT_MSG_EGYPT_MENU_ERROR_UNIONMEMBER",
        fallback: "This is for members only.",
    },
    ErrorRow {
        code: 0x1C27,
        shown: Shown::Line,
        key: "UIIT_MSG_EGYPT_TOMB_ENTRANCE_CONDITION_ERROR_01",
        fallback: "You can't go in there again today.",
    },
    ErrorRow {
        code: 0x1C28,
        shown: Shown::Line,
        key: "UIIT_MSG_EGYPT_TOMB_ENTRANCE_CONDITION_ERROR_02",
        fallback: "The leader of your party is not in there.",
    },
    ErrorRow {
        code: 0x1C29,
        shown: Shown::Line,
        key: "UIIT_MSG_INSTANCEDUNGEON_ERROR_MSG_01",
        fallback: "No more of these dungeons can be open. Try again later.",
    },
    ErrorRow {
        code: 0x1C2A,
        shown: Shown::Line,
        key: "UIIT_MSG_EGYPT_TOMB_ENTRANCE_CONDITION_ERROR_05",
        fallback: "You need a party of two or more to go in there.",
    },
    ErrorRow {
        code: 0x1C2B,
        shown: Shown::Line,
        key: "UIIT_MSG_FLAGWAR_GAME_JOB_NOT_ENTER",
        fallback: "You can't enter in Free PvP mode or in a job suit.",
    },
    ErrorRow {
        code: 0x1C2C,
        shown: Shown::Line,
        key: "UIIT_MSG_EGYPT_SHRINE_ENTRANCE_CONDITION_ERROR_01",
        fallback: "Your level is not right for that place.",
    },
    ErrorRow {
        code: 0x1C2D,
        shown: Shown::Line,
        key: "UIIT_MSG_EGYPT_SHRINE_ENTRANCE_CONDITION_ERROR_04",
        fallback: "The teams are uneven, so you can't go there.",
    },
    ErrorRow {
        code: 0x1C2E,
        shown: Shown::Line,
        key: "UIIT_MSG_EGYPT_SHRINE_ENTRANCE_CONDITION_ERROR_03",
        fallback: "You need a job suit to go there.",
    },
    ErrorRow {
        code: 0x1C2F,
        shown: Shown::Line,
        key: "UIIT_MSG_EGYPT_SHRINE_ENTRANCE_CONDITION_ERROR_02",
        fallback: "You may not go any further.",
    },
    ErrorRow {
        code: 0x1C30,
        shown: Shown::Line,
        key: "UIIT_MSG_INTERACTION_FAIL_CANT_USE_TELEPORT_WITH_RIDE",
        fallback: "You can't teleport while riding.",
    },
    ErrorRow {
        code: 0x1C31,
        shown: Shown::Line,
        key: "UIIT_MSG_INSTANCEDUNGEON_ERROR_MSG_02",
        fallback: "Leave this dungeon before you enter another one.",
    },
    ErrorRow {
        code: 0x1C32,
        shown: Shown::Line,
        key: "UIIT_MGS_ERR_GOD_LIMIT_TIME",
        fallback: "It is too early to enter this dungeon again.",
    },
    ErrorRow {
        code: 0x1C33,
        shown: Shown::Line,
        key: "UIIT_MGS_ERR_GOD_TELEPORT_HOLE_NOT_PARTY",
        fallback: "You need a party to use a Dimension Hole.",
    },
    ErrorRow {
        code: 0x1C34,
        shown: Shown::Line,
        key: "UIIT_MSG_PARTYMATCH_RECORD_ERROR_PARTYLEADER",
        fallback: "Only the party leader can do this.",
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
        fallback: "Your guild holds no fortress.",
    },
    ErrorRow {
        code: 0x2807,
        shown: Shown::Line,
        key: "UIIT_MSG_FORT_ETC_ERROR_ONLYGUILDMASTER_ACTION",
        fallback: "Only the guild master can do this.",
    },
    ErrorRow {
        code: 0x2808,
        shown: Shown::Line,
        key: "UIIT_MSG_FORT_MANAGER_TAX_ERROR_01",
        fallback: "Tax matters are closed at this time.",
    },
    ErrorRow {
        code: 0x2809,
        shown: Shown::Line,
        key: "UIIT_MSG_FORT_MANAGER_EMPLOY_DUPLICATE",
        fallback: "This NPC already works for you.",
    },
    ErrorRow {
        code: 0x280B,
        shown: Shown::Line,
        key: "UIIT_MSG_FORT_ETC_ERROR_NOTJOINGUILD",
        fallback: "You have no guild yet.",
    },
    ErrorRow {
        code: 0x280C,
        shown: Shown::Line,
        key: "UIIT_MSG_FORT_ETC_ERROR_TOOLESSGUILDLV",
        fallback: "Your guild's level is too low.",
    },
    ErrorRow {
        code: 0x280D,
        shown: Shown::Line,
        key: "UIIT_MSG_FORT_ETC_ERROR_TOOLESSGUILDMB",
        fallback: "Your guild has too few members.",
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
        fallback: "Your guild is already signed up for the fortress war.",
    },
    ErrorRow {
        code: 0x2811,
        shown: Shown::Line,
        key: "UIIT_MSG_FORT_ETC_ERROR_ALREADYPOSSESSFORT",
        fallback: "Your guild already holds a fortress.",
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
        fallback: "You can't sign up for the fortress war at this time.",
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
        fallback: "The tax rate is already at that value.",
    },
    ErrorRow {
        code: 0x2813,
        shown: Shown::Line,
        key: "UIIT_MSG_FORT_OFFICIAL_FORTWAR_APPLY_ERROR_01",
        fallback: "You are not signed up for the fortress war.",
    },
    ErrorRow {
        code: 0x2827,
        shown: Shown::Line,
        key: "UIIT_MSG_FORT_STRUCTURE_ACTION_ERROR_02",
        fallback: "You may not use this structure.",
    },
    ErrorRow {
        code: 0x2828,
        shown: Shown::Line,
        key: "UIIT_MSG_FORT_STRUCTURE_ACTION_ERROR_02",
        fallback: "You may not use this structure.",
    },
    ErrorRow {
        code: 0x283C,
        shown: Shown::Line,
        key: "UIIT_MSG_FORT_STRUCTURE_ACTION_ERROR_02",
        fallback: "You may not use this structure.",
    },
    ErrorRow {
        code: 0x2829,
        shown: Shown::Line,
        key: "UIIT_MSG_FORT_STRUCTURE_ACTION_ERROR_03",
        fallback: "This structure can't be targeted.",
    },
    ErrorRow {
        code: 0x282A,
        shown: Shown::Line,
        key: "UIIT_MSG_FORT_STRUCTURE_ACTION_ERROR_04",
        fallback: "This only works on fortress flags and guards.",
    },
    ErrorRow {
        code: 0x282B,
        shown: Shown::Line,
        key: "UIIT_MSG_FORT_STRUCTURE_ACTION_ERROR_05",
        fallback: "This only works on command posts and obstacles.",
    },
    ErrorRow {
        code: 0x282C,
        shown: Shown::Line,
        key: "UIIT_MSG_FORT_STRUCTURE_ACTION_ERROR_06",
        fallback: "You can't do that here.",
    },
    ErrorRow {
        code: 0x282D,
        shown: Shown::Line,
        key: "UIIT_MSG_FORT_STRUCTURE_ACTION_ERROR_06",
        fallback: "You can't do that here.",
    },
    ErrorRow {
        code: 0x282E,
        shown: Shown::Line,
        key: "UIIT_MSG_FORT_STRUCTURE_ACTION_ERROR_06",
        fallback: "You can't do that here.",
    },
    ErrorRow {
        code: 0x282F,
        shown: Shown::Line,
        key: "UIIT_MSG_FORT_STRUCTURE_ACTION_ERROR_06",
        fallback: "You can't do that here.",
    },
    ErrorRow {
        code: 0x2818,
        shown: Shown::Line,
        key: "UIIT_MSG_FORT_ETC_ERROR_WRONGACTION_FORTWAR",
        fallback: "You can't do that during the fortress war.",
    },
    ErrorRow {
        code: 0x280A,
        shown: Shown::Line,
        key: "UIIT_MSG_FORT_SMITH_PRODUCT_ERROR_01",
        fallback: "Production or training is already running.",
    },
    ErrorRow {
        code: 0x280E,
        shown: Shown::Line,
        key: "UIIT_MSG_ERROR_GUILD_LEVEL_UP_GP_DEFICIT",
        fallback: "Your guild needs more GP to reach the next level.",
    },
    ErrorRow {
        code: 0x2816,
        shown: Shown::Line,
        key: "UIIT_MSG_FORT_SMITH_PRODUCT_ERROR_02",
        fallback: "That is too many to make or train at once.",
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
        fallback: "Nothing is being made right now.",
    },
    ErrorRow {
        code: 0x281A,
        shown: Shown::Line,
        key: "UIIT_MSG_FORT_SMITH_PRODUCT_ERROR_04",
        fallback: "The item is not finished yet.",
    },
    ErrorRow {
        code: 0x281B,
        shown: Shown::Line,
        key: "UIIT_MSG_FORT_SMITH_PRODUCT_ERROR_05",
        fallback: "That is more than you can collect.",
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
        fallback: "You did not get the items.",
    },
    ErrorRow {
        code: 0x281E,
        shown: Shown::Line,
        key: "UIIT_MSG_FORT_STRUCTURE_ACTION_ERROR_01",
        fallback: "Structures can't be built, repaired or upgraded now.",
    },
    ErrorRow {
        code: 0x281F,
        shown: Shown::Line,
        key: "UIIT_MSG_FORT_STRUCTURE_ACTION_ERROR_01",
        fallback: "Structures can't be built, repaired or upgraded now.",
    },
    ErrorRow {
        code: 0x2820,
        shown: Shown::Line,
        key: "UIIT_MSG_FORT_STRUCTURE_ACTION_ERROR_01",
        fallback: "Structures can't be built, repaired or upgraded now.",
    },
    ErrorRow {
        code: 0x2821,
        shown: Shown::Line,
        key: "UIIT_MSG_FORT_STRUCTURE_ACTION_ERROR_01",
        fallback: "Structures can't be built, repaired or upgraded now.",
    },
    ErrorRow {
        code: 0x2822,
        shown: Shown::Line,
        key: "UIIT_MSG_FORT_STRUCTURE_ACTION_ERROR_01",
        fallback: "Structures can't be built, repaired or upgraded now.",
    },
    ErrorRow {
        code: 0x2823,
        shown: Shown::Line,
        key: "UIIT_MSG_FORT_STRUCTURE_ACTION_ERROR_01",
        fallback: "Structures can't be built, repaired or upgraded now.",
    },
    ErrorRow {
        code: 0x2824,
        shown: Shown::Line,
        key: "UIIT_MSG_FORT_STRUCTURE_ACTION_ERROR_01",
        fallback: "Structures can't be built, repaired or upgraded now.",
    },
    ErrorRow {
        code: 0x2825,
        shown: Shown::Line,
        key: "UIIT_MSG_FORT_STRUCTURE_ACTION_ERROR_01",
        fallback: "Structures can't be built, repaired or upgraded now.",
    },
    ErrorRow {
        code: 0x2826,
        shown: Shown::Line,
        key: "UIIT_MSG_FORT_STRUCTURE_ACTION_ERROR_01",
        fallback: "Structures can't be built, repaired or upgraded now.",
    },
    ErrorRow {
        code: 0x2831,
        shown: Shown::Line,
        key: "UIIT_MSG_FORT_STRUCTURE_ACTION_ERROR_01",
        fallback: "Structures can't be built, repaired or upgraded now.",
    },
    ErrorRow {
        code: 0x2832,
        shown: Shown::Line,
        key: "UIIT_MSG_FORT_STRUCTURE_ACTION_ERROR_01",
        fallback: "Structures can't be built, repaired or upgraded now.",
    },
    ErrorRow {
        code: 0x2830,
        shown: Shown::Line,
        key: "UIIT_MSG_FORT_BATTLEAIDE_REPAIR_FAIL",
        fallback: "You can't afford the repair.",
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
        fallback: "You need a higher level for this.",
    },
    ErrorRow {
        code: 0x2835,
        shown: Shown::Line,
        key: "UIIT_MSG_FORT_BATTLEAIDE_UPGRADE_FAIL",
        fallback: "You can't afford the upgrade.",
    },
    ErrorRow {
        code: 0x2836,
        shown: Shown::Line,
        key: "UIIT_MSG_FORT_BATTLEAIDE_UPGRADE_FAIL",
        fallback: "You can't afford the upgrade.",
    },
    ErrorRow {
        code: 0x2837,
        shown: Shown::Line,
        key: "UIIT_MSG_FORT_BATTLEAIDE_UPGRADE_FAIL3",
        fallback: "These structures can't be upgraded yet.",
    },
    ErrorRow {
        code: 0x2839,
        shown: Shown::Line,
        key: "UIIT_MSG_FORT_BATTLEAIDE_UPGRADE_FAIL4",
        fallback: "Only an undamaged structure can be upgraded.",
    },
    ErrorRow {
        code: 0x2840,
        shown: Shown::Line,
        key: "UIIT_MSG_FORTRESS_ERR_NOT_FOUND_BLESS_BUFF",
        fallback: "The fortress has no such blessing.",
    },
    ErrorRow {
        code: 0x2841,
        shown: Shown::Line,
        key: "UIIT_MSG_FORTRESS_ERR_CANT_ENGAGE_BLESS_BUFF",
        fallback: "The blessing has no effect on you.",
    },
    ErrorRow {
        code: 0x2842,
        shown: Shown::Line,
        key: "UIIT_MSG_FORTRESS_ERR_NOT_FOUND_DUNGEON",
        fallback: "There is no data on the fortress dungeon.",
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
        fallback: "The Cave of Discipline could not be made.",
    },
    ErrorRow {
        code: 0x2846,
        shown: Shown::Line,
        key: "UIIT_MSG_FORTRESS_ERR_FAILED_ENTRY_DUNGEON",
        fallback: "You could not get into the Cave of Discipline.",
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
        fallback: "This skill is not ready yet.",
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
        fallback: "Take off your job suit before you return to the fortress.",
    },
    ErrorRow {
        code: 0x7C07,
        shown: Shown::Line,
        key: "UIIT_MSG_FORT_PORTALSTONE_FAIL_03",
        fallback: "Your guild holds no fortress to return to.",
    },
    ErrorRow {
        code: 0x7C08,
        shown: Shown::Line,
        key: "UIIT_MSG_FORT_PORTALSTONE_FAIL_01",
        fallback: "It is too early to return to the fortress.",
    },
    ErrorRow {
        code: 0x7C09,
        shown: Shown::Line,
        key: "UIIT_MSG_FORT_STRUCTURE_ACTION_ERROR_06",
        fallback: "You can't do that here.",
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
        fallback: "You don't have enough MP for this.",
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
        fallback: "You need a higher level for this.",
    },
    ErrorRow {
        code: 0x300C,
        shown: Shown::Line,
        key: "UIIT_SKILL_USE_FAIL_OVERLAP",
        fallback: "This does not work with what is already active.",
    },
    ErrorRow {
        code: SKILL_WRONG_WEAPON,
        shown: Shown::Notice,
        key: "UIIT_SKILL_USE_FAIL_WRONGWEAPON",
        fallback: "This skill needs other gear than you wear.",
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
        fallback: "Your weapon is broken.",
    },
    ErrorRow {
        code: 0x3010,
        shown: Shown::Notice,
        key: "UIIT_SKILL_USE_FAIL_PATH_INTERRUPTED",
        fallback: "Something is in the way.",
    },
    ErrorRow {
        code: SKILL_NO_TARGET,
        shown: Shown::Line,
        key: "UIIT_SKILL_USE_FAIL_NONESELECTETARGET",
        fallback: "Choose a target first.",
    },
    ErrorRow {
        code: 0x3012,
        shown: Shown::Notice,
        key: "UIIT_SKILL_USE_FAIL_RESURRECT",
        fallback: "You can't resurrect a player above your level.",
    },
    ErrorRow {
        code: SKILL_NOT_ENOUGH_HP,
        shown: Shown::Notice,
        key: "UIIT_SKILL_USE_FAIL_NOTENOUGHHP",
        fallback: "You don't have enough HP for this.",
    },
    ErrorRow {
        code: 0x3014,
        shown: Shown::Line,
        key: "UIIT_MSG_SKILL_USE_FAIL_DAILY_PKLIMIT_EXCEEDED",
        fallback: "Your 15 PK points for today are used up, so you can't strike first.",
    },
    ErrorRow {
        code: 0x3015,
        shown: Shown::Line,
        key: "UIIT_MSG_SKILL_USE_FAIL_TOTAL_PKLIMIT_EXCEEDED",
        fallback: "Your murderer points are too high to attack.",
    },
    ErrorRow {
        code: 0x3016,
        shown: Shown::Line,
        key: "UIIT_MSG_SKILL_USE_FAIL_YOUR_LEVEL_TOO_LOW_TO_PK",
        fallback: "You need a higher level for PK.",
    },
    ErrorRow {
        code: 0x3017,
        shown: Shown::Line,
        key: "UIIT_MSG_SKILL_USE_FAIL_TARGET_LEVEL_TOO_LOW_TO_PK",
        fallback: "The level is too low for an attack.",
    },
    ErrorRow {
        code: 0x3018,
        shown: Shown::Both,
        key: "UIIT_MSG_SKILL_USE_FAIL_ITS_NOT_A_BATTLE_FIELD",
        fallback: "No fighting in the safe zone.",
    },
    ErrorRow {
        code: 0x3020,
        shown: Shown::Both,
        key: "UIIT_MSG_SKILL_USE_FAIL_CANT_ATTACK_TEMPORARILY",
        fallback: "For 5 seconds nobody can hit you, and you can't attack.",
    },
    ErrorRow {
        code: 0x3022,
        shown: Shown::Both,
        key: "UIIT_MSG_SKILL_USE_FAIL_CANT_ATTACK_PARTY_MEMBER",
        fallback: "You can't attack your own party.",
    },
    ErrorRow {
        code: 0x3024,
        shown: Shown::Both,
        key: "UIIT_MSG_SKILL_USE_FAIL_CANT_ATTACK_CARAVAN_LEVEL1",
        fallback: "A one-star trade can't be attacked, neither the trader nor the transport.",
    },
    ErrorRow {
        code: 0x3029,
        shown: Shown::Line,
        key: "UIIT_STT_SKILL_USE_FAIL_OVERLAP_COUNT",
        fallback: "This skill already has as many players as it can take.",
    },
    // Who goes about as a monster has no skills, and a berserk one goes about as nobody else.
    ErrorRow {
        code: 0x3030,
        shown: Shown::Line,
        key: "UIIT_STT_EU_BAN_TRANS_SKILL",
        fallback: "You can't use this skill while transformed.",
    },
    ErrorRow {
        code: 0x3031,
        shown: Shown::Line,
        key: "UIIT_STT_EU_BAN_HAWN_TRANS",
        fallback: "You can't use this skill while berserk.",
    },
    ErrorRow {
        code: 0x3032,
        shown: Shown::Line,
        key: "UIIT_STT_SKILL_USE_FAIL_MUSICAL_RANGE",
        fallback: "This only works where music is played.",
    },
    ErrorRow {
        code: 0x3033,
        shown: Shown::Line,
        key: "UIIT_STT_SKILL_USE_FAIL_MONSTER_CLASS",
        fallback: "This skill only works on normal monsters.",
    },
    ErrorRow {
        code: 0x3035,
        shown: Shown::Line,
        key: "UIIT_STT_SKILL_USE_FAIL_TARGET_LV",
        fallback: "The target's level is too high for this skill.",
    },
    ErrorRow {
        code: 0x3039,
        shown: Shown::Line,
        key: "UIIT_SKILL_USE_FAIL_DUPLICATE",
        fallback:
            "You can't use this while you or the other player works a job or is in Free PvP mode.",
    },
    ErrorRow {
        code: 0x303C,
        shown: Shown::Line,
        key: "UIIT_MSG_FORT_BATTLE_ERR_CANT_ATTACK_ALLYGUILD",
        fallback: "You can't attack an allied guild in the fortress war.",
    },
    ErrorRow {
        code: 0x303E,
        shown: Shown::Line,
        key: "UIIT_MSG_FORT_BATTLE_ERR_CAN_ATTACK_DEFGUILD",
        fallback: "You can attack only the defenders.",
    },
    ErrorRow {
        code: 0x303F,
        shown: Shown::Line,
        key: "UIIT_MSG_FORT_BATTLE_ERR_CAN_ATTACK_ATTGUILD",
        fallback: "You can attack only the besiegers.",
    },
    ErrorRow {
        code: 0x3040,
        shown: Shown::Line,
        key: "UIIT_MSG_FORT_STRUCTURE_ACTION_ERROR_NOTDESTROYGUARD",
        fallback: "Destroy all the guard towers first. They seal the heart of the fortress.",
    },
    ErrorRow {
        code: 0x3041,
        shown: Shown::Line,
        key: "UIIT_MSG_FORT_BATTLE_ERR_CAN_ONLYPERIODFORT",
        fallback: "Fortress structures can be attacked only during the war.",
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
        fallback: "The seal on the heart is just opening. Wait before you attack it.",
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
        fallback: "You need more strength to learn this skill.",
    },
    ErrorRow {
        code: 0x3404,
        shown: Shown::Line,
        key: "UIIT_STT_SKILL_LEARN_INT_INSUFFICIENCY",
        fallback: "You need more intellect to learn this skill.",
    },
    ErrorRow {
        code: 0x340A,
        shown: Shown::Line,
        key: "UIIT_STT_SKILL_POINT_INSUFFICIENCY",
        fallback: "You don't have the skill points for this skill.",
    },
];

/// Category 7 — a mastery does not rise, by 0xB0A2 [F OpenVSRO, e404152d5].
const MASTERY_LEARN: &[ErrorRow] = &[
    ErrorRow {
        code: 0x3802,
        shown: Shown::Line,
        key: "UIIT_STT_SKILL_POINT_INSUFFICIENCY_MASTERY",
        fallback: "You don't have the skill points for this mastery.",
    },
    ErrorRow {
        code: 0x3804,
        shown: Shown::Line,
        key: "UIIT_STT_SKILL_LEARN_MASTERY_LIMIT",
        fallback: "This mastery is at its limit.",
    },
    ErrorRow {
        code: 0x3805,
        shown: Shown::Both,
        key: "UIIT_STT_SKILL_LEARN_MASTERY_TOTAL_LIMIT",
        fallback: "All your masteries together are at their limit.",
    },
];

/// Category 8 — a potion does not take a skill or a mastery back, by 0xB202 and 0xB203
/// [F OpenVSRO, e404152d5].
const SKILL_WITHDRAWAL: &[ErrorRow] = &[
    ErrorRow {
        code: 0x7801,
        shown: Shown::Line,
        key: "UIIT_MSG_WITHDRAW_SKILL_FAIL_NOT_LEARN",
        fallback: "You don't know this skill yet.",
    },
    ErrorRow {
        code: 0x7802,
        shown: Shown::Line,
        key: "UIIT_MSG_WITHDRAW_SKILL_FAIL_INVALID_LEVEL",
        fallback: "The skill is already below that level.",
    },
    ErrorRow {
        code: 0x7803,
        shown: Shown::Line,
        key: "UIIT_MSG_WITHDRAW_SKILL_FAIL_UNKNOWN",
        fallback: "The skill could not be taken back.",
    },
    ErrorRow {
        code: 0x7804,
        shown: Shown::Line,
        key: "UIIT_MSG_WITHDRAW_SKILL_FAIL_NOT_ENOUGH_GOLD",
        fallback: "You don't have the gold to take this skill back.",
    },
    ErrorRow {
        code: 0x7805,
        shown: Shown::Line,
        key: "UIIT_MSG_WITHDRAW_SKILL_FAIL_NOT_ENOUGH_POTION",
        fallback: "You don't have enough Liquid of Refreshment to take this skill back.",
    },
    ErrorRow {
        code: 0x7806,
        shown: Shown::Line,
        key: "UIIT_MSG_WITHDRAW_SKILL_FAIL_DEPENDANCY_LIMIT",
        fallback: "Another skill builds on this one.",
    },
];

const NO_LONGER_THE_SAME: &str = "The item has changed since your search. Nothing was bought.";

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
        fallback: "That is too far away.",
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
        fallback: "The price must lie between 1 and 1 billion gold.",
    },
    ErrorRow {
        code: 0x3C0C,
        shown: Shown::Line,
        key: "UIIT_MSG_FLEAMARKET_ERR_NOTHING_TO_SELL",
        fallback: "Put something up for sale before you open the stall.",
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
        fallback: "You don't have enough gold.",
    },
    ErrorRow {
        code: 0x3C12,
        shown: Shown::Line,
        key: "UIIT_MSG_FLEAMARKET_ERR_INVENTORY_FULL",
        fallback: "Your bag has no room for this.",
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
        fallback: "You can't open a stall right now.",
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
        fallback: "The stall is full, 8 visitors are the limit.",
    },
    ErrorRow {
        code: 0x3C2B,
        shown: Shown::Line,
        key: "UIIT_MSG_FLEAMARKET_ERR_INVALID_HOST_STATE",
        fallback: "The owner is still setting up the stall.",
    },
    ErrorRow {
        code: 0x3C2C,
        shown: Shown::Line,
        key: "UIIT_MSG_FLEAMARKET_ERR_CUSTOMER_BANNED",
        fallback:
            "The owner banned you from the stall. This does not work yet and will come later.",
    },
    ErrorRow {
        code: 0x3C34,
        shown: Shown::Line,
        key: "UIIT_MSG_FLEAMARKET_ERR_CANT_OPEN_MARKET_IN_RIDESTATE",
        fallback: "Get off your mount before you open a stall.",
    },
    ErrorRow {
        code: 0x3C38,
        shown: Shown::Line,
        key: "UIIT_MSG_FLEAMARKET_ERR_NOT_ALLOWED_FMARKETNAME",
        fallback: "The stall's name has letters that are not allowed.",
    },
    ErrorRow {
        code: 0x3C39,
        shown: Shown::Both,
        key: "UIIT_MSG_FLEAMARKET_ERR_CANT_OPEN_MARKET_MURDERER",
        fallback: "Murderers can't open a stall.",
    },
    ErrorRow {
        code: 0x3C3B,
        shown: Shown::Line,
        key: "UIIT_MSG_FREEMARKET_NOTUSE_JOB",
        fallback: "No stall while your job is active.",
    },
    ErrorRow {
        code: 0x3C41,
        shown: Shown::Line,
        key: "UIIT_MSG_WARENETWORK_ERROR_FAIL",
        fallback: "The item could not be put on the stall network.",
    },
    ErrorRow {
        code: 0x3C46,
        shown: Shown::Both,
        key: "UIIT_MSG_WARENETWORK_SCAN_FAIL",
        fallback: "Too many players are searching right now.",
    },
    ErrorRow {
        code: 0x3C49,
        shown: Shown::Both,
        key: "UIIT_MSG_WARENETWORK_USE_CITY",
        fallback: "The stall network only works in town.",
    },
    ErrorRow {
        code: 0x3C4A,
        shown: Shown::Line,
        key: "UIIT_MSG_WARENETWORK_USE_CITY",
        fallback: "The stall network only works in town.",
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
        fallback: "You don't have enough gold.",
    },
    ErrorRow {
        code: 0x3C53,
        shown: Shown::Line,
        key: "UIIT_MSG_FLEAMARKET_ERR_INVENTORY_FULL",
        fallback: "Your bag has no room for this.",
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
        fallback: "Finish your alchemy before you open a stall.",
    },
];

/// Category 15 — a logout, or the end of its countdown, refused by 0xB005 or
/// 0xB006. The original has these two and no other [F OpenVSRO, e404152d5].
const LOGOUT: &[ErrorRow] = &[
    ErrorRow {
        code: 0x0801,
        shown: Shown::Notice,
        key: "UIIT_MSG_LOGOUT_ERR_CANT_LOGOUT_IN_BATTLE_STATE",
        fallback: "You can't leave the game in a fight.",
    },
    ErrorRow {
        code: 0x0802,
        shown: Shown::Both,
        key: "UIIT_MSG_LOGOUT_ERR_CANT_LOGOUT_WHILE_TELEPORT_WORKING",
        fallback: "You can't leave the game while you teleport.",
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
        fallback: "That player is busy.",
    },
    ErrorRow {
        code: 0x4C0A,
        shown: Shown::Line,
        key: "UIIT_MSG_GUILDERR_TOO_LOW_CREATOR_LEVEL",
        fallback: "You need a higher level to found a guild.",
    },
    ErrorRow {
        code: 0x4C0C,
        shown: Shown::Line,
        key: "UIIT_MSG_GUILDERR_NOT_ENOUGH_GOLD",
        fallback: "You don't have the gold to found a guild.",
    },
    ErrorRow {
        code: 0x4C12,
        shown: Shown::Line,
        key: "UIIT_MSG_GUILDERR_EXISTING_MEMBER",
        fallback: "That player is already in your guild.",
    },
    ErrorRow {
        code: 0x4C13,
        shown: Shown::Line,
        key: "UIIT_MSG_GUILDERR_MEMBER_FULL",
        fallback: "The guild is full.",
    },
    ErrorRow {
        code: GUILD_JOIN_REFUSED,
        shown: Shown::Line,
        key: "UIIT_MSG_GUILDERR_JOIN_GUILD_REFUSED",
        fallback: "The guild request was turned down.",
    },
    ErrorRow {
        code: 0x4C17,
        shown: Shown::Line,
        key: "UIIT_MSG_GUILDERR_MEMBER_OF_ANOTHER_GUILD",
        fallback: "That player is in another guild.",
    },
    ErrorRow {
        code: GUILD_NAME_LENGTH,
        shown: Shown::Line,
        key: "UIIT_MSG_GUILDERR_INVALID_GUILDNAME_LEN",
        fallback: "A guild name has 2 to 12 English letters.",
    },
    ErrorRow {
        code: GUILD_NAME_NOT_ALLOWED,
        shown: Shown::Line,
        key: "UIIT_MSG_GUILDERR_NOT_ALLOWED_GUILDNAME",
        fallback: "This guild name is not allowed.",
    },
    ErrorRow {
        code: 0x4C1A,
        shown: Shown::Line,
        key: "UIIT_MSG_GUILDERR_SAME_GUILDNAME_EXIST",
        fallback: "A guild with this name already exists.",
    },
    ErrorRow {
        code: 0x4C1D,
        shown: Shown::Line,
        key: "UIIT_MSG_GUILDERR_CANT_FIND_MEMBER",
        fallback: "The guild request failed.\nTry again.",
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
        fallback: "The guild master can't be banned.",
    },
    ErrorRow {
        code: GUILD_HIGHEST_LEVEL,
        shown: Shown::Line,
        key: "UIIT_MSG_ERROR_GUILD_LEVEL_UP_FULL",
        fallback: "The guild is at its highest level.",
    },
    ErrorRow {
        code: GUILD_NO_NOTICE_TITLE,
        shown: Shown::Line,
        key: "UIIT_MSG_GUILDERR_INVALID_MASTER_COMMENT_TITLE",
        fallback: "Enter a title first.",
    },
    ErrorRow {
        code: GUILD_NO_NOTICE_TEXT,
        shown: Shown::Line,
        key: "UIIT_MSG_GUILDERR_INVALID_MASTER_COMMENT",
        fallback: "Enter a title first.",
    },
    ErrorRow {
        code: 0x4C24,
        shown: Shown::Line,
        key: "UIIT_MSG_GUILDERR_TARGET_PERMISSION_DENIED",
        fallback: "That player does not have the right to do this.",
    },
    ErrorRow {
        code: 0x4C25,
        shown: Shown::Both,
        key: "UIIT_MSG_GUILDERR_CANT_FIND_TARGET_GUILD",
        fallback: "There is no such guild.",
    },
    ErrorRow {
        code: 0x4C26,
        shown: Shown::Line,
        key: "UIIT_MSG_GUILDERR_CANT_ALLY_TO_OWN_GUILD",
        fallback: "Your own guild can't be your ally.",
    },
    ErrorRow {
        code: 0x4C28,
        shown: Shown::Line,
        key: "UIIT_MSG_GUILDERR_TARGET_GUILD_HAS_ALLIANCE_ALREADY",
        fallback: "That player is already in your alliance.",
    },
    ErrorRow {
        code: 0x4C29,
        shown: Shown::Line,
        key: "UIIT_MSG_GUILDERR_ALLIANCE_FULL",
        fallback: "Your alliance has no room for another guild.",
    },
    ErrorRow {
        code: 0x4C2A,
        shown: Shown::Line,
        key: "UIIT_MSG_GUILDERR_TOO_LOW_CREATOR_ALLIANCE",
        fallback: "Your guild's level is too low to start an alliance.",
    },
    ErrorRow {
        code: 0x4C2B,
        shown: Shown::Line,
        key: "UIIT_MSG_GUILDERR_TOO_LOW_JOINER_ALLIANCE",
        fallback: "The invited guild's level is too low for the alliance.",
    },
    ErrorRow {
        code: 0x4C31,
        shown: Shown::Line,
        key: "UIIT_MSG_ERROR_GUILD_LEVEL_UP_GOLD_DEFICIT",
        fallback: "You don't have the gold to raise the guild's level.",
    },
    ErrorRow {
        code: 0x4C32,
        shown: Shown::Line,
        key: "UIIT_MSG_ERROR_GUILD_LEVEL_UP_GP_DEFICIT",
        fallback: "Your guild needs more GP to reach the next level.",
    },
    ErrorRow {
        code: 0x4C36,
        shown: Shown::Line,
        key: "UIIT_MSG_GUILD_EXPULSION_NOTEXP",
        fallback: "The guild master can't be banned.",
    },
    ErrorRow {
        code: 0x4C38,
        shown: Shown::Line,
        key: "UIIT_MSG_MRELEASEERR_NOTSECEDE",
        fallback: "Nobody who votes or stands can leave the guild during the election.",
    },
    ErrorRow {
        code: 0x4C39,
        shown: Shown::Line,
        key: "UIIT_MSG_MRELEASEERR_NOTREMOVE",
        fallback: "Nobody who votes or stands can be banned during the election.",
    },
    ErrorRow {
        code: 0x4C3A,
        shown: Shown::Both,
        key: "UIIT_MSG_GUILDWARERR_ENEMYGUILD",
        fallback: "That guild is already your enemy.",
    },
    ErrorRow {
        code: 0x4C3D,
        shown: Shown::Both,
        key: "UIIT_MSG_GUILD_PENALTY",
        fallback: "This player can't join a guild yet.",
    },
    ErrorRow {
        code: 0x4C3E,
        shown: Shown::Both,
        key: "UIIT_MSG_GUILDWARERR_MAX_HOSTILE_GUILD",
        fallback: "Your guild can't have any more enemies.",
    },
    ErrorRow {
        code: 0x4C3F,
        shown: Shown::Both,
        key: "UIIT_MSG_GUILDWARERR_TARGET_MAX_HOSTILE_GUILD",
        fallback: "That guild can't have any more enemies.",
    },
    ErrorRow {
        code: 0x4C41,
        shown: Shown::Both,
        key: "UIIT_MSG_GUILDWARERR_ALLYGUILD",
        fallback: "That guild is your ally and can't be your enemy.",
    },
    ErrorRow {
        code: 0x4C42,
        shown: Shown::Both,
        key: "UIIT_MSG_QUESTION_GUILD_RESPECT_ALLY_NOTALLY",
        fallback: "You can't offer an alliance to an enemy guild.",
    },
    ErrorRow {
        code: 0x4C46,
        shown: Shown::Both,
        key: "UIIT_MSG_GUILD_ERROR_BREAK_WAR",
        fallback: "A guild at war can't be disbanded.",
    },
    // Who asks for the storage reads the name of the member instead (`hud::guild_storage`).
    ErrorRow {
        code: 0x4C48,
        shown: Shown::Both,
        key: "UIIT_MSG_GUILD_WAREHOUSE_INTERRUPT",
        fallback: "That can't be done while someone uses the guild storage.",
    },
    ErrorRow {
        code: 0x4C4A,
        shown: Shown::Both,
        key: "UIIT_MSG_GUILD_WAREHOUSE_LIMIT",
        fallback: "The guild storage opens at guild level 2.",
    },
    ErrorRow {
        code: 0x4C4B,
        shown: Shown::Both,
        key: "UIIT_MSG_GUILD_UNION_CHAT_FULL",
        fallback: "No more members can get the union chat.",
    },
    ErrorRow {
        code: 0x4C4C,
        shown: Shown::Both,
        key: "UIIT_MSG_GUILD_WAREHOUSE_USE_ING",
        fallback: "This member's rights can't change while they use the guild storage.",
    },
    ErrorRow {
        code: GUILD_NICKNAME_NOT_ALLOWED,
        shown: Shown::Both,
        key: "UIIT_MSG_GUILD_ERROR_NAME_GRANT_SPECIAL_LETTER",
        fallback: "This name has letters or signs that are not allowed.",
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
        fallback: "A mercenary can have only 2 abilities.",
    },
    ErrorRow {
        code: GUILD_HAS_THE_ABILITY,
        shown: Shown::Both,
        key: "UIIT_MSG_GUILD_SOLDIER_ABILITY_SELECT_ERROR",
        fallback: "The mercenary already has this ability. Pick another one.",
    },
    ErrorRow {
        code: 0x4C55,
        shown: Shown::Both,
        key: "UIIT_MSG_GUILD_SOLDIER_LEAVE_MASTER_ERROR",
        fallback: "Send the guild mercenary away before you hand over the guild.",
    },
    ErrorRow {
        code: 0x4C56,
        shown: Shown::Both,
        key: "UIIT_CTL_GUILD_JOIN_JOB_ERROR",
        fallback: "Take off your job gear before you join a guild.",
    },
    ErrorRow {
        code: 0x4C57,
        shown: Shown::Both,
        key: "UIIT_CTL_GUILD_CREATE_JOB_ERROR",
        fallback: "Take off your job gear before you found a guild.",
    },
    ErrorRow {
        code: 0x4C58,
        shown: Shown::Both,
        key: "UIIT_MSG_FORT_POSITION_GRANT_FAIL_04",
        fallback: "The guild master's position can't be changed.",
    },
    ErrorRow {
        code: 0x4C59,
        shown: Shown::Both,
        key: "UIIT_MSG_FORT_POSITION_GRANT_FAIL_03",
        fallback: "Another member already holds this position.",
    },
    ErrorRow {
        code: 0x4C5A,
        shown: Shown::Both,
        key: "UIIT_MSG_FORT_POSITION_GRANT_FAIL_02",
        fallback: "That member already has a position.",
    },
    ErrorRow {
        code: 0x4C5B,
        shown: Shown::Both,
        key: "UIIT_MSG_FORT_POSITION_GRANT_FAIL_05",
        fallback: "Your guild holds no fortress.",
    },
    ErrorRow {
        code: 0x4C5C,
        shown: Shown::Both,
        key: "UIIT_MSG_FORT_POSITION_GRANT_FAIL_06",
        fallback: "This member holds no position.",
    },
    ErrorRow {
        code: 0x4C5D,
        shown: Shown::Both,
        key: "UIIT_MSG_FORT_POSITION_GRANT_FAIL_01",
        fallback: "Positions can't be given during the fortress war.",
    },
    ErrorRow {
        code: 0x4C60,
        shown: Shown::Both,
        key: "UIIT_STT_ERR_COMMON_TOO_FAR",
        fallback: "That is too far away.",
    },
    // A guild with a part in the war for a fortress. The original has the text of 0x4C71 for all
    // of them; three have one of their own in its data, which says what the matter is.
    ErrorRow {
        code: 0x4C70,
        shown: Shown::Both,
        key: "UIIT_MSG_FORT_DISSOLUTION_POSFORTGUILD_ERROR",
        fallback: "A guild that holds a fortress can't be disbanded.",
    },
    ErrorRow {
        code: 0x4C71,
        shown: Shown::Both,
        key: "UIIT_MSG_FORT_STRUCTURE_ACTION_ERROR_06",
        fallback: "You can't do that here.",
    },
    ErrorRow {
        code: 0x4C72,
        shown: Shown::Both,
        key: "UIIT_MSG_FORT_STRUCTURE_ACTION_ERROR_06",
        fallback: "You can't do that here.",
    },
    ErrorRow {
        code: 0x4C73,
        shown: Shown::Both,
        key: "UIIT_MSG_FORT_STRUCTURE_ACTION_ERROR_06",
        fallback: "You can't do that here.",
    },
    ErrorRow {
        code: 0x4C74,
        shown: Shown::Both,
        key: "UIIT_MSG_GUILD_ERROR_BREAK_SIEGE",
        fallback: "You can't disband the guild during a siege.",
    },
    ErrorRow {
        code: 0x4C75,
        shown: Shown::Both,
        key: "UIIT_MSG_FORT_STRUCTURE_ACTION_ERROR_06",
        fallback: "You can't do that here.",
    },
    ErrorRow {
        code: 0x4C76,
        shown: Shown::Both,
        key: "UIIT_MSG_GUILD_ERROR_GUILD_EXIT_SIEGE",
        fallback: "You can't leave the alliance during a siege.",
    },
    ErrorRow {
        code: 0x4C77,
        shown: Shown::Both,
        key: "UIIT_MSG_FORT_STRUCTURE_ACTION_ERROR_06",
        fallback: "You can't do that here.",
    },
    ErrorRow {
        code: 0x4C7A,
        shown: Shown::Both,
        key: "UIIT_MGS_ARENA_ERR_FREQUEST_WAR_IN_BATTLE_ARENA",
        fallback: "You can't declare a guild war from the Battle Arena.",
    },
    ErrorRow {
        code: 0x5008,
        shown: Shown::Line,
        key: "UIIT_MSG_MRELEASEERR_NOTVOTING",
        fallback: "You can't vote: you were away for the last three days.",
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
        fallback: "You can't use this skill right now.",
    },
    ErrorRow {
        code: 0x4002,
        shown: Shown::Line,
        key: "UIIT_SKILL_USE_FAIL_SEALED",
        fallback: "You can't use this skill right now.",
    },
    ErrorRow {
        code: 0x4005,
        shown: Shown::Line,
        key: "UIIT_MSG_COS_BAN_FOLLOW_COS",
        fallback: "You can't follow anyone while your transport is out.",
    },
];

/// The reward of a quest refused, by 0xB515. The original has a text for a wrong
/// choice only [F OpenVSRO, e404152d5].
const QUEST_REWARD: &[ErrorRow] = &[ErrorRow {
    code: 2,
    shown: Shown::Line,
    key: "UIIT_STT_QUESTREWARD_ERROR",
    fallback: "Something went wrong and you got no reward.",
}];

/// A quest not given up, by 0xB0D9. The original also has a text for a quest that
/// cannot be given up at all, which no server sends [F OpenVSRO, e404152d5].
const QUEST_ABANDON: &[ErrorRow] = &[ErrorRow {
    code: ABANDON_TALKING as u16,
    shown: Shown::Line,
    key: "UIIT_STT_QUEST_GIVEUP_1",
    fallback: "Close the NPC's window first.",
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
        fallback: "The pet's bag is full. It stops picking up items.",
    },
    ErrorRow {
        code: 0x18B5,
        shown: Shown::Both,
        key: "UIIT_MSG_COSPETERR_CANT_PICKITEM2",
        fallback: "Your bag is full. The pet stops picking up items.",
    },
    ErrorRow {
        code: 0x4409,
        shown: Shown::Both,
        key: "UIIT_MSG_COSERR_CANT_SELL_RIDING_COS",
        fallback: "Get off the transport before you sell it.",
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
        fallback: "Unload the special goods before you sell the transport.",
    },
    ErrorRow {
        code: 0x440D,
        shown: Shown::Both,
        key: "UIIT_MSG_COSPETERR_CANT_PETRE_BATTLE",
        fallback: "No pet can be restored in a fight.",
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
        fallback: "You are too far away to get on.",
    },
    ErrorRow {
        code: 7,
        shown: Shown::Line,
        key: "UIIT_MSG_CMSERR_ITS_NOT_MY_COS_OBJ",
        fallback: "This transport is not yours.",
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
        fallback: "Only traders and thieves can ride a transport.",
    },
    ErrorRow {
        code: 0xB,
        shown: Shown::Both,
        key: "UIIT_MSG_COS_CAN_NOT_RIDE_BATTLE",
        fallback: "Wait 20 seconds after a fight before you get on.",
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
        fallback: "There is no character with that name.",
    },
    ErrorRow {
        code: LETTER_NOT_SENT,
        shown: Shown::Notice,
        key: "UIIT_MSG_LETTERERR_SENDERR",
        fallback: "The note was not sent.",
    },
    ErrorRow {
        code: LETTER_BOX_FULL,
        shown: Shown::Notice,
        key: "UIIT_MSG_LETTERERR_FULLLETTERBOX",
        fallback: "Your note box is full, so no more notes arrive.",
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
        fallback: "You can't switch Free PvP on right now.",
    },
    ErrorRow {
        code: cape_error::JOB_STATE,
        shown: Shown::Line,
        key: "UIIT_MGS_ERR_FRPVP_JOB_STATE",
        fallback: "You can't switch Free PvP on in job mode.",
    },
    ErrorRow {
        code: cape_error::OFF,
        shown: Shown::Line,
        key: "UIIT_MGS_ERR_FRPVP_OFF",
        fallback: "You can't switch Free PvP off right now.",
    },
    ErrorRow {
        code: cape_error::CHANGE_TEAM,
        shown: Shown::Line,
        key: "UIIT_MGS_ERR_FRPVP_CHANGE_TEAM",
        fallback: "You can't switch teams right now.",
    },
];

/// Category 17: a notice of the server that is only a code, by 0x300C [F OpenVSRO,
/// e404152d5].
const NOTICE: &[ErrorRow] = &[
    ErrorRow {
        code: 0x0C01,
        shown: Shown::Line,
        key: "UIIT_MSG_JSERR_ROBBER_CANT_ENTER_TOWN_WITH_CART",
        fallback: "Thieves can't deal in stolen goods in town.",
    },
    ErrorRow {
        code: 0x0C03,
        shown: Shown::Line,
        key: "UIIT_MSG_JSERR_PREVIOUS_TELEPORT_WORKING",
        fallback: "You can't enter the dungeon, an earlier teleport is still running.",
    },
    ErrorRow {
        code: 0x0C04,
        shown: Shown::Both,
        key: "UIIT_MSG_COS_CAN_NOT_ENTER_DUNGEON",
        fallback: "Get off your mount before you enter the dungeon.",
    },
    ErrorRow {
        code: 0x0C08,
        shown: Shown::Both,
        key: "UIIT_MSG_SPECIALTY_ANNOUNCE_SELL_READY",
        fallback: "Bargains on special goods start in 30 minutes.",
    },
    ErrorRow {
        code: 0x0C09,
        shown: Shown::Both,
        key: "UIIT_MSG_SPECIALTY_ANNOUNCE_SELL_START",
        fallback: "The bargains on special goods have started.",
    },
    ErrorRow {
        code: 0x0C0A,
        shown: Shown::Both,
        key: "UIIT_MSG_SPECIALTY_ANNOUNCE_SELL_END",
        fallback: "The bargains on special goods are over.",
    },
    ErrorRow {
        code: 0x0C10,
        shown: Shown::Both,
        key: "UIIT_TQ_F4_TELEPORT_OPEN",
        fallback: "The Sarin Tribe's gate is open.",
    },
    ErrorRow {
        code: 0x0C11,
        shown: Shown::Both,
        key: "UIIT_TQ_F4_TELEPORT_CLOSE",
        fallback: "The Sarin Tribe's gate is closed.",
    },
    ErrorRow {
        code: 0x0C12,
        shown: Shown::Both,
        key: "UIIT_MSG_QUEST_ROC_APPEAR",
        fallback: "The Roc Ruler's gate is open.",
    },
    ErrorRow {
        code: 0x0C13,
        shown: Shown::Both,
        key: "UIIT_MSG_QUEST_ROC_DISAPPEAR",
        fallback: "The Roc Ruler's gate is closed.",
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
        fallback: "You can't teleport while you use a transport.",
    },
    ErrorRow {
        code: 0x4817,
        shown: Shown::Both,
        key: "UIIT_MSG_INTERACTION_FAIL__REQUESTED_JOB_BLOCKED_BY_QUEST",
        fallback: "That can't be done right now.",
    },
    ErrorRow {
        code: 0x4818,
        shown: Shown::Both,
        key: "UIIT_INTERACTION_FAIL_ONLY_ROBBER_CAN_TELEPORT_TO_THIEFDEN",
        fallback: "The thief town is open only to thieves and to players without a job.",
    },
    ErrorRow {
        code: job_error::LEVEL_TOO_LOW,
        shown: Shown::Line,
        key: "UIIT_MSG_JOBGUILD_JOIN_ERR_LEVEL",
        fallback: "You need level 20 to join a league.",
    },
    ErrorRow {
        code: job_error::HAS_JOB,
        shown: Shown::Line,
        key: "UIIT_MSG_JOBGUILD_JOIN_ERR_OVERLAP",
        fallback: "You can be in only one job league.",
    },
    ErrorRow {
        code: 0x4821,
        shown: Shown::Line,
        key: "UIIT_MSG_JOBITEM_WEAR_ERR_NOGUILD",
        fallback: "You are not in a job league.",
    },
    ErrorRow {
        code: job_error::IN_SUIT,
        shown: Shown::Line,
        key: "UIIT_CTL_JOBGUILD_WITHD_ERR_WEARITEM",
        fallback: "Take off your job clothes first.",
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
        fallback: "Wait 7 days after leaving a league before you join again.",
    },
    ErrorRow {
        code: job_error::ALIAS_TAKEN,
        shown: Shown::Line,
        key: "UIIT_MSG_ALIAS_CREATE_ERR_NAMEDULPLICATE",
        fallback: "This name is taken. Choose another.",
    },
    ErrorRow {
        code: job_error::NAME_TAKEN,
        shown: Shown::Line,
        key: "UIIT_MSG_ALIAS_CREATE_ERR_NAMEDULPLICATE",
        fallback: "This name is taken. Choose another.",
    },
    ErrorRow {
        code: job_error::NO_FORMER_JOB,
        shown: Shown::Line,
        key: "UIIT_MSG_JOBINFO_OLD_NOTEXIST",
        fallback: "There is no record of an earlier job.",
    },
    ErrorRow {
        code: job_error::ON_QUEST,
        shown: Shown::Line,
        key: "UIIT_MSG_JOBGUILD_WITHD_ERR_QUEST",
        fallback: "Finish the association quest before you leave the job guild.",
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
        fallback: "You can't pay the deposit for these items.",
    },
    ErrorRow {
        code: 0x700A,
        shown: Shown::Line,
        key: "UIIT_STT_OPEN_MARKET_SELL_IMPOSSIBLE",
        fallback: "This item can't be put on consignment.",
    },
    ErrorRow {
        code: 0x700D,
        shown: Shown::Line,
        key: "UIIT_MSG_GUILD_LACK_GOLD",
        fallback: "There is not enough gold for this item.",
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
        fallback: "This item is already sold or its time has run out.",
    },
    ErrorRow {
        code: 0x701A,
        shown: Shown::Line,
        key: "UIIT_STT_OPEN_MARKET_BUYING_ERROR",
        fallback: "This item is already sold or its time has run out.",
    },
    ErrorRow {
        code: 0x701B,
        shown: Shown::Line,
        key: "UIIT_STT_OPEN_MARKET_FIND_ERROR",
        fallback: "These search terms don't work.",
    },
    ErrorRow {
        code: 0x701C,
        shown: Shown::Line,
        key: "UIIT_STT_OPEN_MARKET_COST_OVER_ERROR",
        fallback: "The price is outside the allowed range.",
    },
    ErrorRow {
        code: 0x701E,
        shown: Shown::Line,
        key: "UIIT_STT_OPEN_MARKET_RECEIPTED_ITEM_ERROR",
        fallback: "The payout is running or already done.",
    },
    ErrorRow {
        code: 0x701F,
        shown: Shown::Line,
        key: "UIIT_STT_OPEN_MARKET_CANCEL_ITEM_ERROR",
        fallback: "There is nothing to take back, or your bag is full.",
    },
    ErrorRow {
        code: 0x7020,
        shown: Shown::Line,
        key: "UIIT_STT_OPEN_MARKET_CANCEL_ITEM_ERROR",
        fallback: "There is nothing to take back, or your bag is full.",
    },
    ErrorRow {
        code: 0x7022,
        shown: Shown::Line,
        key: "UIIT_STT_OPEN_MARKET_ENTERD_PET_ERROR",
        fallback: "Send the pet away before you register it.",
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
        fallback: "You can't approve a registration while dead.",
    },
    ErrorRow {
        code: 0x6809,
        shown: Shown::Line,
        key: "UIIT_MSG_TC_ERROR_OPEN_LEVEL",
        fallback: "Your level is not right to found an Academy.",
    },
    ErrorRow {
        code: 0x680A,
        shown: Shown::Line,
        key: "UIIT_MSG_TC_ERROR_OPEN_GOLD",
        fallback: "You don't have the gold to found an Academy.",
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
        fallback: "You already belong to an Academy.",
    },
    ErrorRow {
        code: 0x6810,
        shown: Shown::Line,
        key: "UIIT_MSG_TC_ERROR_SECOND_GUARDIAN_COUNT_OVER",
        fallback: "There is no room for another Assistant Guardian.",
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
        fallback: "That player is in another Academy.",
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
        fallback: "You need a higher level to graduate.",
    },
    ErrorRow {
        code: 0x681C,
        shown: Shown::Line,
        key: "UIIT_MSG_TC_ERROR_NOT_OPEN_7D",
        fallback: "Wait 7 days after an Academy ends before you found a new one.",
    },
    ErrorRow {
        code: 0x681D,
        shown: Shown::Line,
        key: "UIIT_MSG_TC_ERROR_NOT_DISORGANIZATION_7D",
        fallback: "An Academy can't be disbanded in its first 7 days.",
    },
    ErrorRow {
        code: 0x681E,
        shown: Shown::Line,
        key: "UIIT_MSG_TC_ERROR_NOT_ENTRY_24T",
        fallback:
            "After leaving, an Assistant waits 72 hours and an Apprentice 24 hours to join again.",
    },
    ErrorRow {
        code: 0x681F,
        shown: Shown::Line,
        key: "UIIT_MSG_TC_ERROR_NOT_INVITE_24T",
        fallback: "You can't recruit for 24 hours after a ban.",
    },
    ErrorRow {
        code: 0x6820,
        shown: Shown::Line,
        key: "UIIT_MSG_TC_ERROR_NOT_BAN_24T",
        fallback: "A new member can't be banned for 24 hours.",
    },
    ErrorRow {
        code: 0x6821,
        shown: Shown::Line,
        key: "UIIT_MSG_TC_ERROR_NOT_OUT_24T",
        fallback: "You can leave the Academy 24 hours after joining.",
    },
    ErrorRow {
        code: 0x6822,
        shown: Shown::Line,
        key: "UIIT_MSG_TC_ERROR_POSIBLE_41L",
        fallback: "A forced graduation needs level 41.",
    },
    ErrorRow {
        code: 0x6823,
        shown: Shown::Line,
        key: "UIIT_MSG_TC_ERROR_JOB_DRESS",
        fallback: "You can't register while your job gear is changing.",
    },
    ErrorRow {
        code: 0x6825,
        shown: Shown::Line,
        key: "UIIT_MSG_TC_ERROR_ALREADY_OPEN",
        fallback: "You have already founded an Academy.",
    },
    ErrorRow {
        code: 0x6826,
        shown: Shown::Line,
        key: "UIIT_MSG_TC_ERROR_NOT_INFORMATION",
        fallback: "There is no information on this Academy.",
    },
    ErrorRow {
        code: 0x6828,
        shown: Shown::Line,
        key: "UIIT_MSG_TC_ERROR_STUDENT_COUNT_OVER",
        fallback: "There is no room for another Apprentice.",
    },
    ErrorRow {
        code: 0x6829,
        shown: Shown::Line,
        key: "UIIT_STT_TC_BAN_MACHING_ERROR",
        fallback: "Delete your matching entry before you ban someone.",
    },
    ErrorRow {
        code: 0x682A,
        shown: Shown::Line,
        key: "UIIT_MSG_TC_ERROR_INVITE_TYPE_DIFFERENT",
        fallback: "This Academy recruits in another way.",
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
        fallback: "No more magic options fit on this item.",
    },
    ErrorRow {
        code: 0x0008,
        shown: Shown::Line,
        key: "UIIT_STT_AVATAR_MAGICOPTION_ONLY_AVATAR",
        fallback: "Only avatar items can take this magic option.",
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
        fallback: "Busy with something else right now.",
    },
    ErrorRow {
        code: 0x1C25,
        shown: Shown::Line,
        key: "UIIT_STT_PARTY_SUMMON_IMPOSSILBE_2",
        fallback: "There is no room for another player.",
    },
    ErrorRow {
        code: 0x1C2B,
        shown: Shown::Line,
        key: "UIIT_STT_PARTY_SUMMON_IMPOSSILBE_4",
        fallback: "That player is in a job suit.",
    },
    ErrorRow {
        code: 0x1C2C,
        shown: Shown::Line,
        key: "UIIT_STT_PARTY_SUMMON_IMPOSSILBE_3",
        fallback: "That player's level is not right for the dungeon.",
    },
    ErrorRow {
        code: 0x1C30,
        shown: Shown::Line,
        key: "UIIT_STT_PARTY_SUMMON_IMPOSSILBE_6",
        fallback: "That player is riding a transport.",
    },
    ErrorRow {
        code: 0x1C36,
        shown: Shown::Line,
        key: "UIIT_STT_PARTY_SUMMON_IMPOSSILBE_8",
        fallback: "That player is dead.",
    },
    ErrorRow {
        code: 0x1C37,
        shown: Shown::Line,
        key: "UIIT_STT_PARTY_SUMMON_IMPOSSILBE_1",
        fallback: "That player must be in a town to be summoned.",
    },
    ErrorRow {
        code: 0x1C39,
        shown: Shown::Line,
        key: "UIIT_STT_PARTY_SUMMON_IMPOSSILBE_7",
        fallback: "That player is fighting a guild war.",
    },
    ErrorRow {
        code: 0x1C3A,
        shown: Shown::Line,
        key: "UIIT_STT_PARTY_SUMMON_WAIT_ERR",
        fallback: "Your summons is still waiting for an answer.",
    },
];

#[cfg(test)]
pub(crate) fn refusals_told(app: &mut App) -> Vec<Refusal> {
    app.world_mut()
        .resource_mut::<Messages<Refusal>>()
        .drain()
        .collect()
}
