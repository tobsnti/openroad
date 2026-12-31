//! The light on the equipment while it is fused, and the one that tells how that ended.
//!
//! Idea: the pages of the original have a control that is empty at rest around the slot
//! of the equipment, `GDR_AB_*_PROCESS_DECO`. As long as a fuse is out it runs through
//! the sixteen pictures of one sheet, again and again and with a sound each time; the
//! answer runs through another sheet once. The sheets of the work and of a success are
//! light on black, which is added to what is behind it, and that of a failure is a
//! shadow, which covers it `[F OpenVSRO, e404152d5]`. Bevy's `ImageNode` can only
//! cover, hence the material. The sheets are controls of our `or_alchemy.txt`.

use std::sync::LazyLock;
use std::time::Duration;

use bevy::prelude::*;
use bevy::render::render_resource::{AsBindGroup, BlendState, RenderPipelineDescriptor};
use bevy::shader::ShaderRef;

use packets::agent::alchemy::{
    Alchemy7155Response, Alchemy7155Step, AlchemyDismantleResponse, AlchemyOutcome,
    AlchemyReinforceResponse, AlchemyStoneResponse, ALCHEMY_ERROR_STONE_FAILED,
};

use crate::assets::textdata::effectsound::SoundAddress;
use crate::plugins::audio_events;
use crate::plugins::hud::alchemy::model::AlchemyState;
use crate::plugins::hud::flipbook::Sheet;
use crate::plugins::settings::options::GameOptions;
use crate::plugins::textdata::Tables;

/// `assets/ui/layout/or_alchemy.txt`, built into the program.
const SHEETS: &[u8] = include_bytes!("../../../../../assets/ui/layout/or_alchemy.txt");

/// The sheet of each light, in the order of [`Light::ALL`].
static LIGHTS: LazyLock<[Sheet; Light::ALL.len()]> = LazyLock::new(|| {
    Light::ALL.map(|light| {
        Sheet::of_file("or_alchemy.txt", SHEETS, light.name())
            .unwrap_or_else(|| panic!("or_alchemy.txt has no sheet {}", light.name()))
    })
});

#[derive(Clone, Copy, Debug, PartialEq)]
enum Light {
    /// A fuse is out.
    Working,
    Fused,
    Failed,
    /// The fuse failed and took the equipment with it.
    Broken,
}

impl Light {
    const ALL: [Self; 4] = [Self::Working, Self::Fused, Self::Failed, Self::Broken];

    /// The light of a fuse that ran. One that was refused or cancelled has none.
    fn of(answer: &AlchemyReinforceResponse) -> Option<Self> {
        match (answer.outcome, answer.error_code) {
            (Some((AlchemyOutcome::Success, _)), _) => Some(Self::Fused),
            (Some((AlchemyOutcome::Breakdown, _)), _) => Some(Self::Broken),
            (Some(_), _) | (None, Some(ALCHEMY_ERROR_STONE_FAILED)) => Some(Self::Failed),
            _ => None,
        }
    }

    /// Its control in `or_alchemy.txt`. The archive has one sheet of a failure, so a broken
    /// equipment shows it too; only the sound tells the two apart.
    fn name(self) -> &'static str {
        match self {
            Self::Working => "ORW_ALCHEMY_WORKING",
            Self::Fused => "ORW_ALCHEMY_FUSED",
            Self::Failed | Self::Broken => "ORW_ALCHEMY_FAILED",
        }
    }

    fn sheet(self) -> &'static Sheet {
        &LIGHTS[self as usize]
    }

    /// The sheet of a failure is a shadow over the slot, the others are light added to it.
    fn covers(self) -> bool {
        matches!(self, Self::Failed | Self::Broken)
    }

    /// The rows of `effectsound.txt`: a failure that only costs the elixir is
    /// `SND_ELIXIR_FAILURE`, one that destroys the equipment `SND_ELIXIR_DESTROY`.
    fn sound(self) -> SoundAddress {
        let handle = match self {
            Self::Working => "SND_ELIXIR_USE",
            Self::Fused => "SND_ELIXIR_SUCCESS",
            Self::Failed => "SND_ELIXIR_FAILURE",
            Self::Broken => "SND_ELIXIR_DESTROY",
        };
        SoundAddress::new("UI", handle)
    }
}

/// A light and when it was lit, by the clock of the app.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Lit {
    light: Light,
    since: Duration,
}

/// The light that is lit. It is not part of the window, which is built anew with every
/// change of what lies on it.
#[derive(Resource, Default)]
pub struct AlchemyGlow(Option<Lit>);

/// What is lit after `lit`, when a fuse is out or an `answer` with the light it has has come.
fn next(
    lit: Option<Lit>,
    fusing: bool,
    answer: Option<Option<Light>>,
    now: Duration,
) -> Option<Lit> {
    let new = |light| Lit { light, since: now };
    let running = lit.filter(|lit| now < lit.since + lit.light.sheet().book.run());
    match answer {
        Some(light) => light.map(new),
        None if fusing => running.or_else(|| Some(new(Light::Working))),
        None => running.filter(|lit| lit.light != Light::Working),
    }
}

/// Lights the next light, with its sound.
#[allow(clippy::too_many_arguments)]
pub fn light_the_fuse(
    mut elixirs: MessageReader<AlchemyReinforceResponse>,
    mut stones: MessageReader<AlchemyStoneResponse>,
    mut taken_apart: MessageReader<AlchemyDismantleResponse>,
    mut made: MessageReader<Alchemy7155Response>,
    state: Res<AlchemyState>,
    time: Res<Time>,
    tables: Res<Tables>,
    options: Res<GameOptions>,
    asset_server: Res<AssetServer>,
    mut glow: ResMut<AlchemyGlow>,
    mut commands: Commands,
) {
    let fused = elixirs.read().chain(stones.read().map(|ack| &ack.0)).last();
    let apart = taken_apart.read().last().map(|answer| answer.is_success());
    let made = made.read().last().map(|answer| {
        matches!(
            answer,
            Alchemy7155Response::Accepted(Alchemy7155Step::Ran { .. })
        )
    });
    let at_once = apart.or(made).map(|done| done.then_some(Light::Fused));
    let answer = at_once.or_else(|| fused.map(Light::of));
    let lit = next(glow.0, state.pending, answer, time.elapsed());
    if lit == glow.0 {
        return;
    }
    glow.0 = lit;
    if let Some(lit) = lit {
        audio_events::play(
            &mut commands,
            &asset_server,
            &tables.effect_sounds,
            &options.audio,
            &lit.light.sound(),
        );
    }
}

/// One picture of a sheet.
#[derive(Asset, TypePath, AsBindGroup, Clone)]
pub struct GlowMaterial {
    /// Its corners on the sheet in pixels, `min` and `max`.
    #[uniform(0)]
    picture: Vec4,
    /// 1 covers what is behind the picture as far as this is opaque, 0 is added to it.
    #[uniform(0)]
    cover: f32,
    #[texture(1)]
    #[sampler(2)]
    sheet: Handle<Image>,
}

impl UiMaterial for GlowMaterial {
    fn fragment_shader() -> ShaderRef {
        "shaders/alchemy_glow.wesl".into()
    }

    fn specialize(descriptor: &mut RenderPipelineDescriptor, _: UiMaterialKey<Self>) {
        let targets = descriptor
            .fragment
            .iter_mut()
            .flat_map(|it| &mut it.targets);
        for target in targets.flatten() {
            target.blend = Some(BlendState::PREMULTIPLIED_ALPHA_BLENDING);
        }
    }
}

/// Where a window shows the light. It holds the sheet of each, for none is to be loaded
/// only when it is lit.
#[derive(Component)]
pub struct GlowPlace([Handle<Image>; Light::ALL.len()]);

/// The place of the light in a new window, dark for now.
pub fn place(asset_server: &AssetServer, materials: &mut Assets<GlowMaterial>) -> impl Bundle {
    let sheets = Light::ALL.map(|light| asset_server.load::<Image>(light.sheet().art.as_str()));
    let material = GlowMaterial {
        picture: Vec4::ZERO,
        cover: 0.0,
        sheet: sheets[0].clone(),
    };
    (
        GlowPlace(sheets),
        MaterialNode(materials.add(material)),
        Visibility::Hidden,
        Pickable::IGNORE,
    )
}

/// Shows the picture of the light that is due.
pub fn draw_glow(
    glow: Res<AlchemyGlow>,
    time: Res<Time>,
    mut materials: ResMut<Assets<GlowMaterial>>,
    mut places: Query<(&GlowPlace, &MaterialNode<GlowMaterial>, &mut Visibility)>,
) {
    for (GlowPlace(sheets), material, mut visibility) in &mut places {
        let Some(Lit { light, since }) = glow.0 else {
            visibility.set_if_neq(Visibility::Hidden);
            continue;
        };
        visibility.set_if_neq(Visibility::Inherited);
        if let Some(mut material) = materials.get_mut(&material.0) {
            let elapsed = (time.elapsed() - since).as_secs_f32();
            let picture = light.sheet().book.rect_at(elapsed);
            material.picture = picture.min.extend(picture.max.x).extend(picture.max.y);
            material.cover = f32::from(u8::from(light.covers()));
            material.sheet = sheets[light as usize].clone();
        }
    }
}

#[cfg(test)]
mod test {
    use super::*;

    fn lit(light: Light, ms: u64) -> Option<Lit> {
        let since = Duration::from_millis(ms);
        Some(Lit { light, since })
    }

    /// The light works as long as the fuse is out, and is lit anew for each run, which
    /// is when it is heard. The one of the answer runs once.
    #[test]
    fn the_light_goes_by_the_fuse() {
        let at = |lit, fusing, ms| next(lit, fusing, None, Duration::from_millis(ms));
        let run = |light: Light| light.sheet().book.run().as_millis() as u64;
        let working = at(None, true, 100);
        assert_eq!(working, lit(Light::Working, 100));
        let end = 100 + run(Light::Working);
        assert_eq!(at(working, true, end - 1), working);
        assert_eq!(at(working, true, end), lit(Light::Working, end));
        assert_eq!(at(working, false, 200), None, "cancelled");

        let fused = lit(Light::Fused, 300);
        let end = 300 + run(Light::Fused);
        assert_eq!(at(fused, false, end - 1), fused);
        assert_eq!(at(fused, false, end), None);
        // Of several stacks of material the next is at work by then.
        assert_eq!(at(fused, true, end - 1), fused);
        assert_eq!(at(fused, true, end), lit(Light::Working, end));
    }

    /// Whatever ran shows how it ended, also a stone that did not take, which the
    /// server tells with an error. What was refused or cancelled did not run.
    #[test]
    fn the_answer_shows_how_the_fuse_ended() {
        let answered = |answer: AlchemyReinforceResponse| {
            let now = Duration::from_millis(300);
            next(
                lit(Light::Working, 100),
                true,
                Some(Light::of(&answer)),
                now,
            )
        };
        let ran = |outcome| AlchemyReinforceResponse {
            outcome: Some((outcome, 13)),
            ..AlchemyReinforceResponse::cancelled()
        };
        let (fused, failed) = (lit(Light::Fused, 300), lit(Light::Failed, 300));
        assert_eq!(answered(ran(AlchemyOutcome::Success)), fused);
        assert_eq!(answered(ran(AlchemyOutcome::Failure)), failed);
        assert_eq!(
            answered(ran(AlchemyOutcome::Breakdown)),
            lit(Light::Broken, 300)
        );
        let refused = |code| answered(AlchemyReinforceResponse::refused(code));
        assert_eq!(refused(ALCHEMY_ERROR_STONE_FAILED), failed);
        assert_eq!(refused(0x5421), None);
        assert_eq!(answered(AlchemyReinforceResponse::cancelled()), None);
    }

    /// Each light sounds with its own row, a broken equipment with the second failure
    /// row: the four rows as the player's table has them
    /// (`server_dep/silkroad/textdata/effectsound.txt:72-75`).
    #[test]
    fn a_broken_equipment_sounds_with_its_own_row() {
        use crate::assets::textdata::effectsound::EffectSoundTable;

        let table = EffectSoundTable::parse(concat!(
            "\tUI\tSND_ELIXIR_USE\t-\t-\t-\t-\t0\tui\\\tElixir_Use.wav\t50\tuse\t\r\n",
            "\tUI\tSND_ELIXIR_SUCCESS\t-\t-\t-\t-\t0\tui\\\tElixir_Suc.wav\t100\tsuccess\t\r\n",
            "\tUI\tSND_ELIXIR_FAILURE\t-\t-\t-\t-\t0\tui\\\tElixir_Fail.wav\t100\tfailure#1\t\r\n",
            "\tUI\tSND_ELIXIR_DESTROY\t-\t-\t-\t-\t0\tui\\\tElixir_Des.wav\t100\tfailure#2\t\r\n",
        ))
        .unwrap();
        let file = |light: Light| match table.sounds(&light.sound()) {
            [row] => row.path.as_str(),
            rows => panic!("{light:?}: {} rows", rows.len()),
        };
        assert_eq!(file(Light::Failed), "prim/snd/ui/elixir_fail.wav");
        assert_eq!(file(Light::Broken), "prim/snd/ui/elixir_des.wav");
        assert_eq!(Light::Broken.sheet(), Light::Failed.sheet());
        assert!(Light::Broken.covers());
    }
}
