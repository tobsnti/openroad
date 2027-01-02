//! The signs the client's faces lack. The game's texts carry stars, a diamond,
//! circled digits and a few Korean syllables that none of the four faces in
//! `assets/fonts/` can draw: the player saw an empty box. A small face drawn for
//! them (`assets/fonts/make_symbols.py`) stands behind every other one, so no
//! window and no text has to know of it.

use bevy::prelude::{Font, ResMut};
use bevy::text::FontCx;
use parley::fontique::Script;

/// Compiled in: there is no frame in which it is still loading.
const FACE: &[u8] = include_bytes!("../../../assets/fonts/OpenroadSymbols-Regular.ttf");
const FAMILY: &str = "Openroad Symbols";

/// Puts the face behind all others. Bevy empties the font collection whenever a
/// font asset goes away, so this looks every frame whether the face is still there.
///
/// The fallbacks are kept per script. The one for Han is asked last for text of
/// *every* script (`fontique`, `Query::set_fallbacks`), so one entry serves them all.
pub(super) fn register_symbols(mut font_cx: ResMut<FontCx>) {
    let collection = &mut font_cx.collection;
    if collection.family_id(FAMILY).is_some() {
        return;
    }
    let families = collection.register_fonts(Font::from_bytes(FACE.to_vec()).data, None);
    collection.append_fallbacks(
        Script::from_bytes(*b"Hani"),
        families.into_iter().map(|(family, _)| family),
    );
}

#[cfg(test)]
mod tests {
    use super::*;
    use bevy::ecs::system::RunSystemOnce;
    use bevy::prelude::{Mut, World};
    use bevy::text::LayoutCx;

    const INTERFACE_FACE: &[u8] = include_bytes!("../../../assets/fonts/Arimo-Variable.ttf");

    /// The signs the script draws: the only text in it that is not ASCII.
    fn signs() -> Vec<char> {
        include_str!("../../../assets/fonts/make_symbols.py")
            .chars()
            .filter(|c| !c.is_ascii())
            .collect()
    }

    /// The height of the line, and for each character its glyph and whether it
    /// came from the symbols face.
    fn lay_out(world: &mut World, text: &str) -> (f32, Vec<(u32, bool)>) {
        world.resource_scope(|world, mut font_cx: Mut<FontCx>| {
            let mut layout_cx = world.resource_mut::<LayoutCx>();
            let mut layout = layout_cx
                .0
                .ranged_builder(&mut font_cx.context, text, 1.0, true)
                .build(text);
            layout.break_all_lines(None);
            let mut glyphs = Vec::new();
            for line in layout.lines() {
                for run in line.runs() {
                    let ours = run.font().data.data() == FACE;
                    for cluster in run.clusters() {
                        glyphs.extend(cluster.glyphs().map(|glyph| (glyph.id, ours)));
                    }
                }
            }
            (layout.height(), glyphs)
        })
    }

    fn add_interface_face(world: &mut World) {
        let mut font_cx = world.resource_mut::<FontCx>();
        let data = Font::from_bytes(INTERFACE_FACE.to_vec()).data;
        font_cx.collection.register_fonts(data, None);
        font_cx.set_sans_serif_family("Arimo").unwrap();
    }

    fn assert_every_sign_is_drawn(world: &mut World) {
        let (height, _) = lay_out(world, "A");
        for sign in signs() {
            let (with_sign, glyphs) = lay_out(world, &format!("A{sign}"));
            let [(_, false), (glyph, true)] = glyphs[..] else {
                panic!("{sign}: expected a letter and a symbol, got {glyphs:?}");
            };
            assert_ne!(glyph, 0, "{sign} is an empty box");
            assert_eq!(with_sign, height, "{sign} changes the height of the line");
        }
    }

    #[test]
    fn the_script_draws_the_signs_of_the_game_texts() {
        let signs = signs();
        for sign in "★☆◈①②③④".chars() {
            assert!(signs.contains(&sign), "{sign} is missing");
        }
    }

    #[test]
    fn a_sign_the_interface_face_lacks_is_drawn_from_the_symbols() {
        let mut world = World::new();
        world.init_resource::<FontCx>();
        world.init_resource::<LayoutCx>();
        add_interface_face(&mut world);
        world.run_system_once(register_symbols).unwrap();
        assert_every_sign_is_drawn(&mut world);

        // what Bevy does when a font asset goes away
        world.resource_mut::<FontCx>().collection.clear();
        add_interface_face(&mut world);
        world.run_system_once(register_symbols).unwrap();
        assert_every_sign_is_drawn(&mut world);
    }
}
