//! The box that asks for the name of a new guild.
//!
//! Its controls are those of `resinfo/ifmessagebox.txt` `Section = MsgBoxInsertMsg`, which the
//! original narrows and moves for a guild's name [F OpenVSRO, e404152d5].

use bevy::prelude::*;
use bevy::text::EditableText;
use bevy::ui_widgets::Activate;

use crate::plugins::error_text::{Refusal, GUILD_NAME_LENGTH, GUILD_NAME_NOT_ALLOWED};
use crate::plugins::hud::input_box::{Asked, InputBoxLayout, InputBoxes};
use crate::plugins::hud::petition::{PendingPetition, Question};

const LAYOUT: InputBoxLayout = InputBoxLayout {
    plate: (280.0, 144.0),
    question: (27.0, 47.0, 225.0, 14.0),
    frame: (11.0, 68.0, 260.0, 28.0),
    field_ground: (15.0, 72.0, 252.0, 20.0),
    // One line of text, in the middle of the original's 18,70,243,20.
    field: (18.0, 73.0, 243.0, 14.0),
    confirm: (55.0, 104.0, 76.0, 24.0),
    cancel: (143.0, 104.0, 76.0, 24.0),
};

/// In bytes, as the original counts them and our server does.
const SHORTEST: usize = 2;
const LONGEST: usize = 12;

/// The unique id of the NPC the guild is founded at, while the box asks for its name.
#[derive(Resource, Default, Debug)]
pub struct GuildNameBox(pub Option<u32>);

#[derive(Component)]
pub struct GuildNameRoot;

#[derive(Component)]
struct GuildNameField;

#[derive(Component, Clone, Copy, PartialEq, Eq)]
enum NameButton {
    Confirm,
    Cancel,
}

/// Spawns and despawns the box to match [`GuildNameBox`].
pub fn sync_guild_name_box(
    name_box: Res<GuildNameBox>,
    open: Query<Entity, With<GuildNameRoot>>,
    boxes: InputBoxes,
    mut commands: Commands,
) {
    if !name_box.is_changed() {
        return;
    }
    for entity in &open {
        commands.entity(entity).despawn();
    }
    if name_box.0.is_none() {
        return;
    }
    let asked = Asked {
        question: ("UIIT_MSG_GUILD_NAME_INPUT", "Enter your guild name"),
        text: "",
        longest: LONGEST,
    };
    let root = (GuildNameRoot, Name::from("Guild Name"));
    let Some(buttons) = boxes.spawn(&mut commands, &LAYOUT, asked, root, GuildNameField) else {
        return;
    };
    for (entity, button) in buttons
        .into_iter()
        .zip([NameButton::Confirm, NameButton::Cancel])
    {
        commands
            .entity(entity)
            .insert(button)
            .observe(on_name_button);
    }
}

/// A name of the wrong length leaves the box open, one with a letter no guild may have closes it
/// [F OpenVSRO, e404152d5].
fn on_name_button(
    activate: On<Activate>,
    buttons: Query<&NameButton>,
    fields: Query<&EditableText, With<GuildNameField>>,
    mut name_box: ResMut<GuildNameBox>,
    mut pending: ResMut<PendingPetition>,
    mut refusals: MessageWriter<Refusal>,
) {
    let (Ok(button), Some(npc)) = (buttons.get(activate.entity), name_box.0) else {
        return;
    };
    if *button == NameButton::Confirm {
        let Ok(field) = fields.single() else {
            return;
        };
        let name = field.value().to_string();
        if !(SHORTEST..=LONGEST).contains(&name.len()) {
            refusals.write(Refusal::Guild(GUILD_NAME_LENGTH));
            return;
        }
        if name.chars().all(|c| c.is_ascii_alphanumeric() || c == '_') {
            pending.0 = Some(Question::GuildName { npc, name });
        } else {
            refusals.write(Refusal::Guild(GUILD_NAME_NOT_ALLOWED));
        }
    }
    name_box.0 = None;
}

/// OnExit cleanup.
pub fn cleanup_guild_name(
    open: Query<Entity, With<GuildNameRoot>>,
    mut name_box: ResMut<GuildNameBox>,
    mut commands: Commands,
) {
    for entity in &open {
        commands.entity(entity).despawn();
    }
    name_box.0 = None;
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_name_is_asked_about_or_refused() {
        let mut app = App::new();
        app.init_resource::<GuildNameBox>()
            .init_resource::<PendingPetition>()
            .add_message::<Refusal>();
        let world = app.world_mut();
        let confirm = world
            .spawn(NameButton::Confirm)
            .observe(on_name_button)
            .id();
        for (name, refusal, stays) in [
            ("A", Some(GUILD_NAME_LENGTH), true),
            ("Thirteen_long", Some(GUILD_NAME_LENGTH), true),
            ("Day Break", Some(GUILD_NAME_NOT_ALLOWED), false),
            ("Day_Break2", None, false),
        ] {
            world.resource_mut::<GuildNameBox>().0 = Some(7);
            world.resource_mut::<PendingPetition>().0 = None;
            let field = world.spawn((GuildNameField, EditableText::new(name))).id();
            world.trigger(Activate { entity: confirm });
            world.despawn(field);

            let refused: Vec<Refusal> = world.resource_mut::<Messages<Refusal>>().drain().collect();
            let expected: Vec<Refusal> = refusal.map(Refusal::Guild).into_iter().collect();
            assert_eq!(refused, expected, "{name}");
            assert_eq!(
                world.resource::<GuildNameBox>().0.is_some(),
                stays,
                "{name}"
            );
            let asked = match &world.resource::<PendingPetition>().0 {
                Some(Question::GuildName { npc: 7, name }) => Some(name.as_str()),
                _ => None,
            };
            assert_eq!(asked, refusal.is_none().then_some(name));
        }
    }
}
