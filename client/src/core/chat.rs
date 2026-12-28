//! Chat commands as an extension point (KONZEPT/06 §6.4.6): a feature adds its
//! words with [`ChatAppExt::add_chat_command`], the chat input looks a typed
//! `/word` up in [`ChatCommands`], and only the owner reads its use from
//! [`ChatCommandUsed`].
//!
//! Idea: the chat input knows no feature and no feature knows another. Whether
//! a word is matched exactly or in any case belongs to its entry: the chat words
//! of the original are compared as its text table spells them, the GM console
//! lower-cases the name it registers and the name it looks up [F OpenVSRO,
//! e404152d5: `CIFConsole::RegisterCommand`]. A word that two entries could both
//! answer is a mistake at start, as the console asserts on a name it already
//! has: otherwise the order of registration would decide unseen.

use bevy::prelude::*;

/// How a typed word is compared with an entry's words.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Case {
    /// As spelled: `/W` and `/w` are two words.
    Exact,
    /// In any case: `/MakeItem` is `/makeitem`.
    Any,
}

/// The words of one feature's command, each with its `/`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ChatCommand {
    pub words: &'static [&'static str],
    pub case: Case,
}

impl ChatCommand {
    /// Whether `used` is the use of one of these words.
    pub fn owns(&self, used: &ChatCommandUsed) -> bool {
        self.words.iter().any(|word| used.is(word))
    }

    /// The registered word `typed` stands for, if it is one of these.
    fn answers(&self, typed: &str) -> Option<&'static str> {
        self.words.iter().copied().find(|word| match self.case {
            Case::Exact => *word == typed,
            Case::Any => word.eq_ignore_ascii_case(typed),
        })
    }

    /// A word both entries would answer.
    fn clash(&self, other: &ChatCommand) -> Option<&'static str> {
        let loose = self.case == Case::Any || other.case == Case::Any;
        self.words.iter().copied().find(|word| {
            other.words.iter().any(|theirs| {
                if loose {
                    word.eq_ignore_ascii_case(theirs)
                } else {
                    word == theirs
                }
            })
        })
    }
}

/// Every feature's chat commands.
#[derive(Resource, Debug, Default)]
pub struct ChatCommands(Vec<ChatCommand>);

impl ChatCommands {
    /// The registered word that the typed `/word` is.
    pub fn find(&self, typed: &str) -> Option<&'static str> {
        self.0.iter().find_map(|command| command.answers(typed))
    }
}

/// A command typed in the chat: its word as registered, and what followed it.
#[derive(Message, Debug, Clone, PartialEq, Eq)]
pub struct ChatCommandUsed {
    pub word: &'static str,
    pub args: Vec<String>,
}

impl ChatCommandUsed {
    /// Whether this is the use of `word`.
    pub fn is(&self, word: &str) -> bool {
        self.word == word
    }

    /// What `table` holds for this word, for an owner whose words each stand for
    /// a value.
    pub fn of<T: Copy>(&self, table: &[(&str, T)]) -> Option<T> {
        table
            .iter()
            .find(|(word, _)| self.is(word))
            .map(|(_, value)| *value)
    }

    /// What followed the word, as one text: a name or a title.
    pub fn rest(&self) -> String {
        self.args.join(" ")
    }
}

/// The words of a table of (word, value), for its [`ChatCommand`].
pub const fn words_of<T: Copy, const N: usize>(
    table: &[(&'static str, T); N],
) -> [&'static str; N] {
    let mut words = [""; N];
    let mut i = 0;
    while i < N {
        words[i] = table[i].0;
        i += 1;
    }
    words
}

pub trait ChatAppExt {
    /// Adds `command` to the chat. A word another command could answer too
    /// panics at start.
    fn add_chat_command(&mut self, command: ChatCommand) -> &mut Self;
}

impl ChatAppExt for App {
    fn add_chat_command(&mut self, command: ChatCommand) -> &mut Self {
        self.init_resource::<ChatCommands>()
            .add_message::<ChatCommandUsed>();
        let mut commands = self.world_mut().resource_mut::<ChatCommands>();
        if let Some(word) = commands.0.iter().find_map(|known| known.clash(&command)) {
            panic!("chat command {word:?} is added twice");
        }
        commands.0.push(command);
        drop(commands);
        self
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const WAVE: ChatCommand = ChatCommand {
        words: &["/Wave", "/wv"],
        case: Case::Exact,
    };
    const BOW: ChatCommand = ChatCommand {
        words: &["/bow"],
        case: Case::Any,
    };

    #[derive(Resource, Default)]
    struct Got(Vec<ChatCommandUsed>);

    #[derive(Resource, Default)]
    struct GotB(Vec<ChatCommandUsed>);

    fn feature_a(mut used: MessageReader<ChatCommandUsed>, mut got: ResMut<Got>) {
        got.0.extend(
            used.read()
                .filter(|c| WAVE.words.iter().any(|w| c.is(w)))
                .cloned(),
        );
    }

    fn feature_b(mut used: MessageReader<ChatCommandUsed>, mut got: ResMut<GotB>) {
        got.0.extend(used.read().filter(|c| c.is("/bow")).cloned());
    }

    fn app() -> App {
        let mut app = App::new();
        app.init_resource::<Got>()
            .init_resource::<GotB>()
            .add_chat_command(WAVE)
            .add_systems(Update, feature_a)
            .add_chat_command(BOW)
            .add_systems(Update, feature_b);
        app
    }

    /// Both features' words are known, each by its own case rule.
    #[test]
    fn the_words_of_every_feature_are_known() {
        let app = app();
        let commands = app.world().resource::<ChatCommands>();
        assert_eq!(commands.find("/Wave"), Some("/Wave"));
        assert_eq!(commands.find("/wave"), None);
        assert_eq!(commands.find("/BOW"), Some("/bow"));
        assert_eq!(commands.find("/nod"), None);
    }

    /// A use reaches its owner and no one else.
    #[test]
    fn a_use_reaches_only_its_owner() {
        let mut app = app();
        let used = ChatCommandUsed {
            word: "/bow",
            args: vec!["Ann".into()],
        };
        app.world_mut().write_message(used.clone());
        app.update();
        assert_eq!(app.world().resource::<GotB>().0, [used]);
        assert!(app.world().resource::<Got>().0.is_empty());
    }

    /// `ban` in any case and `/ban` as spelled are one word to the lookup, so
    /// they clash at start instead of letting the order decide.
    #[test]
    #[should_panic(expected = "added twice")]
    fn a_word_two_commands_answer_is_refused() {
        let block = ChatCommand {
            words: &["/ban"],
            case: Case::Exact,
        };
        let gm = ChatCommand {
            words: &["/BAN"],
            case: Case::Any,
        };
        App::new().add_chat_command(block).add_chat_command(gm);
    }

    /// Two exact words that differ in case are two words.
    #[test]
    fn exact_words_in_another_case_do_not_clash() {
        let upper = ChatCommand {
            words: &["/W"],
            case: Case::Exact,
        };
        let lower = ChatCommand {
            words: &["/w"],
            case: Case::Exact,
        };
        let mut app = App::new();
        app.add_chat_command(upper).add_chat_command(lower);
        let commands = app.world().resource::<ChatCommands>();
        assert_eq!(
            (commands.find("/W"), commands.find("/w")),
            (Some("/W"), Some("/w"))
        );
    }
}
