//! Placement by name (KONZEPT/06 §6.1.6, §6.4.9, C Nachtrag 44): a layout of
//! our own that names blocks of the original's file and gives only their rect.
//!
//! Idea: the player's file has a window's controls, their art and their text
//! keys; what it lacks is where the original's program put those it leaves at
//! `0,0` (61 of the 90 register blocks do). A block of our file that has
//! nothing but `Rect` is such a placement: its NAME must stand in the
//! original's file, and the control comes from there at our rect. A block with
//! nothing in it takes the control as the original has it, rect and all, for
//! the controls it does place. Every other block of our file is a full block
//! of its own. So we copy nothing and write down only what is ours.

use crate::resinfo::{Element, Section, Value};
use crate::tree::{IRect, LayoutDoc, LayoutNode, LayoutWindow};

fn rect_of(element: &Element) -> Option<IRect> {
    match element.entries.get("Rect")? {
        &Value::Rect {
            x,
            y,
            width,
            height,
        } => Some(IRect {
            x,
            y,
            w: width,
            h: height,
        }),
        _ => None,
    }
}

/// Whether `element` of our file is a placement: a block with only its rect,
/// or with nothing.
pub fn is_placement(element: &Element) -> bool {
    match element.entries.len() {
        0 => true,
        1 => rect_of(element).is_some(),
        _ => false,
    }
}

/// The window `section` of `original`, at the place of `ours` (a section of
/// our file): each placement moves the original's control of that name to its
/// rect, taking it from another section when this one lacks it; each full
/// block is added as it is. What comes from another section lies behind the
/// section's own controls: in the original it is part of the screen the
/// section's window opens over (the frame of a panel). Our file is read like
/// the original's, the first block on top. A section the original does not
/// have is a window of ours, made only of what our file names. The placements
/// whose name the original's file does not have come back in the second
/// value.
pub fn place_window(
    original: &LayoutDoc,
    section: &str,
    ours: &Section,
) -> (LayoutWindow, Vec<String>) {
    let mut root = (original.windows.iter())
        .find(|w| w.section == section)
        .map(|w| w.root.clone())
        .unwrap_or_default();
    let mut behind = Vec::new();
    let mut missing = Vec::new();
    // the tree lists back to front, the file the topmost block first
    for element in ours.structs.iter().rev() {
        if !is_placement(element) {
            root.push(LayoutNode::from_element(element));
            continue;
        }
        let rect = rect_of(element);
        if let Some(node) = root.iter_mut().find(|n| n.name == element.name) {
            node.rect = rect.unwrap_or(node.rect);
            continue;
        }
        let elsewhere = original
            .windows
            .iter()
            .find_map(|w| w.root.iter().find(|n| n.name == element.name));
        match elsewhere {
            Some(node) => behind.push(LayoutNode {
                rect: rect.unwrap_or(node.rect),
                ..node.clone()
            }),
            None => missing.push(element.name.clone()),
        }
    }
    behind.append(&mut root);
    let [x, y, w, h] = ours.rect;
    let placed = LayoutWindow {
        section: section.to_string(),
        rect: IRect { x, y, w, h },
        root: behind,
    };
    (placed, missing)
}

#[cfg(test)]
mod test {
    use super::*;
    use crate::preprocess::Defines;
    use crate::tree::{read_resinfo, read_resinfo_text, Art};

    const ORIGINAL: &str = "Interface Text\nSection = Form,\"0,0,0,0\",\"0\"\n{\n\
        GDR_EDIT:CIFEdit\n{\nRect=RECT,\"110,32,135,20\"\n}\n}\n\
        Section = Parts,\"0,0,0,0\",\"0\"\n{\n\
        GDR_OK:CIFButton\n{\nRect=RECT,\"0,0,91,41\"\nDDJ=STRING,\"interface\\\\x\\\\ok.ddj\"\n}\n}\n";

    /// The section's own controls keep their data; a placement moves one or
    /// brings one of another section in at its rect, behind the section's
    /// own; a full block is ours; a placement of a name the original lacks is
    /// reported.
    #[test]
    fn our_file_places_the_originals_controls() {
        let original =
            read_resinfo("original.txt", ORIGINAL.as_bytes(), &Defines::default()).unwrap();
        let ours = read_resinfo_text(
            "Interface Text\nSection = Form,\"368,314,288,190\",\"0\"\n{\n\
             GDR_OK:CIFButton\n{\nRect=RECT,\"50,145,91,41\"\n}\n\
             ORW_FORM_NOTE:CIFStatic\n{\nRect=RECT,\"10,170,100,15\"\nText=STRING,\"ORUI_NOTE\"\n}\n\
             GDR_GONE:CIFButton\n{\nRect=RECT,\"0,0,1,1\"\n}\n}\n"
                .as_bytes(),
            &Defines::default(),
        )
        .unwrap();
        let (window, missing) = place_window(&original, "Form", &ours.0[0]);
        assert_eq!(
            window.rect,
            IRect {
                x: 368,
                y: 314,
                w: 288,
                h: 190
            }
        );
        let at = |name: &str| window.root.iter().find(|n| n.name == name).unwrap();
        assert_eq!(
            at("GDR_EDIT").rect,
            IRect {
                x: 110,
                y: 32,
                w: 135,
                h: 20
            }
        );
        let ok = at("GDR_OK");
        assert_eq!(
            ok.rect,
            IRect {
                x: 50,
                y: 145,
                w: 91,
                h: 41
            }
        );
        assert!(matches!(&ok.art, Art::Image(path) if path.ends_with("ok.ddj")));
        assert_eq!(at("ORW_FORM_NOTE").text_key.as_deref(), Some("ORUI_NOTE"));
        let names: Vec<&str> = window.root.iter().map(|n| n.name.as_str()).collect();
        assert_eq!(names, ["GDR_OK", "GDR_EDIT", "ORW_FORM_NOTE"]);
        assert_eq!(missing, ["GDR_GONE"]);
    }

    /// A section of ours that the original lacks holds only what it places.
    #[test]
    fn our_own_section_holds_only_its_placements() {
        let original =
            read_resinfo("original.txt", ORIGINAL.as_bytes(), &Defines::default()).unwrap();
        let ours = read_resinfo_text(
            "Interface Text\nSection = Bar,\"0,0,300,42\",\"0\"\n{\n\
             GDR_OK:CIFButton\n{\nRect=RECT,\"104,0,92,41\"\n}\n}\n"
                .as_bytes(),
            &Defines::default(),
        )
        .unwrap();
        let (window, missing) = place_window(&original, "Bar", &ours.0[0]);
        assert_eq!(window.section, "Bar");
        let names: Vec<&str> = window.root.iter().map(|n| n.name.as_str()).collect();
        assert_eq!(names, ["GDR_OK"]);
        assert_eq!(window.root[0].rect.x, 104);
        assert!(missing.is_empty());
    }

    /// Our file stacks like the original's: its first block lies on top, so
    /// the frame it brings in goes last.
    #[test]
    fn the_first_block_of_our_file_lies_on_top() {
        let original = read_resinfo(
            "original.txt",
            "Interface Text\nSection = Parts,\"0,0,0,0\",\"0\"\n{\n\
             GDR_FRAME:CIFStatic\n{\nRect=RECT,\"0,0,288,140\"\n}\n\
             GDR_OK:CIFButton\n{\nRect=RECT,\"0,0,91,41\"\n}\n}\n"
                .as_bytes(),
            &Defines::default(),
        )
        .unwrap();
        let ours = read_resinfo_text(
            "Interface Text\nSection = Bar,\"0,0,288,191\",\"0\"\n{\n\
             GDR_OK:CIFButton\n{\nRect=RECT,\"43,150,91,41\"\n}\n\
             ORW_NOTE:CIFStatic\n{\nRect=RECT,\"10,170,100,15\"\nText=STRING,\"ORUI_NOTE\"\n}\n\
             ORW_LINE:CIFStatic\n{\nRect=RECT,\"10,185,100,15\"\nText=STRING,\"ORUI_LINE\"\n}\n\
             GDR_FRAME:CIFStatic\n{\nRect=RECT,\"0,0,288,140\"\n}\n}\n"
                .as_bytes(),
            &Defines::default(),
        )
        .unwrap();
        let (window, _) = place_window(&original, "Bar", &ours.0[0]);
        let names: Vec<&str> = window.root.iter().map(|n| n.name.as_str()).collect();
        // back to front: the frame under the button, the first full block on top
        assert_eq!(names, ["GDR_FRAME", "GDR_OK", "ORW_LINE", "ORW_NOTE"]);
    }

    /// An empty block takes the original's control with its own rect.
    #[test]
    fn an_empty_block_keeps_the_originals_rect() {
        let original =
            read_resinfo("original.txt", ORIGINAL.as_bytes(), &Defines::default()).unwrap();
        let ours = read_resinfo_text(
            "Interface Text\nSection = Bar,\"0,0,1600,1200\",\"0\"\n{\n\
             GDR_EDIT:CIFEdit\n{\n}\n}\n"
                .as_bytes(),
            &Defines::default(),
        )
        .unwrap();
        assert!(ours.0[0].structs.iter().all(is_placement));
        let (window, missing) = place_window(&original, "Bar", &ours.0[0]);
        let rects: Vec<IRect> = window.root.iter().map(|n| n.rect).collect();
        assert_eq!(
            rects,
            [IRect {
                x: 110,
                y: 32,
                w: 135,
                h: 20
            }]
        );
        assert!(missing.is_empty());
    }
}
