use std::collections::HashMap;
use std::io::Cursor;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;

use bevy::asset::{io::Reader, Asset, AssetLoader, AssetServer, LoadContext};
use bevy::camera::Exposure;
use bevy::color::LinearRgba;
use bevy::pbr::ExtendedMaterial;
use bevy::prelude::{trace, AlphaMode, Color, Handle, Image, StandardMaterial};
use bevy::reflect::TypePath;
use bevy::render::render_resource::Face;
use thiserror::Error;

use crate::assets::bmt::rim::{RimExtension, RimSettings, SroRimMaterial};
use crate::assets::bmt::sheen::{
    SheenExtension, SheenSettings, SroSheenMaterial, ENV_SPHEREMAP_PATH, SHEEN_ALPHA_CUTOUT,
    SHINE_SPHEREMAP_PATH,
};

use crate::util::buf_ext::BufExt;

/// The material records and their reader live in `sro_formats::bmt`; this
/// module adds the Bevy asset, its loader and the render materials.
pub use sro_formats::bmt::*;

#[derive(TypePath, Asset, Debug, Clone)]
pub struct JMXVBMT {
    pub materials: Vec<SroMaterial>,
    /// Each material's diffuse texture, keyed by [`material_label`]. Filled by
    /// [`BmtLoader`] (empty when parsed standalone); materials with no diffuse
    /// map have no entry. Kept so the rim/sheen variants can be built on
    /// demand from the loaded set instead of up front for every material.
    pub diffuse_textures: HashMap<String, Handle<Image>>,
    /// The labeled sub-asset [`BmtLoader`] builds for each material, keyed by
    /// [`material_label`]. Held here, as `bevy_gltf`'s `Gltf` holds its
    /// materials, so that they live as long as the set: Bevy frees a labeled
    /// asset that nobody holds in the frame its load ends, and a mesh asking
    /// for it after that reloads the whole file and gets it frames later.
    pub labeled_materials: HashMap<String, Handle<StandardMaterial>>,
}

impl JMXVBMT {
    /// Reads a material set from `body`, the file after its 12-byte signature
    /// (see [`read_materials`]).
    pub fn from(body: &[u8], path: PathBuf) -> Self {
        Self {
            materials: read_materials(body, path),
            diffuse_textures: HashMap::new(),
            labeled_materials: HashMap::new(),
        }
    }

    /// The material `name` refers to (case-insensitively, see
    /// [`material_label`]).
    pub fn material(&self, name: &str) -> Option<&SroMaterial> {
        let label = material_label(name);
        let mut materials = self.materials.iter();
        materials.find(|material| material_label(&material.name) == label)
    }

    /// The material `name` refers to and its diffuse texture, if both exist.
    pub fn material_with_texture(&self, name: &str) -> Option<(&SroMaterial, &Handle<Image>)> {
        let texture = self.diffuse_textures.get(&material_label(name))?;
        Some((self.material(name)?, texture))
    }
}

/// The config-derived settings the rim and sheen material variants start from
/// (see [`SroMaterialExt::to_rim_material`] / [`SroMaterialExt::to_sheen_material`]).
/// The client bin inserts it from `graphics.{sheen,rim}` before the app runs;
/// without it (tools, tests) the variants fall back to the faithful defaults
/// (no ambient rim, neutral sheen).
#[derive(bevy::prelude::Resource, Clone, Copy, Debug)]
pub struct BmtMaterialDefaults {
    /// Base settings of the sheen / sheen-cutout variants.
    pub sheen: SheenSettings,
    /// `Some` = character-class meshes use a rim variant with these settings
    /// (see `PreparedMeshGroups::prepare`); `None` = rim disabled.
    pub rim: Option<RimSettings>,
    /// `false` = sheen resources draw with the plain opaque material
    /// ([`SroMaterialExt::to_unsheened_material`]) instead of the sheen extension
    /// (`graphics.sheen.enabled`, the Metallic Sheen option).
    pub sheen_enabled: bool,
}

impl Default for BmtMaterialDefaults {
    fn default() -> Self {
        Self {
            sheen: SheenSettings::default(),
            rim: None,
            sheen_enabled: true,
        }
    }
}

/// Whether cut-out materials spread their edge across the MSAA samples instead
/// of deciding each texel yes/no, shared with the `.bmt` loader.
///
/// Same mechanism and the same reason as [`TextureDetailLevel`]: the loader
/// runs on the async task pool and this module is part of the parser library,
/// which cannot see config types. The client pushes
/// `graphics.foliage_alpha_to_coverage` in here; materials keep the mode they
/// were loaded with, so a change reaches what loads afterwards.
///
/// [`TextureDetailLevel`]: crate::assets::texture_detail::TextureDetailLevel
#[derive(bevy::prelude::Resource, Clone, Default)]
pub struct CutoutAlphaToCoverage(pub Arc<AtomicBool>);

impl CutoutAlphaToCoverage {
    pub fn enabled(&self) -> bool {
        self.0.load(Ordering::Relaxed)
    }

    pub fn set(&self, enabled: bool) {
        self.0.store(enabled, Ordering::Relaxed);
    }
}

/// The alpha mode of a cut-out: the original's hard test at `cutoff`, or the
/// same edge dithered across the MSAA samples.
///
/// Idea: `Mask` turns every leaf edge into one yes/no decision per pixel, so
/// the edge crawls as the camera turns and FXAA can only blur it afterwards.
/// `AlphaToCoverage` hands the same alpha to the MSAA coverage mask, which
/// `ultra` already pays for (`high` is single-sampled, so there it falls back
/// to the hard test below) — a deliberate deviation from the original's
/// alpha test (ref 0x80, `D3DCMP_GREATEREQUAL`, see
/// [`SroMaterialExt::to_standard_material`]) and therefore a switch.
///
/// Measured in `bevy_pbr-0.20.0`, so the fallback costs nothing and the
/// sorting does not change:
/// * at `Msaa::Off` the pipeline key falls back to `MAY_DISCARD`
///   (`src/material.rs:697-700`) and the shader then discards at
///   `alpha_cutoff`, which stays 0.5 for this mode (`src/pbr_material.rs:1190`,
///   `src/render/pbr_functions.wesl:110-118`) — identical to `Mask(0.5)`;
/// * the phase is unchanged, A2C sorts with `Opaque`
///   (`src/material.rs:1308,1754`).
pub fn cutout_alpha_mode(cutoff: f32, alpha_to_coverage: bool) -> AlphaMode {
    if alpha_to_coverage {
        AlphaMode::AlphaToCoverage
    } else {
        AlphaMode::Mask(cutoff)
    }
}

/// The cut-out threshold every `.bmt` material with an alpha channel gets: the
/// original's alpha test, `ref 0x80` with `D3DCMP_GREATEREQUAL`, in bevy's
/// 0..1 scale. Named because the live switch below has to recognise a cut-out
/// again after [`AlphaMode::AlphaToCoverage`] has thrown the number away.
pub const CUTOUT_ALPHA_CUTOFF: f32 = 0.5;

/// Move the **already loaded** cut-out materials to `alpha_to_coverage`, and
/// report how many changed.
///
/// Idea: [`CutoutAlphaToCoverage`] only reaches materials that are *built*
/// after it changes, so a live A/B — one process, one scene, one frame apart —
/// needs the loaded ones rewritten too. That is the same move
/// `render_debug`'s `effect_ldr_additive` makes for effect materials, and this
/// is its cut-out counterpart; the switch lives in `dev/render_debug.rs`, the
/// rule stays here next to the one that built those materials.
///
/// The pass is exactly the inverse of [`cutout_alpha_mode`]: a material moves
/// between `Mask(CUTOUT_ALPHA_CUTOFF)` and `AlphaToCoverage` and nothing else
/// is touched. Every other threshold therefore stays where it is — in
/// particular the sheen cut-outs at [`SHEEN_ALPHA_CUTOUT`] (1/255), whose
/// alpha is a *sheen mask* rather than transparency, which is the exclusion
/// the build-time path makes too.
pub fn retarget_cutout_materials(
    materials: &mut bevy::asset::Assets<StandardMaterial>,
    alpha_to_coverage: bool,
) -> usize {
    let want = cutout_alpha_mode(CUTOUT_ALPHA_CUTOFF, alpha_to_coverage);
    // ids first: `Assets::iter` borrows the whole collection, and the rewrite
    // below needs it mutably (and marks each touched asset modified, which is
    // what re-prepares its pipeline).
    let cutouts: Vec<_> = materials
        .iter()
        .filter(|(_, material)| is_cutout(material.alpha_mode))
        .map(|(id, _)| id)
        .collect();
    let mut changed = 0;
    for id in cutouts {
        if let Some(mut material) = materials.get_mut(id) {
            if material.alpha_mode != want {
                material.alpha_mode = want;
                changed += 1;
            }
        }
    }
    changed
}

/// Whether `mode` is one of the two a cut-out can be in.
fn is_cutout(mode: AlphaMode) -> bool {
    mode == AlphaMode::AlphaToCoverage || mode == AlphaMode::Mask(CUTOUT_ALPHA_CUTOFF)
}

/// Loads a `.bmt` material set. Only the default (alpha-masked) variant of each
/// material becomes a labeled sub-asset; the rim and sheen variants are built
/// on demand by the spawn path (`SroMaterialVariants` in the client), because
/// building all of them for every material of every set meant several extra
/// material assets per material — each extracted and prepared by the renderer
/// — when a given mesh only ever uses one.
#[derive(bevy::reflect::TypePath)]
pub struct BmtLoader {
    cutouts: CutoutAlphaToCoverage,
}

impl bevy::prelude::FromWorld for BmtLoader {
    fn from_world(world: &mut bevy::prelude::World) -> Self {
        world.init_resource::<CutoutAlphaToCoverage>();
        Self {
            cutouts: world.resource::<CutoutAlphaToCoverage>().clone(),
        }
    }
}

#[derive(Error, Debug)]
pub enum BmtLoaderError {
    #[error("IO error: {0}")]
    IO(std::io::Error),
    #[error("invalid signature: {0}")]
    Signature(String),
}

// type MaterialSet = Vec<SroMaterial>;

impl AssetLoader for BmtLoader {
    type Asset = JMXVBMT;
    type Settings = ();
    type Error = BmtLoaderError;
    async fn load(
        &self,
        reader: &mut dyn Reader,
        _settings: &Self::Settings,
        load_context: &mut LoadContext<'_>,
    ) -> Result<Self::Asset, Self::Error> {
        let mut buf = Vec::new();
        reader
            .read_to_end(&mut buf)
            .await
            .map_err(|e| BmtLoaderError::IO(e))?;
        let sig = Cursor::new(&buf).get_fixed_size_string(12);
        if sig != "JMXVBMT 0102" {
            return Err(BmtLoaderError::Signature(sig));
        }
        let mut path = load_context.path().path().to_path_buf();
        path.pop();
        // the signature matched in full, so the 12 bytes are there; the reader
        // needs the rest as a slice because it reads it twice
        let mut material = JMXVBMT::from(&buf[12..], path);

        let mut diffuse_textures = HashMap::new();
        let mut labeled_materials = HashMap::new();
        for mat in &material.materials {
            // info!("material: {}", &mat.name);
            let image: Handle<Image> = if mat.diffuse_map_is_absolute {
                let path = format!("data://{}", mat.diffuse_map_path.display());
                // info!("relative path: {}", path);
                // PathBuf::from("")
                load_context.load(path)
            } else {
                let path = format!("data://{}", mat.path.display());
                // info!("absolute path part1: '{}'", path);
                let path = format!("{}/{}", path, mat.diffuse_map_path.display());
                // info!("absolute path part2: '{}'", mat.diffuse_map_path.display());
                let p = format!("{}", mat.diffuse_map_path.display());
                if p.is_empty() {
                    trace!(
                        "empty material path in: {} for material {}",
                        load_context.path().path().display(),
                        &mat.name
                    );
                    continue;
                }
                // let mut path = PathBuf::from(format!("data://{}/{}", mat.path.display(), mat.diffuse_map_path.display()));
                // path.extend(&mat.diffuse_map_path);
                // info!("absolute path: {}", &path);
                load_context.load(path)
            };
            let standard_material = mat.to_masked_material(image.clone(), self.cutouts.enabled());
            let label = material_label(&mat.name);
            let handle = load_context.add_labeled_asset(label.clone(), standard_material);
            labeled_materials.insert(label.clone(), handle);
            diffuse_textures.insert(label, image);
        }
        material.diffuse_textures = diffuse_textures;
        material.labeled_materials = labeled_materials;

        Ok(material)
    }

    fn extensions(&self) -> &[&str] {
        &["bmt"]
    }
}

/// The two sphere maps every sheen material samples, `(shine, env)`, loaded as
/// non-color intensity maps (see [`DdjSettings::non_color`]): their stored
/// bytes are the reflection intensity, so an sRGB view would decode mid-gray
/// 128 to 0.216 instead of the intended 0.5 and halve the whole chrome term.
///
/// [`DdjSettings::non_color`]: crate::assets::ddj::DdjSettings
pub fn sheen_probe_textures(asset_server: &AssetServer) -> (Handle<Image>, Handle<Image>) {
    let load = |path: &'static str| -> Handle<Image> {
        asset_server
            .load_builder()
            .with_settings(|settings: &mut crate::assets::ddj::DdjSettings| {
                settings.non_color = true
            })
            .load(path)
    };
    (load(SHINE_SPHEREMAP_PATH), load(ENV_SPHEREMAP_PATH))
}

/// The render materials a `.bmt` material builds. A trait because the
/// material type lives in `sro_formats`, without Bevy.
pub trait SroMaterialExt {
    /// The always-on rim variant for character-class meshes: the default
    /// (Masked) material plus the config ambient rim. `env_cutout` is
    /// `SroResource::env_cutout`: with an EnvMap entry the base is the one of
    /// [`Self::to_unsheened_material`].
    fn to_rim_material(
        &self,
        texture: Handle<Image>,
        settings: RimSettings,
        env_cutout: Option<bool>,
    ) -> SroRimMaterial;

    /// What a sheen resource draws with when metallic sheen is off: the same
    /// opaque base the sheen variant extends, without the extension. Its
    /// texture alpha is a sheen mask, not transparency, so it must not be the
    /// default Masked material, which would punch it out. `cutout` keeps the
    /// original's exact-zero alpha test, as in [`Self::to_sheen_material`].
    fn to_unsheened_material(&self, texture: Handle<Image>, cutout: bool) -> StandardMaterial;

    /// The sheen variant, for resources whose texture alpha is a sheen mask
    /// instead of transparency (see `SroResource::alpha_is_sheen`): an extended
    /// material whose fragment shader turns that alpha into per-texel metallic
    /// (sheen.rs). `probes` is [`sheen_probe_textures`]: the enhancement
    /// highlight map (sampled only once a shine tint is set) and the base
    /// chrome probe (always sampled).
    ///
    /// `cutout` adds the original's alpha test (GREATEREQUAL ref 1), for
    /// resources whose EnvMap mod flags exact-zero alpha as cutout (e.g. glaive
    /// blade shapes punched out of the atlas). Its base must be Mask, not
    /// Opaque: cameras run a depth prepass and the extension only replaces the
    /// main-pass fragment, so an Opaque base writes prepass/shadow depth for
    /// the very texels the main pass discards — geometry behind can't render
    /// there and the cutouts turn into opaque black holes (deg-7/8 CH shields).
    /// Mask makes the stock prepass/shadow shaders discard the same texels,
    /// while the main pass still receives the raw sampled alpha as the sheen
    /// mask (pbr_input_from_standard_material applies no alpha_discard).
    fn to_sheen_material(
        &self,
        texture: Handle<Image>,
        settings: SheenSettings,
        cutout: bool,
        probes: (Handle<Image>, Handle<Image>),
    ) -> SroSheenMaterial;

    /// The loader's default variant, with the cut-out edge dithered across the
    /// MSAA samples when [`CutoutAlphaToCoverage`] is on.
    ///
    /// Only a material that *is* a cut-out changes: the cutoff stays this
    /// type's own ([`Self::to_standard_material`]), and an opaque material
    /// stays opaque — alpha-to-coverage on a material whose alpha means
    /// nothing would punch holes by whatever the texture happens to carry.
    /// That is also why the sheen variants keep their `Mask`: there the alpha
    /// channel is a *sheen mask*, not transparency (`SroResource::alpha_is_sheen`),
    /// so coverage would read shine as see-through metal.
    fn to_masked_material(
        &self,
        texture: Handle<Image>,
        alpha_to_coverage: bool,
    ) -> StandardMaterial;

    /// Builds one rendering variant of this material; the .bmt loader adds
    /// the Masked one as a labeled sub-asset, the rim/sheen variants wrap
    /// these on demand, and resources pick per their alpha semantics.
    fn to_standard_material(
        &self,
        texture: Option<Handle<Image>>,
        variant: MaterialVariant,
    ) -> StandardMaterial;
}

impl SroMaterialExt for SroMaterial {
    fn to_rim_material(
        &self,
        texture: Handle<Image>,
        settings: RimSettings,
        env_cutout: Option<bool>,
    ) -> SroRimMaterial {
        ExtendedMaterial {
            base: match env_cutout {
                Some(cutout) => self.to_unsheened_material(texture, cutout),
                None => self.to_standard_material(Some(texture), MaterialVariant::Masked),
            },
            extension: RimExtension { settings },
        }
    }

    fn to_unsheened_material(&self, texture: Handle<Image>, cutout: bool) -> StandardMaterial {
        let mut base = self.to_standard_material(Some(texture), MaterialVariant::Opaque);
        if cutout {
            base.alpha_mode = AlphaMode::Mask(SHEEN_ALPHA_CUTOUT);
        }
        base
    }

    fn to_sheen_material(
        &self,
        texture: Handle<Image>,
        settings: SheenSettings,
        cutout: bool,
        (shine_texture, env_texture): (Handle<Image>, Handle<Image>),
    ) -> SroSheenMaterial {
        let mut base = self.to_standard_material(Some(texture), MaterialVariant::Opaque);
        let settings = if cutout {
            base.alpha_mode = AlphaMode::Mask(SHEEN_ALPHA_CUTOUT);
            SheenSettings {
                alpha_cutout: SHEEN_ALPHA_CUTOUT,
                ..settings
            }
        } else {
            settings
        };
        ExtendedMaterial {
            base,
            extension: SheenExtension {
                settings,
                shine_texture,
                env_texture,
            },
        }
    }

    fn to_masked_material(
        &self,
        texture: Handle<Image>,
        alpha_to_coverage: bool,
    ) -> StandardMaterial {
        let mut material = self.to_standard_material(Some(texture), MaterialVariant::Masked);
        if let AlphaMode::Mask(cutoff) = material.alpha_mode {
            material.alpha_mode = cutout_alpha_mode(cutoff, alpha_to_coverage);
        }
        material
    }

    fn to_standard_material(
        &self,
        texture: Option<Handle<Image>>,
        variant: MaterialVariant,
    ) -> StandardMaterial {
        match texture {
            Some(texture) => {
                let mut material = StandardMaterial::from(texture);
                material.lightmap_exposure = full_light();
                material.alpha_mode =
                    if self.has_alpha_channel() && variant == MaterialVariant::Masked {
                        // the original engine's alpha test uses ref 0x80 with
                        // D3DCMP_GREATEREQUAL (seen in leaf Material ModData)
                        AlphaMode::Mask(CUTOUT_ALPHA_CUTOFF)
                    } else {
                        AlphaMode::Opaque
                    };
                // material.unlit = true;
                // The original engine renders non-EnvMap, non-flag-0x4
                // materials purely diffuse (fixed-function, no specular);
                // only the sheen variant's masked texels turn specular
                // (sro_sheen.wesl mixes toward its own reflectance by the
                // mask). Any base reflectance makes skin/cloth catch
                // env-map highlights.
                material.reflectance = 0.0;
                material.metallic = 0.0;
                material.perceptual_roughness = 0.8;
                if self.is_specular_emphasis() && self.power > 0.0 {
                    // Flag 0x4 is the original's per-draw
                    // D3DRS_SPECULARENABLE (see is_specular_emphasis): the
                    // BMT specular color and Phong power fill a
                    // D3DMATERIAL9 and the sun produces a classic
                    // fixed-function highlight. Only 19 hero-prop materials
                    // opt in; the power=0 outlier (one flower) is excluded
                    // since a zero exponent is degenerate in both models.
                    // Sheen variants wrap this base, so on EnvMap resources
                    // these values still govern the mask~0 texels.
                    material.specular_tint = color(self.specular);
                    material.reflectance = SPECULAR_EMPHASIS_REFLECTANCE;
                    material.perceptual_roughness = phong_power_to_perceptual_roughness(self.power);
                }
                if self.is_emissive() {
                    // self-illuminated panes/lamps (window lights, jewels)
                    // glow in their own texture colors; always on until a
                    // day/night cycle exists to drive it. The factor keeps
                    // the glow visible under daylight tonemapping.
                    glow(&mut material, EMISSIVE_BOOST);
                }
                if self.is_two_sided() {
                    // Bit1 (0x1) meshes are single-sided quads (talismans, hair,
                    // foliage, flags). double_sided flips the normal on back
                    // faces so both sides light correctly instead of showing a
                    // dark unlit back.
                    material.double_sided = true;
                    material.cull_mode = None;
                } else {
                    material.cull_mode = Some(Face::Back);
                }
                material
            }
            None => StandardMaterial {
                lightmap_exposure: full_light(),
                ..color(self.ambient).into()
            },
        }
    }
}

/// Lets `material` give off light in the colours of its own texture. The same grey
/// on every pixel would lie over the dark ones like a veil.
pub fn glow(material: &mut StandardMaterial, strength: f32) {
    material.emissive_texture = material.base_color_texture.clone();
    material.emissive += LinearRgba::WHITE * strength;
}

/// The strength of a light in which a surface shows the very colour of its
/// texture: what the camera's exposure takes away. The original has no
/// exposure, its lights go up to there.
pub fn full_light() -> f32 {
    1.0 / Exposure::default().exposure()
}

/// A `.bmt` colour as Bevy's: the file's RGBA, read as sRGB.
fn color([r, g, b, a]: [f32; 4]) -> Color {
    Color::srgba(r, g, b, a)
}

/// Canonical label of a material's default variant within its .bmt. SRO
/// material names are case-insensitive: a mesh (`.bms`) may reference `Gyo`
/// while the `.bmt` stores it as `gyo` (or `waterghost` vs `WaterGhost`). Bevy's
/// labeled-asset lookup is case-*sensitive*, so both the producing side (the
/// loader below) and the requesting side (mesh assembly in `commands`) route the
/// name through this to lowercase it, making the labels match either way.
pub fn material_label(material_name: &str) -> String {
    material_name.to_ascii_lowercase()
}

/// Key of a material's always-on-rim variant (the Masked base plus the config
/// ambient rim; only used when [`BmtMaterialDefaults::rim`] is `Some`). Not a
/// labeled sub-asset: the variant is built on demand (`SroMaterialVariants`).
pub fn rim_material_label(material_name: &str) -> String {
    format!("{}.rim", material_label(material_name))
}

/// Key of a material's metallic-sheen variant (built on demand, like the rim).
pub fn sheen_material_label(material_name: &str) -> String {
    format!("{}.sheen", material_label(material_name))
}

/// Key of the sheen variant that also cuts out exact-zero alpha texels
/// (for resources with the EnvMap alpha-test flag,
/// [`SroResource::sheen_alpha_test`](crate::assets::bsr::resource::SroResource::sheen_alpha_test)).
pub fn sheen_cutout_material_label(material_name: &str) -> String {
    format!("{}.sheen_cutout", material_label(material_name))
}

/// Emissive intensity of self-illuminated (flag 0x8) materials; visual
/// calibration constant (bevy's emissive is tonemapped scene-linear, so
/// plain 1.0 washes out next to daylight).
const EMISSIVE_BOOST: f32 = 2.0;

/// Reflectance of flag-0x4 (sun specular) materials; visual calibration
/// constant (0.5 = the 4% dielectric F0 PBR default, matching SheenSettings).
const SPECULAR_EMPHASIS_REFLECTANCE: f32 = 0.5;

/// D3D fixed-function Phong exponent -> perceptual roughness via the Phong ->
/// Beckmann width conversion alpha = sqrt(2 / (power + 2)). The census range
/// (power 7..170) maps to ~0.47..0.11. The 0.1 floor stays above bevy's
/// internal roughness minimum and avoids needle-thin aliasing highlights; the
/// 0.8 ceiling equals the pure-diffuse default.
fn phong_power_to_perceptual_roughness(power: f32) -> f32 {
    (2.0 / (power + 2.0)).sqrt().clamp(0.1, 0.8)
}

/// Which [`StandardMaterial`] base of a material to build. The sheen variant
/// ([`SroMaterialExt::to_sheen_material`]) is an [`SroSheenMaterial`]
/// (extended material) wrapping the Opaque base, whose fragment shader
/// turns the texture alpha into per-texel metallic — see `sheen.rs`.
#[derive(Clone, Copy, PartialEq)]
pub enum MaterialVariant {
    /// Default: texture alpha is transparency (alpha test).
    Masked,
    /// Texture alpha is data (env/sheen mask), render fully opaque
    /// (see `SroResource::alpha_is_sheen`).
    Opaque,
}
#[cfg(test)]
mod tests {
    use super::*;
    use bevy::utils::default;

    fn set_with(name: &str) -> JMXVBMT {
        JMXVBMT {
            materials: vec![SroMaterial {
                name: name.to_string(),
                ..default()
            }],
            diffuse_textures: HashMap::from([(material_label(name), Handle::default())]),
            labeled_materials: HashMap::new(),
        }
    }

    /// Meshes may spell a material differently from its set (`Gyo` vs `gyo`),
    /// and the on-demand variants must resolve it the way labels always have.
    #[test]
    fn material_lookup_is_case_insensitive() {
        let set = set_with("WaterGhost");
        assert!(set.material_with_texture("waterghost").is_some());
        assert!(set.material_with_texture("WATERGHOST").is_some());
        assert!(set.material_with_texture("other").is_none());
    }

    /// A material the loader skipped (no diffuse map) has no texture entry and
    /// so no variant — like the labeled sub-assets it never got.
    #[test]
    fn material_without_texture_has_no_variant() {
        let mut set = set_with("gyo");
        set.diffuse_textures.clear();
        assert!(set.material_with_texture("gyo").is_none());
    }

    /// A building that spawns after its set has loaded must find its material
    /// in place: one that comes frames later stays without the light of the
    /// day and the snow, which `environment::daylight` gives a part only in
    /// the frame it appears.
    #[test]
    fn a_set_keeps_its_materials_alive() {
        use bevy::asset::io::memory::{Dir, MemoryAssetReader};
        use bevy::asset::io::AssetSourceBuilder;
        use bevy::asset::AssetPath;
        use bevy::prelude::{App, AssetApp, Assets};

        // one material record, as `sro_formats::bmt` reads it
        let string = |s: &str| [&(s.len() as u32).to_le_bytes()[..], s.as_bytes()].concat();
        let mut bmt = b"JMXVBMT 0102".to_vec();
        bmt.extend_from_slice(&1u32.to_le_bytes());
        bmt.extend_from_slice(&string("Wall"));
        bmt.extend_from_slice(&[0; 4 * 16 + 4 + 4]); // colours, power, flag
        bmt.extend_from_slice(&string("wall.ddj"));
        bmt.extend_from_slice(&[0; 4 + 3]);
        let dir = Dir::default();
        dir.insert_asset(std::path::Path::new("mtrl/x.bmt"), bmt);

        let mut app = App::new();
        app.register_asset_source(
            "data",
            AssetSourceBuilder::new(move || Box::new(MemoryAssetReader { root: dir.clone() })),
        )
        .add_plugins((
            bevy::app::TaskPoolPlugin::default(),
            bevy::asset::AssetPlugin::default(),
        ))
        .init_asset::<Image>()
        .init_asset::<StandardMaterial>()
        .init_asset::<JMXVBMT>()
        .init_asset_loader::<BmtLoader>();
        let set = app
            .world()
            .resource::<AssetServer>()
            .load::<JMXVBMT>("data://mtrl/x.bmt");
        for _ in 0..400 {
            app.update();
            if app.world().resource::<Assets<JMXVBMT>>().contains(&set) {
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
        assert!(app.world().resource::<Assets<JMXVBMT>>().contains(&set));
        // Bevy drops what nobody holds in the frames after the load
        app.update();
        app.update();

        // what the spawn path asks for (`commands::material_asset_path`)
        let path = AssetPath::from("data://mtrl/x.bmt").with_label(material_label("Wall"));
        let wall = app
            .world()
            .resource::<AssetServer>()
            .load::<StandardMaterial>(path);
        let materials = app.world().resource::<Assets<StandardMaterial>>();
        assert!(materials.contains(&wall), "the set had to be loaded again");
    }

    /// A cut-out texture's alpha is its silhouette, so it may dither; an opaque
    /// material's alpha means nothing, so it must not start punching holes.
    /// The cutoff travels with the mode — proof the switch does not quietly
    /// re-author the original's alpha test (ref 0x80 = 0.5).
    #[test]
    fn only_a_cutout_follows_the_alpha_to_coverage_switch() {
        let cutout = SroMaterial {
            flag: 0x200,
            ..default()
        };
        let plain = SroMaterial::default();

        assert_eq!(
            cutout
                .to_masked_material(Handle::default(), false)
                .alpha_mode,
            AlphaMode::Mask(0.5),
            "off is the original's hard test"
        );
        assert_eq!(
            cutout
                .to_masked_material(Handle::default(), true)
                .alpha_mode,
            AlphaMode::AlphaToCoverage
        );
        for on in [false, true] {
            assert_eq!(
                plain.to_masked_material(Handle::default(), on).alpha_mode,
                AlphaMode::Opaque,
                "a material without an alpha channel stays opaque"
            );
        }
        assert_eq!(cutout_alpha_mode(0.25, false), AlphaMode::Mask(0.25));
    }

    /// The live switch moves a cut-out and nothing else: the sheen cut-out
    /// (`Mask(1/255)`, a sheen mask rather than transparency) and a plain
    /// blended material keep their modes, and flipping back restores the
    /// original's own threshold — the number `AlphaToCoverage` does not carry.
    #[test]
    fn the_live_retarget_moves_cutouts_and_leaves_every_other_threshold() {
        let mut materials = bevy::asset::Assets::<StandardMaterial>::default();
        let cutout = materials.add(StandardMaterial {
            alpha_mode: AlphaMode::Mask(CUTOUT_ALPHA_CUTOFF),
            ..default()
        });
        let sheen = materials.add(StandardMaterial {
            alpha_mode: AlphaMode::Mask(SHEEN_ALPHA_CUTOUT),
            ..default()
        });
        let blended = materials.add(StandardMaterial {
            alpha_mode: AlphaMode::Blend,
            ..default()
        });

        assert_eq!(retarget_cutout_materials(&mut materials, true), 1);
        assert_eq!(
            materials.get(&cutout).unwrap().alpha_mode,
            AlphaMode::AlphaToCoverage
        );
        assert_eq!(
            materials.get(&sheen).unwrap().alpha_mode,
            AlphaMode::Mask(SHEEN_ALPHA_CUTOUT)
        );
        assert_eq!(
            materials.get(&blended).unwrap().alpha_mode,
            AlphaMode::Blend
        );

        // idempotent: a second run has nothing left to move
        assert_eq!(retarget_cutout_materials(&mut materials, true), 0);

        assert_eq!(retarget_cutout_materials(&mut materials, false), 1);
        assert_eq!(
            materials.get(&cutout).unwrap().alpha_mode,
            AlphaMode::Mask(CUTOUT_ALPHA_CUTOFF)
        );
    }

    /// The switch must not reach the sheen variants: there the alpha channel is
    /// a sheen mask (`SHEEN_ALPHA_CUTOUT` tests for exact zero), so coverage
    /// would read a dull shine as see-through metal.
    #[test]
    fn the_sheen_cutout_keeps_its_hard_test_while_the_switch_is_on() {
        let flag = CutoutAlphaToCoverage::default();
        flag.set(true);
        assert!(flag.enabled());

        let material = SroMaterial::default();
        let sheen = material.to_sheen_material(
            Handle::default(),
            SheenSettings::default(),
            true,
            (Handle::default(), Handle::default()),
        );
        assert_eq!(sheen.base.alpha_mode, AlphaMode::Mask(SHEEN_ALPHA_CUTOUT));
        assert_eq!(
            material
                .to_unsheened_material(Handle::default(), true)
                .alpha_mode,
            AlphaMode::Mask(SHEEN_ALPHA_CUTOUT)
        );
    }

    #[test]
    fn an_envmap_entry_ends_the_alpha_test_of_a_rimmed_part() {
        let material = SroMaterial {
            flag: 0x200,
            ..default()
        };
        let mode = |env_cutout| {
            let settings = RimSettings::default();
            let rimmed = material.to_rim_material(Handle::default(), settings, env_cutout);
            rimmed.base.alpha_mode
        };
        assert_eq!(mode(None), AlphaMode::Mask(CUTOUT_ALPHA_CUTOFF));
        assert_eq!(mode(Some(false)), AlphaMode::Opaque);
        assert_eq!(mode(Some(true)), AlphaMode::Mask(SHEEN_ALPHA_CUTOUT));
    }

    #[test]
    fn sheen_cutout_masks_exact_zero_alpha_and_plain_sheen_does_not() {
        let material = SroMaterial::default();
        let probes = || (Handle::default(), Handle::default());
        let settings = SheenSettings::default();

        let cutout = material.to_sheen_material(Handle::default(), settings, true, probes());
        assert_eq!(cutout.base.alpha_mode, AlphaMode::Mask(SHEEN_ALPHA_CUTOUT));
        assert_eq!(cutout.extension.settings.alpha_cutout, SHEEN_ALPHA_CUTOUT);

        let plain = material.to_sheen_material(Handle::default(), settings, false, probes());
        assert_eq!(plain.base.alpha_mode, AlphaMode::Opaque);
        assert_eq!(plain.extension.settings.alpha_cutout, settings.alpha_cutout);
    }
}
