//! The order in which one effect's particles are drawn.
//!
//! The original draws an effect youngest particle first, and particles born together in reverse
//! tree order. So a dark backing that follows its glowing twin in the file lands behind it. To
//! save state changes it then gathers the particles by texture, and by render state within a
//! texture, each where it first turns up. A file can ask to keep the draw order; then only
//! neighbours are gathered. Meshes without a colour graph write depth: they draw in a pass of their
//! own, and nothing is gathered across it. [F OpenVSRO, e404152d5]

use super::format::{EeResource, EfStoredEffect, RenderShape};

const BLEND_ONE: u32 = 2;
const BLEND_SRC_ALPHA: u32 = 5;

/// What the draw order needs to know about a node.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct DrawSlot {
    /// Place in the tree, parents before their children.
    pub place: u16,
    /// Shared by the nodes with the same texture that draw in one kind of pass.
    texture: u16,
    /// Shared by the nodes with the same texture and render state.
    state: u16,
    /// Only adds light: such particles give the same picture in any order.
    pub adds: bool,
    /// Writes depth.
    pub solid: bool,
    /// The file asks to keep the draw order.
    kept: bool,
}

/// The slot of every node of `effect`, by node index.
pub fn draw_slots(effect: &EfStoredEffect) -> Vec<DrawSlot> {
    let kept = effect.v13_ints[0] & 1 != 0;
    let mut slots = vec![DrawSlot::default(); effect.nodes.len()];
    let (mut textures, mut states) = (Vec::new(), Vec::new());
    let mut pending = vec![effect.root];
    let mut place = 0;
    while let Some(index) = pending.pop() {
        let node = &effect.nodes[index];
        let (shape, resource) = node.shape();
        let solid = shape == RenderShape::Mesh && !node.has_colour_graph();
        let texture = number(&mut textures, (resource.texture_paths().next(), solid));
        let blend = (resource.src_blend, resource.dst_blend);
        let state = (texture, resource.cull_mode, blend, resource.texture_stage);
        slots[index] = DrawSlot {
            place,
            texture,
            state: number(&mut states, state),
            adds: adds_light(resource) && !solid,
            solid,
            kept,
        };
        place += 1;
        pending.extend(node.children.iter().rev());
    }
    slots
}

fn adds_light(resource: &EeResource) -> bool {
    resource.dst_blend == BLEND_ONE && matches!(resource.src_blend, BLEND_ONE | BLEND_SRC_ALPHA)
}

/// The index of `value` in `seen`, where it is added when new.
fn number<T: PartialEq>(seen: &mut Vec<T>, value: T) -> u16 {
    let known = seen.iter().position(|v| *v == value);
    known.unwrap_or_else(|| {
        seen.push(value);
        seen.len() - 1
    }) as u16
}

/// Writes down the run each particle is drawn in. `slots` are one effect's particles, youngest
/// first. Runs are drawn one after the other, a run keeps the order of `slots`; only in a run that
/// adds light is the order free.
pub fn draw_runs(slots: impl Iterator<Item = DrawSlot>, runs: &mut Vec<u32>) {
    let mut passes: Vec<DrawSlot> = Vec::new();
    // each with the pass it belongs to
    let mut batches: Vec<(usize, DrawSlot)> = Vec::new();
    let mut last = None;
    runs.clear();
    for slot in slots {
        // most particles come from the same node as the one before
        if let Some((state, batch)) = last {
            if state == slot.state {
                runs.push(batch);
                continue;
            }
        }
        let first_open = if slot.kept || slot.solid {
            passes.len().saturating_sub(1)
        } else {
            passes.iter().rposition(|p| p.solid).map_or(0, |at| at + 1)
        };
        let known = (first_open..passes.len()).find(|&at| passes[at].texture == slot.texture);
        let pass = known.unwrap_or_else(|| {
            passes.push(slot);
            passes.len() - 1
        });
        let mut in_pass = (0..batches.len()).rev().filter(|&at| batches[at].0 == pass);
        let searched = if slot.kept { 1 } else { usize::MAX };
        let known = in_pass
            .by_ref()
            .take(searched)
            .find(|&at| batches[at].1.state == slot.state);
        let batch = known.unwrap_or_else(|| {
            batches.push((pass, slot));
            batches.len() - 1
        }) as u32;
        runs.push(batch);
        last = Some((slot.state, batch));
    }

    let mut drawn: Vec<usize> = (0..batches.len()).collect();
    drawn.sort_by_key(|&batch| batches[batch].0);
    let mut run_of = vec![0; batches.len()];
    let mut run = 0;
    for pair in drawn.windows(2) {
        let light = pair.iter().all(|&batch| batches[batch].1.adds);
        run += u32::from(!light);
        run_of[pair[1]] = run;
    }
    for run in runs {
        *run = run_of[*run as usize];
    }
}

#[cfg(test)]
mod tests {
    use super::super::format::EfStoredObject;
    use super::*;

    const GLOW: (u32, u32) = (BLEND_SRC_ALPHA, BLEND_ONE);
    const SHADE: (u32, u32) = (BLEND_SRC_ALPHA, 6);

    /// A root whose children draw plates with these textures and blends.
    fn plates(keep: bool, parts: &[(&str, (u32, u32))]) -> EfStoredEffect {
        let mut nodes: Vec<_> = parts
            .iter()
            .map(|&(texture, (src_blend, dst_blend))| EfStoredObject {
                render_shape: RenderShape::Plate,
                resource: EeResource {
                    src_blend,
                    dst_blend,
                    meshes: vec![(String::new(), vec![texture.into()])],
                    ..Default::default()
                },
                ..Default::default()
            })
            .collect();
        nodes.push(EfStoredObject {
            children: (0..parts.len()).collect(),
            ..Default::default()
        });
        EfStoredEffect {
            v13_ints: [i32::from(keep), 0, 0],
            root: nodes.len() - 1,
            nodes,
            ..Default::default()
        }
    }

    /// The runs of particles born from these nodes, youngest first, as node indices.
    fn runs(effect: &EfStoredEffect, born: &[usize]) -> Vec<Vec<usize>> {
        let slots = draw_slots(effect);
        let mut of = Vec::new();
        draw_runs(born.iter().map(|&node| slots[node]), &mut of);
        let in_run = |run| born.iter().zip(&of).filter(move |(_, of)| **of == run);
        let last = of.iter().max().map_or(0, |last| last + 1);
        (0..last)
            .map(|run| in_run(run).map(|(node, _)| *node).collect())
            .collect()
    }

    #[test]
    fn a_dark_backing_draws_behind_its_glowing_twin() {
        let glyphs = plates(true, &[("glyph", GLOW), ("glyph", SHADE)]);
        assert_eq!(runs(&glyphs, &[1, 0]), [[1], [0]]);
        let slots = draw_slots(&glyphs);
        assert_eq!([slots[2].place, slots[0].place, slots[1].place], [0, 1, 2]);
    }

    #[test]
    fn light_is_one_run_whatever_draws_it() {
        let glow = plates(true, &[("ring", GLOW), ("star", GLOW)]);
        assert_eq!(runs(&glow, &[1, 0, 1, 0]).len(), 1);
    }

    #[test]
    fn particles_are_gathered_by_texture_unless_the_file_keeps_their_order() {
        let parts = [("smoke", SHADE), ("ash", SHADE)];
        let born = [1, 0, 1, 0];
        assert_eq!(runs(&plates(false, &parts), &born), [[1, 1], [0, 0]]);
        assert_eq!(runs(&plates(true, &parts), &born), [[1], [0], [1], [0]]);
    }

    #[test]
    fn nothing_is_gathered_across_a_mesh_that_writes_depth() {
        let mut rock = plates(false, &[("dust", SHADE), ("rock", SHADE)]);
        rock.nodes[1].render_shape = RenderShape::Mesh;
        assert!(draw_slots(&rock)[1].solid);
        assert_eq!(runs(&rock, &[0, 1, 0]), [[0], [1], [0]]);
    }
}
