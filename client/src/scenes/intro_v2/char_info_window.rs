//! The info box of the character selection as a window of the window service,
//! built from the player's own `pscharacterselect.txt`: section `Info` has
//! every control at its rect, and our `or_charselect.txt` brings in its frame
//! `GDR_STA_CHARINFO` from section `Select`, which leaves it at `0,0`.

use bevy::prelude::*;
use bevy::ui::UiTargetCamera;
use packets::agent::prelude::LobbyCharacter;
use sro_ui::bind::{Bind, LayoutRef, WindowPlace, WindowSpec};
use sro_ui::command::WindowId;
use sro_ui::windows::WindowRoot;

use crate::assets::textdata::leveldata::max_hp_or_mp;
use crate::plugins::textdata::ClientLevelData;

use super::chrome::UPPER_BAR_END;

/// The controls of section `Info`, by their NAME.
const NAME: &str = "GDR_STA_NAME";
const LEVEL: &str = "GDR_STA_LEVEL";
const EXP: &str = "GDR_STA_EXP";
const SP: &str = "GDR_STA_SP";
const HP: &str = "GDR_GAU_HP";
const MP: &str = "GDR_GAU_MP";

pub struct CharInfoWindow;

/// What the info box shows: the selected character, or nothing.
#[derive(Resource, Default, Debug, Clone, PartialEq)]
pub struct CharInfo(pub Option<Shown>);

#[derive(Debug, Clone, PartialEq)]
pub struct Shown {
    pub name: String,
    pub level: String,
    pub exp: String,
    pub stat_points: String,
    pub hp: f32,
    pub mp: f32,
}

impl Shown {
    pub fn of(info: &LobbyCharacter, level_data: &ClientLevelData) -> Self {
        // exp is shown as the share of the level's requirement
        // (leveldata.txt column 1), like the original client
        let exp = match level_data.max_exp(info.level) {
            Some(max) if max > 0 => format!("{:.2}%", info.exp_offset as f64 / max as f64 * 100.0),
            _ => "-".to_string(),
        };
        // The lobby carries current HP/MP but no maximum; the maximum follows
        // offline from the server's `1.02^(level-1) * stat * 10` curve
        // (`docs/stat-derivation-server-spec.md` §5), whose shape alone is [V].
        // Whether the original draws a partial bar here is [U].
        Self {
            name: info.name.clone(),
            level: info.level.to_string(),
            exp,
            stat_points: info.stat_points.to_string(),
            hp: gauge_fill(info.hp, max_hp_or_mp(info.level, info.str)),
            mp: gauge_fill(info.mp, max_hp_or_mp(info.level, info.int)),
        }
    }
}

/// Fill of a `current / max` gauge, clamped to `[0, 1]`; an unknown maximum
/// (`0`) shows a full bar, since a 0-width bar would be a claim we cannot back.
fn gauge_fill(current: u32, max: u32) -> f32 {
    if max == 0 {
        return 1.0;
    }
    (current as f32 / max as f32).clamp(0.0, 1.0)
}

impl WindowSpec for CharInfoWindow {
    const ID: WindowId = WindowId("char_info");
    const LAYOUT: LayoutRef = LayoutRef::ClassSection {
        class: "CPSCharacterSelect",
        section: "Info",
    };
    const PLACES: Option<&'static str> = Some("or_charselect.txt");
    const PLACE: WindowPlace = WindowPlace::ScreenPoint(1.0, UPPER_BAR_END);
    type Zustand = CharInfo;

    fn bind(z: &CharInfo, b: &mut Bind) {
        let Some(shown) = &z.0 else {
            return;
        };
        b.text(NAME, shown.name.clone());
        b.text(LEVEL, shown.level.clone());
        b.text(EXP, shown.exp.clone());
        b.text(SP, shown.stat_points.clone());
        b.progress(HP, shown.hp);
        b.progress(MP, shown.mp);
    }
}

/// The built info box goes onto the intro's camera.
pub fn wire_char_info(
    add: On<Add<WindowRoot>>,
    roots: Query<&WindowRoot>,
    cameras: Query<Entity, With<Camera2d>>,
    mut commands: Commands,
) {
    if !matches!(roots.get(add.entity), Ok(WindowRoot(id)) if *id == CharInfoWindow::ID) {
        return;
    }
    if let Some(camera) = cameras.iter().next() {
        commands.entity(add.entity).insert(UiTargetCamera(camera));
    }
}

#[cfg(test)]
pub(super) mod tests {
    use super::*;

    /// Section `name` of our `or_charselect.txt`.
    pub(in crate::scenes::intro_v2) fn our_section(name: &str) -> sro_layout::resinfo::Section {
        our_section_in("or_charselect.txt", name)
    }

    /// Section `name` of our layout file `file`.
    pub(in crate::scenes::intro_v2) fn our_section_in(
        file: &str,
        name: &str,
    ) -> sro_layout::resinfo::Section {
        use sro_layout::preprocess::Defines;
        use sro_layout::tree::read_resinfo_text;

        let ours = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("../assets/ui/layout")
            .join(file);
        let ours = read_resinfo_text(&std::fs::read(ours).unwrap(), &Defines::default()).unwrap();
        ours.0.into_iter().find(|s| s.name == name).unwrap()
    }

    /// Section `name` of the player's `pscharacterselect.txt` at the place
    /// of ours; every placement of ours must name a control of it.
    pub(in crate::scenes::intro_v2) fn placed_in_the_players_file(
        name: &str,
    ) -> sro_layout::tree::LayoutWindow {
        placed_in("pscharacterselect.txt", "or_charselect.txt", name)
    }

    /// Section `name` of the player's `resinfo/<original>` at the place of
    /// ours in `ours`.
    pub(in crate::scenes::intro_v2) fn placed_in(
        original: &str,
        ours: &str,
        name: &str,
    ) -> sro_layout::tree::LayoutWindow {
        use sro_layout::places::place_window;
        use sro_layout::preprocess::Defines;
        use sro_layout::resinfo::DEFINE_FILE;
        use sro_layout::tree::read_resinfo;
        use sro_textdata::decode_textdata;

        let media =
            std::path::PathBuf::from(std::env::var("SRO_MEDIA_DIR").expect("SRO_MEDIA_DIR"));
        let defines = Defines::parse(&decode_textdata(
            &std::fs::read(media.join(DEFINE_FILE)).unwrap(),
        ));
        let bytes = std::fs::read(media.join("resinfo").join(original)).unwrap();
        let mut file = read_resinfo(original, &bytes, &defines).unwrap();
        file.fill_parts();
        let (window, missing) = place_window(&file, name, &our_section_in(ours, name));
        assert!(missing.is_empty(), "{missing:?}");
        window
    }

    /// Our layout file builds without the player's data: it only places the
    /// frame, and copies nothing.
    #[test]
    fn our_info_layout_only_places() {
        use sro_layout::places::is_placement;

        let section = our_section("Info");
        assert_eq!(section.rect, [-271, 41, 228, 140]);
        let names: Vec<&str> = section.structs.iter().map(|e| e.name.as_str()).collect();
        assert_eq!(names, ["GDR_STA_CHARINFO"]);
        assert!(section.structs.iter().all(is_placement));
    }

    /// The placement names a control of the player's `pscharacterselect.txt`,
    /// and the box has every control `bind` writes.
    /// Run with `SRO_MEDIA_DIR=<dir> cargo test -p client char_info -- --ignored`.
    #[test]
    #[ignore = "reads the player's unpacked Media.pk2 (SRO_MEDIA_DIR)"]
    fn our_placement_is_in_the_players_pscharacterselect() {
        let window = placed_in_the_players_file("Info");
        for name in [NAME, LEVEL, EXP, SP, HP, MP, "GDR_STA_CHARINFO"] {
            assert!(window.root.iter().any(|n| n.name == name), "{name}");
        }
    }

    /// The selected character goes onto the box by the controls' names.
    #[test]
    fn the_character_is_bound_by_name() {
        use sro_ui::bind::{Op, Target};

        let shown = Shown {
            name: "Gilgamesh".into(),
            level: "10".into(),
            exp: "0.00%".into(),
            stat_points: "0".into(),
            hp: 0.5,
            mp: 1.0,
        };
        let mut b = Bind::default();
        CharInfoWindow::bind(&CharInfo(Some(shown)), &mut b);
        let named = |key: &str| {
            b.ops()
                .iter()
                .find(|(t, _)| matches!(t, Target::Ctl(k) if k.0 == key))
                .map(|(_, op)| op.clone())
        };
        assert_eq!(named(NAME), Some(Op::Text("Gilgamesh".into())));
        assert_eq!(named(HP), Some(Op::Progress(0.5)));
        let mut empty = Bind::default();
        CharInfoWindow::bind(&CharInfo(None), &mut empty);
        assert!(empty.ops().is_empty());
    }

    /// The gauges used to be pinned at 100%. The fill is
    /// `current / (1.02^(level-1) * stat * 10)`, clamped, full when unknown.
    #[test]
    fn gauges_fill_from_the_derived_maximum() {
        assert_eq!(gauge_fill(200, max_hp_or_mp(1, 20)), 1.0);
        assert_eq!(gauge_fill(100, max_hp_or_mp(1, 20)), 0.5);
        assert_eq!(max_hp_or_mp(17, 36), 494);
        assert_eq!(max_hp_or_mp(17, 84), 1153);
        assert_eq!(gauge_fill(247, 494), 0.5);
        assert_eq!(gauge_fill(0, 0), 1.0, "unknown max -> full bar");
        assert_eq!(gauge_fill(0, 200), 0.0, "a dead character reads empty");
        assert_eq!(gauge_fill(999, 200), 1.0, "over-max clamps to full");
        assert_eq!(max_hp_or_mp(0, 20), 200);
    }
}
