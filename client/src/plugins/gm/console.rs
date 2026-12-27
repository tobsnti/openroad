//! The words of the GM console whose arguments need no table, and what the
//! player reads for the server's answer (0xB010).
//!
//! The words and their arguments are the original's [F OpenVSRO, e404152d5]. It
//! shows a text for three of the failures only, and an empty line for the
//! others, so the lines here are our own.

use packets::agent::ingame::{gm_error, GmCommand, GmPlace, GmReport, GmResponse};

/// The word of each command that reports nothing, by [`GmCommand::code`].
const WORDS: [(u16, &str); 12] = [
    (2, "gotown"),
    (3, "totown"),
    (6, "loadmonster"),
    (7, "makeitem"),
    (8, "movetouser"),
    (12, "zoe"),
    (13, "ban"),
    (14, "invisible"),
    (15, "invincible"),
    (16, "posto"),
    (17, "recalluser"),
    (20, "mobkill"),
];

/// The command that `word` with `args` stands for, or how it is used; `None` for
/// any other word. `selected` is the unique id of who is selected.
pub(super) fn command(
    word: &str,
    args: &[&str],
    selected: Option<u32>,
) -> Option<Result<GmCommand, String>> {
    let alone = |command| match args {
        [] => Ok(command),
        _ => Err(format!("usage: /{word}")),
    };
    let named = |command: fn(String) -> GmCommand| match args {
        [name] => Ok(command((*name).to_owned())),
        _ => Err(format!("usage: /{word} <name>")),
    };
    Some(match word {
        "finduser" => named(|name| GmCommand::FindUser { name }),
        "gotown" => alone(GmCommand::GoTown),
        "totown" => named(|name| GmCommand::ToTown { name }),
        "worldstatus" => alone(GmCommand::WorldStatus),
        "stat" => named(|name| GmCommand::Stat { name }),
        "movetouser" => named(|name| GmCommand::MoveToUser { name }),
        "ban" => named(|name| GmCommand::Ban { name }),
        "posto" => place(args)
            .map(|to| GmCommand::PosTo { to })
            .ok_or_else(|| "usage: /posto <region x> <region z> <x> <y> <z>".to_owned()),
        "recalluser" => named(|name| GmCommand::RecallUser { name, to: None }),
        "mobkill" => kill(args, selected),
        _ => return None,
    })
}

/// The two bytes of a region and a place in it. The second byte is 128 or more
/// for a dungeon.
fn place(args: &[&str]) -> Option<GmPlace> {
    let [region_x, region_z, x, y, z] = args else {
        return None;
    };
    Some(GmPlace {
        region: u16::from_le_bytes([region_x.parse().ok()?, region_z.parse().ok()?]),
        x: x.parse().ok()?,
        y: y.parse().ok()?,
        z: z.parse().ok()?,
        world: 1,
    })
}

/// With 1 the kill is nobody's.
fn kill(args: &[&str], selected: Option<u32>) -> Result<GmCommand, String> {
    let silent = match args {
        ["0"] => 0,
        ["1"] => 1,
        _ => return Err("usage: /mobkill <0|1>".to_owned()),
    };
    let unique_id = selected.ok_or("no monster is selected")?;
    Ok(GmCommand::MobKill { unique_id, silent })
}

/// What the player reads for `response`.
pub(super) fn answer(response: &GmResponse) -> String {
    let code = response.gm_command_id;
    let word = WORDS.iter().find(|(own, _)| *own == code);
    let word = word.map_or_else(
        || format!("GM command {code:#06x}"),
        |(_, word)| format!("/{word}"),
    );
    if response.is_success() {
        return match &response.report {
            GmReport::Line(line) => line.clone(),
            GmReport::Counts {
                characters,
                others,
                items,
            } => {
                format!("Characters: {characters}, others: {others}, items on the ground: {items}")
            }
            GmReport::Other(_) => format!("{word}: done"),
        };
    }
    match code {
        gm_error::NO_COMMAND => "The server does not know this GM command".to_owned(),
        gm_error::PLACE => "There is no such place".to_owned(),
        gm_error::NOT_ALLOWED => "Your account may not give this GM command".to_owned(),
        gm_error::NOBODY => "No such character is in the game".to_owned(),
        gm_error::BODY_STATE => "Not possible in your present state".to_owned(),
        _ => format!("{word}: failed, there is no such monster or item"),
    }
}

#[cfg(test)]
mod tests {
    use bytes::Bytes;

    use super::*;

    fn typed(line: &str, selected: Option<u32>) -> Option<Result<GmCommand, String>> {
        let mut tokens = line.split(' ');
        let word = tokens.next().unwrap();
        command(word, &tokens.collect::<Vec<_>>(), selected)
    }

    #[test]
    fn a_word_takes_what_the_original_takes() {
        let name = || "Hero".to_owned();
        let to = GmPlace {
            region: 0x8001,
            x: 1011.0,
            y: 0.0,
            z: -862.0,
            world: 1,
        };
        let kill = |silent| GmCommand::MobKill {
            unique_id: 7,
            silent,
        };
        for (line, command) in [
            ("finduser Hero", GmCommand::FindUser { name: name() }),
            ("gotown", GmCommand::GoTown),
            ("totown Hero", GmCommand::ToTown { name: name() }),
            ("worldstatus", GmCommand::WorldStatus),
            ("stat Hero", GmCommand::Stat { name: name() }),
            ("movetouser Hero", GmCommand::MoveToUser { name: name() }),
            ("ban Hero", GmCommand::Ban { name: name() }),
            ("posto 1 128 1011 0 -862", GmCommand::PosTo { to }),
            (
                "recalluser Hero",
                GmCommand::RecallUser {
                    name: name(),
                    to: None,
                },
            ),
            ("mobkill 0", kill(0)),
            ("mobkill 1", kill(1)),
        ] {
            assert_eq!(typed(line, Some(7)), Some(Ok(command)), "{line}");
        }
        for line in [
            "finduser",
            "ban Hero Kiro",
            "gotown now",
            "posto 1 128 1011 0",
            "posto 1 256 1011 0 -862",
            "mobkill",
            "mobkill 2",
        ] {
            assert!(matches!(typed(line, Some(7)), Some(Err(_))), "{line}");
        }
        assert!(matches!(typed("mobkill 0", None), Some(Err(_))));
        assert_eq!(typed("dance", Some(7)), None);
    }

    #[test]
    fn every_answer_has_a_line() {
        for (body, line) in [
            (&b"\x01\x01\x00\x05\x00There"[..], "There"),
            (
                b"\x01\x04\x00\x02\0\0\0\x09\0\0\0\x01\0\0\0",
                "Characters: 2, others: 9, items on the ground: 1",
            ),
            (b"\x01\x0d\x00", "/ban: done"),
            (b"\x01\x1b\x00", "GM command 0x001b: done"),
            (b"\x02\x05\x00", "The server does not know this GM command"),
            (b"\x02\x02\x14", "There is no such place"),
            (b"\x02\x03\x14", "Your account may not give this GM command"),
            (b"\x02\x04\x14", "No such character is in the game"),
            (b"\x02\x05\x14", "Not possible in your present state"),
            (
                b"\x02\x07\x00",
                "/makeitem: failed, there is no such monster or item",
            ),
        ] {
            let response = GmResponse::try_from(Bytes::from_static(body)).unwrap();
            assert_eq!(answer(&response), line);
        }
    }
}
