//! What happens in a world when something else does: twelve tables of the vSRO server's shard
//! database, exported by the user as those of [`crate::nest`] are; the client's `textdata` has
//! none of them.
//!
//! A world has categories of triggers, and a category has triggers ([`RefTrigger`]). A trigger
//! has events that may set it off, conditions that must be true then, and actions that follow, in
//! the order of the rows. What an event, a condition or an action is, says its kind
//! ([`RefTriggerCommon`]), and what it is about, the values of its group
//! ([`RefTriggerConditionParam`], [`RefTriggerActionParam`]) [F OpenVSRO, e404152d5].

use crate::Row;

/// A row that gives one thing to another, both by their numbers.
pub trait Binding: Row {
    /// What has the other, and the other.
    fn pair(&self) -> (u32, u32);
}

/// The five types of such rows.
macro_rules! bindings {
    ($($(#[$doc:meta])* $name:ident($file:literal);)*) => {$(
        $(#[$doc])*
        #[derive(Debug, Clone, Copy, PartialEq, Eq, Row)]
        #[row(files = [$file], columns = 4, service)]
        pub struct $name {
            #[row(skip = 1)]
            pub of: u32,
            pub its: u32,
        }

        impl Binding for $name {
            fn pair(&self) -> (u32, u32) {
                (self.of, self.its)
            }
        }
    )*};
}
bindings! {
    /// `_RefGameWorldBindTriggerCategory`: a category of a world.
    RefGameWorldBindTriggerCategory("refgameworldbindtriggercategory.tsv");
    /// `_RefTriggerCategoryBindTrigger`: a trigger of a category.
    RefTriggerCategoryBindTrigger("reftriggercategorybindtrigger.tsv");
    /// `_RefTriggerBindEvent`: an event of a trigger.
    RefTriggerBindEvent("reftriggerbindevent.tsv");
    /// `_RefTriggerBindCondition`: a condition of a trigger.
    RefTriggerBindCondition("reftriggerbindcondition.tsv");
    /// `_RefTriggerBindAction`: an action of a trigger.
    RefTriggerBindAction("reftriggerbindaction.tsv");
}

/// `_RefTrigger`: one trigger.
#[derive(Debug, Clone, PartialEq, Eq, Row)]
#[row(files = ["reftrigger.tsv"], columns = 7, service)]
pub struct RefTrigger {
    #[row(key)]
    pub id: u32,
    pub name: String,
    /// Whether it works from the start.
    pub is_active: bool,
    /// Whether it works every time, and not only once.
    pub repeats: bool,
}

/// `_RefTriggerEvent`: an event.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Row)]
#[row(files = ["reftriggerevent.tsv"], columns = 3, service)]
pub struct RefTriggerEvent {
    #[row(key)]
    pub id: u32,
    /// The number of its [`RefTriggerCommon`].
    pub kind: u32,
}

/// `_RefTriggerCondition`: a condition. In the user's data all those of a trigger must be true.
#[derive(Debug, Clone, PartialEq, Eq, Row)]
#[row(files = ["reftriggercondition.tsv"], columns = 7, service)]
pub struct RefTriggerCondition {
    #[row(key)]
    pub id: u32,
    pub kind: u32,
    /// The group of its values.
    #[row(skip = 3)]
    pub group: String,
}

/// `_RefTriggerAction`: an action. The delay that its row has too, the original reads and never
/// waits for.
#[derive(Debug, Clone, PartialEq, Eq, Row)]
#[row(files = ["reftriggeraction.tsv"], columns = 5, service)]
pub struct RefTriggerAction {
    #[row(key)]
    pub id: u32,
    pub kind: u32,
    #[row(skip = 1)]
    pub group: String,
}

/// `_RefTriggerCommon`: a kind of event, condition or action.
#[derive(Debug, Clone, PartialEq, Eq, Row)]
#[row(files = ["reftriggercommon.tsv"], columns = 8, service)]
pub struct RefTriggerCommon {
    #[row(key)]
    pub id: u32,
    /// `TRIGGER_EVENT_MONSTER_KILL`.
    pub name: String,
}

/// A row with a value of a condition or of an action.
pub trait Param: Row {
    /// The group that it is of, its name and what it is.
    fn parts(self) -> (String, String, String);
}

/// The two types of such rows.
macro_rules! params {
    ($($(#[$doc:meta])* $name:ident($file:literal);)*) => {$(
        $(#[$doc])*
        #[derive(Debug, Clone, PartialEq, Eq, Row)]
        #[row(files = [$file], columns = 6, service)]
        pub struct $name {
            #[row(skip = 1)]
            pub group: String,
            /// `HIVE_MONSTER_SELECT`.
            pub name: String,
            pub value: String,
        }

        impl Param for $name {
            fn parts(self) -> (String, String, String) {
                (self.group, self.name, self.value)
            }
        }
    )*};
}
params! {
    /// `_RefTriggerConditionParam`: a value of a condition.
    RefTriggerConditionParam("reftriggerconditionparam.tsv");
    /// `_RefTriggerActionParam`: a value of an action.
    RefTriggerActionParam("reftriggeractionparam.tsv");
}
