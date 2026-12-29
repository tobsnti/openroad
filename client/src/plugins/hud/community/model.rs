//! Community window state: open/closed plus which of the six pages shows.
//!
//! Idea: `GDR_COMMUNITY:CIFCommunity` (`resinfo/ginterface.txt:541`, id 23,
//! `Rect="0,0,477,393"`) is the shell six page controls hang off, each declared
//! in `resinfo/ifcommunity.txt` on the one shared rect `13,61,451,320`. The
//! resinfo grammar has no `Visible` key, so one-page-at-a-time is the inferred
//! reading of that shared rect (the same idiom as the COS pages and the option
//! panes). Page ids are the data's own: Guild 10, GuildRelations 11, WarState
//! 12, Friend 13, Letter 14, Blocking 15.
//!
//! `ifcommunity.txt` guards its first page with `#ifdef
//! CHATTING_BLOCKING_SYSTEM` / `#else #ifdef WHISPER_BLOCKING_SYSTEM`; both
//! symbols are defined in `config/define.txt`, so the **first** branch wins and
//! `GDR_COMMUNITY_BLOCKING:CIFBlocking` (id 15) is the live page, while
//! `CIFWhisperBlocking` is dead (`docs/re/ui/hud-guild-window.md:52`).

use bevy::prelude::*;

/// The six live pages of the community shell, by their `ifcommunity.txt` id.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CommunityPage {
    /// `GDR_COMMUNITY_GUILD:CIFGuild`, id 10.
    Guild,
    /// `GDR_COMMUNITY_GUILD_RELATIONS:CIFGuildRelations`, id 11.
    GuildRelations,
    /// `GDR_COMMUNITY_WAR_STATE:CIFWarState`, id 12.
    WarState,
    /// `GDR_COMMUNITY_FRIEND:CIFFriend`, id 13.
    Friend,
    /// `GDR_COMMUNITY_LETTER:CIFLetter`, id 14 — the mail list page.
    Letter,
    /// `GDR_COMMUNITY_BLOCKING:CIFBlocking`, id 15 (the live blocking page).
    Blocking,
}

impl CommunityPage {
    /// Every page, in the id order `ifcommunity.txt` declares them.
    pub const ALL: [CommunityPage; 6] = [
        CommunityPage::Guild,
        CommunityPage::GuildRelations,
        CommunityPage::WarState,
        CommunityPage::Friend,
        CommunityPage::Letter,
        CommunityPage::Blocking,
    ];

    /// The control id `ifcommunity.txt` gives the page.
    pub fn id(self) -> u16 {
        match self {
            CommunityPage::Guild => 10,
            CommunityPage::GuildRelations => 11,
            CommunityPage::WarState => 12,
            CommunityPage::Friend => 13,
            CommunityPage::Letter => 14,
            CommunityPage::Blocking => 15,
        }
    }
}

/// Which mail sub-window is up over the shell, if any.
///
/// `ifletter.txt` hosts read (`CIFLetterRead`, id 55) and write
/// (`CIFLetterWrite`, id 51) on the *same* `0,0,439,271` rect, so they are
/// mutually exclusive by construction rather than by a rule we added. The
/// third section, `MultiLetter` (`GDR_GUILD_LETTER`, id 60), is no window but
/// the list of whom one letter goes to ([`super::letter_guild`]).
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub enum LetterSubWindow {
    /// Neither sub-window is up — the list page shows.
    #[default]
    None,
    /// `GDR_LETTER_READ:CIFLetterRead`, id 55.
    Read { sender: String, text: String },
    /// `GDR_LETTER_WRITE:CIFLetterWrite`, id 51. An answer starts with its
    /// receiver filled in. While the window is up its fields know better; this
    /// is what it starts with, and what was typed when the page went.
    Write { to: Receivers, text: String },
}

/// Whom a letter goes to.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Receivers {
    One(String),
    /// Some of a group, by name.
    Many(LetterGroup, Vec<String>),
}

/// Whom a letter to many can go to.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LetterGroup {
    /// The members of the player's guild.
    Guild,
    /// The masters of the guilds in its union.
    Union,
}

/// Open/closed state and page selection of the community window.
#[derive(Resource)]
pub struct CommunityState {
    pub open: bool,
    pub page: CommunityPage,
    /// The mail sub-window over the shell, if any.
    pub letter_sub: LetterSubWindow,
}

impl Default for CommunityState {
    /// The original's community window starts on the friends [F OpenVSRO, e404152d5].
    fn default() -> Self {
        Self {
            open: false,
            page: CommunityPage::Friend,
            letter_sub: LetterSubWindow::None,
        }
    }
}

impl CommunityState {
    /// Open the window on the guild's page, or close it: the original's guild window
    /// [F OpenVSRO, e404152d5].
    pub fn toggle_guild(&mut self) {
        self.page = CommunityPage::Guild;
        self.open = !self.open;
    }

    /// Open the window on the friends, or on the blocked or the letters where one of
    /// those was the last page, or close it: the original's community window.
    pub fn toggle_community(&mut self) {
        use CommunityPage::{Guild, GuildRelations, WarState};
        if matches!(self.page, Guild | GuildRelations | WarState) {
            self.page = CommunityPage::Friend;
        }
        self.open = !self.open;
    }

    /// Open the window on this page.
    pub fn open_on(&mut self, page: CommunityPage) {
        (self.open, self.page) = (true, page);
    }

    /// The window is up, with this page in it.
    pub fn shows(&self, page: CommunityPage) -> bool {
        self.open && self.page == page
    }
}

#[cfg(test)]
mod test {
    use super::*;

    /// Ids are the data's, and the whole live set is present: the `#ifdef`
    /// resolution keeps `CIFBlocking` (15) and drops `CIFWhisperBlocking`.
    #[test]
    fn page_ids_match_ifcommunity() {
        let ids: Vec<u16> = CommunityPage::ALL.iter().map(|p| p.id()).collect();
        assert_eq!(ids, vec![10, 11, 12, 13, 14, 15]);
    }

    /// The guild's entry always starts on the guild's page. The other one keeps its own
    /// last page, and starts on the friends after a page of the guild.
    #[test]
    fn each_entry_opens_on_its_own_pages() {
        let mut state = CommunityState::default();
        for (last, guild, community) in [
            (
                CommunityPage::WarState,
                CommunityPage::Guild,
                CommunityPage::Friend,
            ),
            (
                CommunityPage::Letter,
                CommunityPage::Guild,
                CommunityPage::Letter,
            ),
        ] {
            let entries: [(fn(&mut CommunityState), CommunityPage); 2] = [
                (CommunityState::toggle_guild, guild),
                (CommunityState::toggle_community, community),
            ];
            for (toggle, first) in entries {
                state.page = last;
                toggle(&mut state);
                assert!(state.shows(first), "{last:?}");
                toggle(&mut state);
                assert!(!state.open);
            }
        }
    }
}
