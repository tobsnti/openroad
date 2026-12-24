//! What keeps a character from flooding the local channel: who says a fourth
//! line within 4 s, or a sixth within 10 s, is not heard for 10 s
//! [F OpenVSRO, e404152d5]. No capture has it.

use std::collections::BTreeMap;

use crate::registrar::Registrar;
use crate::tick::STEPS_PER_SECOND;
use crate::world::World;

/// For how long who said too much is not heard.
pub(super) const SILENCE_SECONDS: u8 = 10;

pub(super) fn register(r: &mut Registrar) {
    r.state::<Spoken>();
    r.on_leave(|world, uid| {
        world.state_mut::<Spoken>().0.remove(&uid);
    });
}

/// What the characters said in the local channel, by unique id. A character
/// that comes back from a teleport starts anew.
#[derive(Default)]
pub(super) struct Spoken(pub(super) BTreeMap<u32, Lines>);

#[derive(Default)]
pub(super) struct Lines {
    /// The step from which the character is heard again.
    heard_from: u64,
    short: Window,
    long: Window,
}

/// Lines counted from the first of them.
#[derive(Default)]
struct Window {
    lines: u8,
    first: u64,
}

impl Window {
    /// Counts a line said on step `now` and starts over with the `most`th:
    /// whether that one came within `seconds` of the first.
    fn fills(&mut self, now: u64, most: u8, seconds: u64) -> bool {
        if self.lines == 0 {
            self.first = now;
        }
        self.lines += 1;
        if self.lines < most {
            return false;
        }
        self.lines = 0;
        now - self.first <= seconds * STEPS_PER_SECOND
    }
}

/// What becomes of a line.
pub(super) enum Line {
    Heard,
    /// Not heard, and none after it for [`SILENCE_SECONDS`].
    OneTooMany,
    /// Said within that time.
    Unheard,
}

/// Counts a line the character `uid` says in the local channel now.
pub(super) fn count(world: &mut World, uid: u32) -> Line {
    let now = world.steps();
    let said = world.state_mut::<Spoken>().0.entry(uid).or_default();
    if now < said.heard_from {
        return Line::Unheard;
    }
    if said.short.fills(now, 4, 4) || said.long.fills(now, 6, 10) {
        *said = Lines {
            heard_from: now + u64::from(SILENCE_SECONDS) * STEPS_PER_SECOND,
            ..Lines::default()
        };
        return Line::OneTooMany;
    }
    Line::Heard
}
