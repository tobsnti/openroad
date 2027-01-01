//! The names on the player's two block lists.
//!
//! The server keeps one of them and holds back the whispers of who is on it. The other is
//! this computer's, stored with the player's settings: whatever somebody on it says is not
//! shown, except for what the whole world hears and what is said in a stall. Names have to
//! match with their capitals [F OpenVSRO, e404152d5: CNIFBlockWnd,
//! CNetProcessIn::ShowChatMessage].

use bevy::ecs::system::SystemParam;
use bevy::prelude::*;

use packets::agent::chat::{ChatUpdate, WhisperBlockAction, WhisperBlockRequest};

use crate::core::chat::{words_of, Case, ChatCommand, ChatCommandUsed};
use crate::net::out::NetOut;
use crate::plugins::hud::npc_dialog::guild_name::may_be_a_name;
use crate::plugins::hud::system_message::model::SystemMessageLog;
use crate::plugins::net::character_info::CharacterInfo;
use crate::plugins::net::entities::{DisplayName, NetworkEntities};
use crate::plugins::player::Player;
use crate::plugins::settings::options::GameOptions;
use crate::plugins::textdata::Tables;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum BlockList {
    /// On the server, for whispers alone.
    #[default]
    Whispers,
    /// On this computer, for all chat.
    Chat,
}

/// Put a name on a list, or take it off again.
#[derive(Message, Clone, Debug, PartialEq)]
pub struct BlockOrder {
    pub list: BlockList,
    pub action: WhisperBlockAction,
    pub name: String,
}

/// The names on the server's list. They come with the character record, and 0xB30D
/// changes them.
#[derive(Resource, Default, Debug, PartialEq)]
pub struct WhisperBlocks(pub Vec<String>);

impl WhisperBlocks {
    pub fn change(&mut self, action: WhisperBlockAction, name: &str) {
        self.0.retain(|blocked| blocked != name);
        if action == WhisperBlockAction::Block {
            self.0.push(name.to_string());
        }
    }
}

/// Whose lines are not shown. The player itself is never among them.
#[derive(SystemParam)]
pub struct Unheard<'w, 's> {
    options: Res<'w, GameOptions>,
    entities: Res<'w, NetworkEntities>,
    names: Query<'w, 's, &'static DisplayName, Without<Player>>,
}

impl Unheard<'_, '_> {
    pub fn says(&self, line: &ChatUpdate) -> bool {
        let sender = match line {
            ChatUpdate::All { sender_id, .. } | ChatUpdate::AllGm { sender_id, .. } => {
                let speaker = self.entities.get(*sender_id);
                let name = speaker.and_then(|speaker| self.names.get(speaker).ok());
                name.map(|name| &name.0)
            }
            ChatUpdate::Pm { sender, .. }
            | ChatUpdate::Party { sender, .. }
            | ChatUpdate::Guild { sender, .. }
            | ChatUpdate::Union { sender, .. }
            | ChatUpdate::Academy { sender, .. } => Some(sender),
            _ => None,
        };
        sender.is_some_and(|name| self.options.blocked_names.contains(name))
    }
}

/// Takes the server's list out of a fresh record (0x3013).
pub fn seed_whisper_blocks(
    fresh: Query<&CharacterInfo, (With<Player>, Added<CharacterInfo>)>,
    mut blocks: ResMut<WhisperBlocks>,
) {
    for extras in fresh.iter().filter_map(|info| info.extras.as_ref()) {
        blocks.0 = extras.blocked_whispers.clone();
    }
}

/// Whether `name` has only letters that one may have. On this computer's list it may also be
/// an alias, which goes with a `*` [F OpenVSRO, e404152d5: CNIFBlockWnd::AddPermanentName].
fn may_be_blocked(list: BlockList, name: &str) -> bool {
    let alias = name.strip_prefix('*').filter(|_| list == BlockList::Chat);
    let letters = alias.unwrap_or(name);
    !letters.is_empty() && may_be_a_name(letters)
}

/// The commands that put a name on one of the two block lists, or take it off
/// [F OpenVSRO, e404152d5]: textuisystem L687
/// `_BLOCK`, L688 `_ADMISSION`, L689 `_WHISPER_BLOCK` and L690
/// `_WHISPER_ADMISSION`, in this order.
const BLOCK_COMMANDS: [(&str, (BlockList, WhisperBlockAction)); 4] = [
    ("/ban", (BlockList::Chat, WhisperBlockAction::Block)),
    ("/unban", (BlockList::Chat, WhisperBlockAction::Unblock)),
    ("/mute", (BlockList::Whispers, WhisperBlockAction::Block)),
    (
        "/unmute",
        (BlockList::Whispers, WhisperBlockAction::Unblock),
    ),
];
const BLOCK_WORDS: [&str; 4] = words_of(&BLOCK_COMMANDS);
pub(crate) const BLOCK_COMMAND: ChatCommand = ChatCommand {
    words: &BLOCK_WORDS,
    case: Case::Exact,
};

/// A block command typed in the chat. A name is blocked whether or not somebody
/// has it, so only the first word is the name.
pub fn block_by_chat(
    mut used: MessageReader<ChatCommandUsed>,
    mut orders: MessageWriter<BlockOrder>,
) {
    for used in used.read() {
        let (Some((list, action)), Some(name)) = (used.of(&BLOCK_COMMANDS), used.args.first())
        else {
            continue;
        };
        let name = name.clone();
        orders.write(BlockOrder { list, action, name });
    }
}

/// The server answers for its list (`net::on_whisper_block_response`). About this
/// computer's a system message says at once what came of it.
pub fn on_block_order(
    mut orders: MessageReader<BlockOrder>,
    out: NetOut,
    tables: Res<Tables>,
    mut options: ResMut<GameOptions>,
    mut log: ResMut<SystemMessageLog>,
) {
    for order in orders.read() {
        let BlockOrder { list, action, name } = order.clone();
        if action == WhisperBlockAction::Block && !may_be_blocked(list, &name) {
            let text = tables.ui_strings.get_or(
                "UIO_MSG_ERROR_CHARACTER_WRONGSTRING",
                "This name is not allowed. \\nIt has a wrong letter.",
            );
            log.tell(text.replace("\\n", "\n"));
            continue;
        }
        if list == BlockList::Whispers {
            out.send(WhisperBlockRequest { action, name });
            continue;
        }
        let listed = options.blocked_names.contains(&name);
        let (key, fallback) = match action {
            WhisperBlockAction::Block if listed => (
                "UIIT_MSG_COSPETERR_PETNAME_SUMENESS",
                "Name already exists.",
            ),
            WhisperBlockAction::Block => {
                options.blocked_names.push(name.clone());
                ("UIIT_MSG_CHAT_BLOCK_MSG", "Blocked message from [%s].")
            }
            WhisperBlockAction::Unblock => {
                options.blocked_names.retain(|blocked| *blocked != name);
                (
                    "UIIT_MSG_CHAT_ADMISSION",
                    "You see messages from [%s] again.",
                )
            }
        };
        let text = tables.ui_strings.get_or(key, fallback);
        log.tell(text.replace("%s", &name));
    }
}

#[cfg(test)]
mod test {
    use packets::agent::character_data::PlayerExtras;

    use super::*;
    use crate::net::connection::{AgentConnection, SilkroadConnection};
    use crate::net::out::queued;

    #[test]
    fn the_character_record_brings_the_list_of_the_server() {
        let mut app = App::new();
        app.init_resource::<WhisperBlocks>()
            .add_systems(Update, seed_whisper_blocks);
        let extras = PlayerExtras {
            blocked_whispers: vec!["Devi".into()],
            ..default()
        };
        let info = CharacterInfo {
            extras: Some(extras),
            ..default()
        };
        app.world_mut().spawn((Player, info));
        app.update();
        assert_eq!(app.world().resource::<WhisperBlocks>().0, ["Devi"]);
    }

    /// Only the list on the server needs a packet; the other changes on the spot. Neither takes
    /// a name with a wrong letter, and an alias stands only on this computer's.
    #[test]
    fn an_order_changes_its_list() {
        use WhisperBlockAction::{Block, Unblock};

        const WRONG_LETTER: &str = "This name is not allowed. \nIt has a wrong letter.";

        let (connection, _peer) = SilkroadConnection::loopback();
        let mut app = App::new();
        app.init_resource::<Tables>()
            .init_resource::<GameOptions>()
            .init_resource::<SystemMessageLog>()
            .add_message::<BlockOrder>()
            .add_systems(Update, on_block_order);
        app.world_mut().spawn((connection, AgentConnection));
        for (list, action, name) in [
            (BlockList::Chat, Block, "Devi"),
            (BlockList::Chat, Block, "Devi"),
            (BlockList::Chat, Block, "Ahri"),
            (BlockList::Chat, Unblock, "Devi"),
            (BlockList::Whispers, Block, "Bex"),
            (BlockList::Chat, Block, "*Shadow"),
            (BlockList::Whispers, Block, "*Shadow"),
            (BlockList::Chat, Block, "*"),
            (BlockList::Chat, Block, "De vi"),
        ] {
            let name = name.to_string();
            let order = BlockOrder { list, action, name };
            app.world_mut().write_message(order);
        }
        app.update();

        let options = app.world().resource::<GameOptions>();
        assert_eq!(options.blocked_names, ["Ahri", "*Shadow"]);
        let log = app.world().resource::<SystemMessageLog>();
        let told: Vec<_> = log.iter().map(|line| line.text.as_str()).collect();
        let expected = [
            "Blocked message from [Devi].",
            "Name already exists.",
            "Blocked message from [Ahri].",
            "You see messages from [Devi] again.",
            "Blocked message from [*Shadow].",
            WRONG_LETTER,
            WRONG_LETTER,
            WRONG_LETTER,
        ];
        assert_eq!(told, expected);
        let request = [&[1, 3, 0][..], b"Bex"].concat();
        let sent = queued::<AgentConnection>(app.world_mut());
        assert_eq!(sent, [(0x730D_u16, request)]);
    }
}
