//! Context menu entries as an extension point (KONZEPT/06 §6.4.6): a feature
//! adds its entries with [`ContextAppExt::add_context_entry`], the one menu
//! shows the entries of every feature for its target, and a choice reaches
//! the owner alone as [`ContextChosen`] with the entry's id.
//!
//! Idea: the menu knows no feature and no feature knows another. The menu
//! reads [`ContextEntries`], and an owner reads [`ContextChosen`] filtered by
//! its own ids ([`ContextChosen::is`]).

use bevy::prelude::*;

/// What a menu is opened on.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TargetKind {
    /// Another player, selected in the world.
    Player,
}

/// One entry of a context menu.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ContextEntry {
    /// Unique over all features; the owner finds its choice by it.
    pub id: &'static str,
    /// The `textuisystem.txt` key, and its English for a client without one.
    pub label: (&'static str, &'static str),
    pub target: TargetKind,
    /// Place in the menu, the smallest at the top.
    pub order: u16,
}

/// Every feature's entries.
#[derive(Resource, Debug, Default)]
pub struct ContextEntries(Vec<ContextEntry>);

impl ContextEntries {
    /// The entries for `target`, in menu order.
    pub fn for_target(&self, target: TargetKind) -> Vec<ContextEntry> {
        let mut entries: Vec<_> = self
            .0
            .iter()
            .filter(|e| e.target == target)
            .copied()
            .collect();
        entries.sort_by_key(|e| e.order);
        entries
    }
}

/// A picked entry: its id, and the entity the menu was opened on.
#[derive(Message, Debug, Clone, Copy, PartialEq, Eq)]
pub struct ContextChosen {
    pub id: &'static str,
    pub target: Entity,
}

impl ContextChosen {
    /// Whether this choice is the entry `id`.
    pub fn is(&self, id: &str) -> bool {
        self.id == id
    }
}

pub trait ContextAppExt {
    /// Adds `entry` to the context menus. An id that is taken already is a
    /// programming error and panics at start.
    fn add_context_entry(&mut self, entry: ContextEntry) -> &mut Self;
}

impl ContextAppExt for App {
    fn add_context_entry(&mut self, entry: ContextEntry) -> &mut Self {
        self.init_resource::<ContextEntries>()
            .add_message::<ContextChosen>();
        let mut entries = self.world_mut().resource_mut::<ContextEntries>();
        assert!(
            entries.0.iter().all(|e| e.id != entry.id),
            "context entry {:?} is added twice",
            entry.id
        );
        entries.0.push(entry);
        self
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Two test features, each with one entry and one reader of its choices.
    const WAVE: ContextEntry = ContextEntry {
        id: "a.wave",
        label: ("UIIT_A", "Wave"),
        target: TargetKind::Player,
        order: 20,
    };
    const BOW: ContextEntry = ContextEntry {
        id: "b.bow",
        label: ("UIIT_B", "Bow"),
        target: TargetKind::Player,
        order: 10,
    };

    #[derive(Resource, Default)]
    struct Got(Vec<(&'static str, Entity)>);

    #[derive(Resource, Default)]
    struct GotB(Vec<(&'static str, Entity)>);

    fn feature_a(mut chosen: MessageReader<ContextChosen>, mut got: ResMut<Got>) {
        let mine = chosen.read().filter(|c| c.is(WAVE.id));
        got.0.extend(mine.map(|c| (c.id, c.target)));
    }

    fn feature_b(mut chosen: MessageReader<ContextChosen>, mut got: ResMut<GotB>) {
        let mine = chosen.read().filter(|c| c.is(BOW.id));
        got.0.extend(mine.map(|c| (c.id, c.target)));
    }

    fn app() -> App {
        let mut app = App::new();
        app.init_resource::<Got>()
            .init_resource::<GotB>()
            .add_context_entry(WAVE)
            .add_systems(Update, feature_a)
            .add_context_entry(BOW)
            .add_systems(Update, feature_b);
        app
    }

    /// The menu shows both features' entries, in their order.
    #[test]
    fn the_menu_shows_the_entries_of_every_feature() {
        let app = app();
        let entries = app.world().resource::<ContextEntries>();
        assert_eq!(entries.for_target(TargetKind::Player), [BOW, WAVE]);
    }

    /// A choice reaches its owner and no one else.
    #[test]
    fn a_choice_reaches_only_its_owner() {
        let mut app = app();
        let target = app.world_mut().spawn_empty().id();
        app.world_mut().write_message(ContextChosen {
            id: WAVE.id,
            target,
        });
        app.update();
        assert_eq!(app.world().resource::<Got>().0, [(WAVE.id, target)]);
        assert!(app.world().resource::<GotB>().0.is_empty());
    }

    #[test]
    #[should_panic(expected = "added twice")]
    fn an_id_is_taken_once() {
        App::new().add_context_entry(WAVE).add_context_entry(WAVE);
    }
}
