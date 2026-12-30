//! What a scene shows on the screen: black bars, texts, pictures and colours. And what it lets
//! one hear [F OpenVSRO, e404152d5: CGScript, SScriptLetterbox, sSLightingTime].

use bevy::prelude::*;
use bevy::ui::UiTargetCamera;
use sro_formats::scene_script::{Fade, Spot, Step};
use sro_textdata::media_path;

use super::{file_path, Cue, OfScene, Playing, Tell};
use crate::assets::resinfo::interface_text::font_index_px;
use crate::assets::FontAssets;
use crate::plugins::audio_events::{spawn_sound, Channel, Sound};
use crate::plugins::hud::chat::net::npc_speech;
use crate::plugins::hud::hide_all::Stays;
use crate::plugins::hud::layer;
use crate::plugins::settings::options::GameOptions;
use crate::plugins::textdata::Tables;

/// The font of the texts. The scenes name it, always this one.
const FONT: usize = 4;

pub(super) fn plugin(app: &mut App) {
    let systems = (show, glide, fade).chain().after(Tell);
    app.add_systems(Update, systems.run_if(resource_exists::<Playing>));
}

/// The whole screen, with everything of the scene on it. What is below cannot be clicked.
#[derive(Component)]
struct Screen;

/// One of the two bars: how high it was and will be, and in how many seconds.
#[derive(Component, Clone, Copy)]
struct Bar {
    from: f32,
    to: f32,
    seconds: f32,
    age: f32,
}

/// A text, by its name in the scene.
#[derive(Component)]
struct Caption(String);

/// A picture or a colour that comes and goes, and how much of it covers at most.
#[derive(Component)]
struct Fading {
    fade: Fade,
    opacity: f32,
    age: f32,
}

fn show(
    mut cues: MessageReader<Cue>,
    (screens, cameras): (
        Query<Entity, With<Screen>>,
        Query<Entity, With<Camera2d>>,
    ),
    (bars, captions): (Query<Entity, With<Bar>>, Query<(Entity, &Caption)>),
    (tables, fonts): (Res<Tables>, Res<FontAssets>),
    (options, asset_server): (Res<GameOptions>, Res<AssetServer>),
    mut commands: Commands,
) {
    let mut on = screens.iter().next();
    let all_over = Node {
        position_type: PositionType::Absolute,
        width: percent(100),
        height: percent(100),
        ..default()
    };
    for Cue(step) in cues.read() {
        if let Step::Start { .. } = step {
            let screen = (Name::from("Scene"), Screen, OfScene, Stays, layer::SPLAT);
            let mut screen = commands.spawn((screen, all_over.clone()));
            if let Some(camera) = cameras.iter().next() {
                screen.insert(UiTargetCamera(camera));
            }
            on = Some(screen.id());
        }
        let Some(screen) = on else {
            continue;
        };
        match step {
            &Step::Bars {
                come,
                seconds,
                height,
            } => {
                for bar in &bars {
                    commands.entity(bar).despawn();
                }
                let (from, to) = if come { (0.0, height) } else { (height, 0.0) };
                let bar = Bar {
                    from,
                    to,
                    seconds,
                    age: 0.0,
                };
                for (top, bottom) in [(px(0), auto()), (auto(), px(0))] {
                    let edge = Node {
                        position_type: PositionType::Absolute,
                        top,
                        bottom,
                        width: percent(100),
                        ..default()
                    };
                    let black = BackgroundColor(Color::BLACK);
                    commands.spawn((bar, Stays, edge, black, ChildOf(screen)));
                }
            }
            Step::Caption {
                name,
                spot,
                colour: [red, green, blue],
                text,
            } => {
                commands.spawn((
                    Caption(name.clone()),
                    Stays,
                    placed(spot),
                    Text::new(npc_speech(text, &tables)),
                    TextFont {
                        font: fonts.nine.clone().into(),
                        font_size: FontSize::Px(font_index_px(FONT)),
                        ..default()
                    },
                    TextColor(Color::srgb_u8(*red, *green, *blue)),
                    ChildOf(screen),
                ));
            }
            Step::CaptionGone(name) => {
                for (caption, _) in captions.iter().filter(|(_, caption)| caption.0 == *name) {
                    commands.entity(caption).despawn();
                }
            }
            Step::Picture { size, fade, image } => {
                let shape = size.x / size.y;
                commands.spawn((
                    Fading::new(*fade, 1.0),
                    Stays,
                    Node {
                        position_type: PositionType::Absolute,
                        left: percent(50),
                        margin: UiRect::left(vh(-50.0 * shape)),
                        width: vh(100.0 * shape),
                        height: percent(100),
                        ..default()
                    },
                    ImageNode {
                        image: asset_server.load(media_path(image)),
                        image_mode: NodeImageMode::Stretch,
                        color: Color::WHITE.with_alpha(0.0),
                        ..default()
                    },
                    // below the texts and the bars
                    ZIndex(-1),
                    ChildOf(screen),
                ));
            }
            Step::Flash {
                colour: [red, green, blue],
                opacity,
                fade,
            } => {
                let colour = Color::srgb_u8(*red, *green, *blue).with_alpha(0.0);
                commands.spawn((
                    Fading::new(*fade, *opacity),
                    Stays,
                    all_over.clone(),
                    ImageNode::solid_color(colour),
                    ZIndex(1),
                    ChildOf(screen),
                ));
            }
            Step::Sound(file) => {
                let sound = asset_server.load(format!("data://{}", file_path(file)));
                let sound = Sound::new(sound, Channel::Effect);
                spawn_sound(&mut commands, &options.audio, sound);
            }
            _ => {}
        }
    }
}

fn placed(spot: &Spot) -> Node {
    let off = spot.off - spot.part * spot.size;
    Node {
        position_type: PositionType::Absolute,
        left: percent(100.0 * spot.screen.x),
        top: percent(100.0 * spot.screen.y),
        margin: UiRect {
            left: px(off.x),
            top: px(off.y),
            ..default()
        },
        width: px(spot.size.x),
        height: px(spot.size.y),
        ..default()
    }
}

fn glide(time: Res<Time>, mut bars: Query<(&mut Bar, &mut Node)>) {
    for (mut bar, mut node) in &mut bars {
        bar.age += time.delta_secs();
        node.height = px(bar.from.lerp(bar.to, (bar.age / bar.seconds).min(1.0)));
    }
}

impl Fading {
    fn new(fade: Fade, opacity: f32) -> Self {
        Self {
            fade,
            opacity,
            age: 0.0,
        }
    }
}

fn fade(
    time: Res<Time>,
    mut pictures: Query<(Entity, &mut Fading, &mut ImageNode)>,
    mut commands: Commands,
) {
    for (picture, mut fading, mut image) in &mut pictures {
        fading.age += time.delta_secs();
        match fading.fade.share(fading.age) {
            Some(share) => image.color.set_alpha(share * fading.opacity),
            None => commands.entity(picture).despawn(),
        }
    }
}
