//! A scene: the client plays a little film in the world, with the character in it. All that the
//! server does for one is to let nobody strike the character meanwhile
//! [F OpenVSRO, e404152d5: CGObjPC::EnterScriptMode].

use packets::agent::scene::QuestScene;
use packets::Packet;

use super::death::spare;
use crate::tick::STEPS_PER_SECOND;
use crate::world::World;

/// The client of the character `uid` plays the scene `name`, one of the user's own files, which
/// takes `seconds`. `false` if there is no such character in the game.
pub fn play(world: &mut World, uid: u32, name: &str, seconds: u32) -> bool {
    let Some(session) = world.session_of(uid) else {
        return false;
    };
    spare(world, uid, u64::from(seconds) * STEPS_PER_SECOND);
    let name = name.to_owned();
    world.send(session, Packet::QuestScene(QuestScene { name, seconds }));
    true
}
