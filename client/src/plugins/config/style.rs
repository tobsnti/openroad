//! The look of the client (`style`): the original's or our own.
//!
//! A style is a partial YAML file (`styles/<style>.yaml`, compiled in), a config
//! source like the quality presets (`preset.rs`). The presets say what a machine
//! can carry, a style says how the client looks. The order of the two decides
//! who wins on a shared key:
//! - `modern` lies *under* the preset, which may switch off an effect that costs
//!   too much (a veto).
//! - `original` lies *over* the preset: it only takes our additions away.
//!
//! `config.yaml` and the saved rows of the options window win over both.

use serde::{Deserialize, Serialize};

#[derive(Deserialize, Serialize, Debug, Clone, Copy, PartialEq, Eq, Default)]
#[serde(rename_all = "snake_case")]
pub enum Style {
    Original,
    #[default]
    Modern,
}

impl Style {
    pub fn layer(self) -> &'static str {
        match self {
            Self::Original => include_str!("styles/original.yaml"),
            Self::Modern => include_str!("styles/modern.yaml"),
        }
    }

    pub fn name(self) -> &'static str {
        match self {
            Self::Original => "original",
            Self::Modern => "modern",
        }
    }

    /// The built-in layers, lowest first. `preset` is the quality preset's.
    pub fn stack(self, preset: Option<&'static str>) -> impl Iterator<Item = &'static str> {
        let layers = match self {
            Self::Original => [preset, Some(self.layer())],
            Self::Modern => [Some(self.layer()), preset],
        };
        layers.into_iter().flatten()
    }
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeMap;

    use serde_yaml::Value;

    use super::*;
    use crate::assets::m::block_splat_material::TerrainSlopeSampling;
    use crate::plugins::config::audio::InBackground;
    use crate::plugins::config::graphics::{EdgeSmoothing, Fireworks, TonemappingConfig};
    use crate::plugins::config::preset::{HostSummary, QualityPreset};
    use crate::plugins::config::{ClientConfig, SavedLayers};

    const TIERS: [QualityPreset; 5] = [
        QualityPreset::Minimal,
        QualityPreset::Low,
        QualityPreset::Medium,
        QualityPreset::High,
        QualityPreset::Ultra,
    ];

    /// Every scalar of a layer under its dotted path.
    fn keys(layer: &str) -> BTreeMap<String, Value> {
        fn walk(path: &str, value: &Value, out: &mut BTreeMap<String, Value>) {
            let Some(map) = value.as_mapping() else {
                out.insert(path.to_string(), value.clone());
                return;
            };
            for (key, value) in map {
                let key = key.as_str().expect("keys are strings");
                let path = if path.is_empty() {
                    key.to_string()
                } else {
                    format!("{path}.{key}")
                };
                walk(&path, value, out);
            }
        }
        let mut out = BTreeMap::new();
        walk("", &serde_yaml::from_str(layer).expect("yaml"), &mut out);
        out
    }

    /// Loads the example config, with `edit` applied, on the preset `tier`.
    fn load(tier: QualityPreset, edit: impl FnOnce(&mut Value)) -> ClientConfig {
        let saved = SavedLayers {
            preset: Some(tier),
            ..Default::default()
        };
        load_saved(saved, edit)
    }

    fn load_saved(saved: SavedLayers, edit: impl FnOnce(&mut Value)) -> ClientConfig {
        let example =
            std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../config.example.yaml");
        let text = std::fs::read_to_string(example).expect("config.example.yaml is readable");
        let mut config: Value = serde_yaml::from_str(&text).expect("config.example.yaml is yaml");
        edit(&mut config);
        let dir = std::env::temp_dir().join(format!(
            "openroad-cfg-style-{}-{:?}",
            std::process::id(),
            std::thread::current().id()
        ));
        std::fs::create_dir_all(&dir).expect("temp dir");
        let text = serde_yaml::to_string(&config).expect("serialize");
        std::fs::write(dir.join("config.yaml"), text).expect("write");
        let loaded = ClientConfig::from_file_with_preset(
            dir.join("config").to_str().expect("utf-8"),
            || None,
            HostSummary::UNCONSTRAINED,
            saved,
        );
        std::fs::remove_dir_all(&dir).ok();
        loaded.expect("the edited example loads")
    }

    /// A key in one file only is a look the other style forgot to answer. The one
    /// exception: `original` lies over the presets, so an `edge_smoothing` there
    /// would undo the `off` of the low ones.
    #[test]
    fn both_styles_set_the_same_keys() {
        let mut modern = keys(Style::Modern.layer());
        assert!(modern.remove("graphics.edge_smoothing").is_some());
        let original = keys(Style::Original.layer());
        assert!(
            modern.keys().eq(original.keys()),
            "{modern:?}\n{original:?}"
        );
    }

    /// The look has one source. A preset may only take a part of it away: down
    /// to the original's value, or to the cheaper half of the slope sampling.
    #[test]
    fn a_preset_sets_a_style_key_only_as_a_veto() {
        let original = keys(Style::Original.layer());
        for tier in TIERS {
            for (key, value) in keys(tier.layer().expect("concrete tiers have a layer")) {
                let Some(plain) = original.get(&key) else {
                    continue;
                };
                let cheaper = key == "graphics.terrain.slope_sampling" && value == "blend";
                assert!(value == *plain || cheaper, "{}: {key}", tier.name());
            }
        }
    }

    /// `modern` on every preset is the look the client had before the styles
    /// existed. This table is that look: a change here is a change of the picture.
    #[test]
    fn modern_is_the_look_from_before_the_styles() {
        use QualityPreset::*;
        use TerrainSlopeSampling::{Blend, Full, Off};
        use TonemappingConfig::{None as NoCurve, TonyMcMapface};
        // tier, rim, slope sampling, tonemapping, shore fade, absorption,
        // underwater view, soft particles
        let looks = [
            (Minimal, false, Off, NoCurve, 0.0, 0.0, false, 0.0),
            (Low, false, Off, NoCurve, 0.0, 0.0, false, 0.0),
            (Medium, true, Blend, NoCurve, 0.0, 0.0, true, 0.0),
            (High, true, Full, TonyMcMapface, 30.0, 1.0, true, 10.0),
            (Ultra, true, Full, TonyMcMapface, 30.0, 1.0, true, 10.0),
        ];
        for (tier, rim, slope, curve, shore, absorption, underwater, soft) in looks {
            let config = load(tier, |_| {});
            let name = tier.name();
            assert_eq!(config.style, Style::Modern, "{name}");
            let graphics = &config.graphics;
            assert_eq!(graphics.rim.enabled, rim, "{name}");
            assert_eq!(graphics.terrain.slope_sampling, slope, "{name}");
            assert_eq!(graphics.tonemapping, curve, "{name}");
            assert_eq!(graphics.water.shore_fade, shore, "{name}");
            assert_eq!(graphics.water.absorption, absorption, "{name}");
            assert_eq!(graphics.water.underwater_view, underwater, "{name}");
            assert_eq!(graphics.effect_soft_fade, soft, "{name}");
            assert_eq!(graphics.sheen.shine_pow, 2.0, "{name}");
            assert!(graphics.weather.snow_cover, "{name}");
            assert_eq!(graphics.fireworks, Fireworks::NewYear, "{name}");
            let lives = !matches!(tier, Minimal | Low);
            assert_eq!(graphics.ambient_life, lives, "{name}");
            assert!(config.combat.target_key_finds_monsters, "{name}");
            assert!(config.combat.gather_all, "{name}");
            assert!(config.hud.window_fades, "{name}");
            assert!(config.hud.gauge_glide, "{name}");
            assert_eq!(config.input.camera_farthest, 400.0, "{name}");
            assert!(config.input.left_click_uses_slot, "{name}");
            assert!(config.input.walk_around, "{name}");
            assert!(config.hud.target_percent, "{name}");
            assert!(config.hud.buff_time, "{name}");
            assert!(config.hud.item_plus, "{name}");
            assert!(config.hud.spread_stall_titles, "{name}");
            assert!(config.hud.own_mark, "{name}");
            assert!(config.hud.item_links, "{name}");
            assert!(config.hud.window_snap, "{name}");
            assert!(config.hud.item_locks, "{name}");
            assert!(config.hud.raise_on_click, "{name}");
            assert!(config.hud.last_hit_told, "{name}");
            assert!(config.hud.bag_sort, "{name}");
            assert!(config.hud.item_search, "{name}");
            assert!(config.hud.sharp_pictures, "{name}");
            assert!(config.hud.low_life_edge, "{name}");
            assert!(config.hud.slot_shows_lack, "{name}");
            assert!(config.chat.idle_fade, "{name}");
            assert_eq!(config.hud.low_vitals_caution_percent, 30, "{name}");
            assert!(config.hud.bag_news, "{name}");
            assert!(!config.hud.toast_original_warning_color, "{name}");
            assert!(config.hud.hide_statup_when_empty, "{name}");
            assert!(config.hud.party.show_masteries, "{name}");
            assert_eq!(config.audio.in_background, InBackground::Full, "{name}");
            assert!(config.audio.call_sounds, "{name}");
            assert_eq!(config.audio.pitch_spread, 0.04, "{name}");
            assert!(config.audio.ambience_fades, "{name}");
            assert!(config.audio.own_cues, "{name}");
            assert!(config.scenes.soft_transitions, "{name}");
            assert!(config.scenes.whole_figure, "{name}");
            assert!(config.scenes.creation_shadow, "{name}");
            assert!(config.scenes.notice_at_login, "{name}");
            assert!(!config.fonts.pk2_faces, "{name}");
        }
    }

    /// SMAA is `modern`'s from `high` up. `original` keeps FXAA there, and neither
    /// style smooths where the preset saves the pass.
    #[test]
    fn the_edge_smoothing_of_every_preset_and_style() {
        use EdgeSmoothing::{Fxaa, Off, Smaa};
        // tier, modern, original
        for (tier, modern, original) in [
            (QualityPreset::Minimal, Off, Off),
            (QualityPreset::Low, Off, Off),
            (QualityPreset::Medium, Fxaa, Fxaa),
            (QualityPreset::High, Smaa, Fxaa),
            (QualityPreset::Ultra, Smaa, Fxaa),
        ] {
            for (style, expected) in [("modern", modern), ("original", original)] {
                let config = load(tier, |config| config["style"] = style.into());
                let smoothing = config.graphics.edge_smoothing;
                assert_eq!(smoothing, expected, "{} {style}", tier.name());
            }
        }
    }

    /// A `config.yaml` from before `edge_smoothing` may still say `fxaa`. It loads,
    /// and the key does nothing.
    #[test]
    fn an_old_fxaa_key_still_loads() {
        let config = load(QualityPreset::High, |config| {
            config["graphics"]["fxaa"] = false.into();
        });
        assert_eq!(config.graphics.edge_smoothing, EdgeSmoothing::Smaa);
    }

    /// The original wins over the preset, and `config.yaml` over the original.
    /// This also fails if the example sets a style key and so pins it for every
    /// config copied from it.
    #[test]
    fn original_wins_over_the_preset_and_the_file_over_both() {
        let config = load(QualityPreset::Ultra, |config| {
            config["style"] = "original".into();
            config["graphics"]["tonemapping"] = "reinhard_luminance".into();
        });
        assert_eq!(config.style, Style::Original);
        let graphics = &config.graphics;
        assert_eq!(graphics.tonemapping, TonemappingConfig::ReinhardLuminance);
        assert!(!graphics.rim.enabled);
        assert_eq!(graphics.sheen.shine_pow, 1.0);
        assert_eq!(graphics.terrain.slope_sampling, TerrainSlopeSampling::Off);
        assert_eq!(graphics.water.shore_fade, 0.0);
        assert_eq!(graphics.water.absorption, 0.0);
        assert!(!graphics.water.underwater_view);
        assert_eq!(graphics.effect_soft_fade, 0.0);
        assert!(!graphics.weather.snow_cover);
        assert_eq!(graphics.fireworks, Fireworks::Off);
        assert!(!graphics.ambient_life);
        assert!(!config.combat.target_key_finds_monsters);
        assert!(!config.combat.gather_all);
        assert!(!config.hud.window_fades);
        assert!(!config.hud.gauge_glide);
        assert_eq!(config.input.camera_farthest, 150.0);
        assert!(!config.input.left_click_uses_slot);
        assert!(!config.input.walk_around);
        assert!(!config.hud.target_percent);
        assert!(!config.hud.buff_time);
        assert!(!config.hud.item_plus);
        assert!(!config.hud.spread_stall_titles);
        assert!(!config.hud.own_mark);
        assert!(!config.hud.item_links);
        assert!(!config.hud.window_snap);
        assert!(!config.hud.item_locks);
        assert!(!config.hud.raise_on_click);
        assert!(!config.hud.last_hit_told);
        assert!(!config.hud.bag_sort);
        assert!(!config.hud.item_search);
        assert!(!config.hud.sharp_pictures);
        assert!(!config.hud.low_life_edge);
        assert!(!config.hud.slot_shows_lack);
        assert!(!config.chat.idle_fade);
        assert_eq!(config.hud.low_vitals_caution_percent, 0);
        assert!(!config.hud.bag_news);
        assert!(config.hud.toast_original_warning_color);
        assert!(!config.hud.hide_statup_when_empty);
        assert!(!config.hud.party.show_masteries);
        assert_eq!(config.audio.in_background, InBackground::Mute);
        assert!(!config.audio.call_sounds);
        assert_eq!(config.audio.pitch_spread, 0.0);
        assert!(!config.audio.ambience_fades);
        assert!(!config.audio.own_cues);
        assert!(!config.scenes.soft_transitions);
        assert!(!config.scenes.whole_figure);
        assert!(!config.scenes.creation_shadow);
        assert!(!config.scenes.notice_at_login);
        assert!(config.fonts.pk2_faces);
        // what is no question of style stays the preset's
        assert_eq!(graphics.msaa.0, 4);
    }

    /// The options window's saved row outranks the file's `style`, and the
    /// config says which style it was built with.
    #[test]
    fn a_saved_style_row_outranks_the_file() {
        let saved = SavedLayers {
            style: Some(Style::Original),
            preset: Some(QualityPreset::High),
        };
        let config = load_saved(saved, |config| config["style"] = "modern".into());
        assert_eq!(config.style, Style::Original);
        assert!(!config.graphics.rim.enabled);
        assert!(!config.hud.window_fades);
    }
}
