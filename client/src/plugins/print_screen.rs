//! Print Screen keeps a picture of the game, as in the original [F OpenVSRO, e404152d5]: a JPEG
//! with the time in its name, next to what the `SCREENSHOT` run writes. A system message says
//! where it is, which the original leaves out: the player has no other way to know.

use std::fs;
use std::io::BufWriter;
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use bevy::prelude::*;
use bevy::render::view::screenshot::{Screenshot, ScreenshotCaptured};
use bevy::tasks::futures::check_ready;
use bevy::tasks::{IoTaskPool, Task};
use image::codecs::jpeg::JpegEncoder;
use image::{DynamicImage, ImageResult};
use sro_formats::pk2::CONFIG_FILE;

use crate::plugins::cues::Cue;
use crate::plugins::hud::system_message::model::SystemMessageLog;
use crate::plugins::net::packet_dump::utc_millis;
use crate::plugins::screenshot::SCREENSHOT_DIR;
use crate::util::date::local;

/// [F OpenVSRO, e404152d5]
const QUALITY: u8 = 80;

pub struct PrintScreenPlugin;

impl Plugin for PrintScreenPlugin {
    fn build(&self, app: &mut App) {
        // Fixed at the start, when the working directory is the one of config.yaml.
        let config = std::path::absolute(CONFIG_FILE).unwrap_or_else(|_| CONFIG_FILE.into());
        app.insert_resource(PictureFolder(config.with_file_name(SCREENSHOT_DIR)))
            .add_message::<Cue>()
            .add_systems(Update, (take_picture, tell_the_player));
    }
}

/// Where the pictures go: beside `config.yaml`.
#[derive(Resource)]
struct PictureFolder(PathBuf);

/// A picture on its way to the disk, and what to say about it then.
#[derive(Component)]
struct Writing(Task<String>);

/// Reads the key itself, because a picture is taken while the player types too and Windows
/// reports Print Screen only when it is let go, while the fixed keys wait out typing and
/// answer only for keys going down.
fn take_picture(keys: Res<ButtonInput<KeyCode>>, mut commands: Commands) {
    if keys.just_released(KeyCode::PrintScreen) {
        commands
            .spawn(Screenshot::primary_window())
            .observe(keep_picture);
    }
}

/// The frame is back from the graphics card. Making a JPEG of it would hold up the next one.
fn keep_picture(
    captured: On<ScreenshotCaptured>,
    folder: Res<PictureFolder>,
    mut cues: MessageWriter<Cue>,
    mut commands: Commands,
) {
    cues.write(Cue::Picture);
    let path = folder.0.join(picture_name(SystemTime::now()));
    let frame = captured.image.clone();
    let writing = IoTaskPool::get().spawn(async move {
        let written = match frame.try_into_dynamic() {
            Ok(frame) => write(&path, frame).map_err(|why| why.to_string()),
            Err(why) => Err(why.to_string()),
        };
        report(&path, written)
    });
    commands.spawn(Writing(writing));
}

fn tell_the_player(
    mut commands: Commands,
    mut pictures: Query<(Entity, &mut Writing)>,
    mut log: ResMut<SystemMessageLog>,
) {
    for (picture, mut writing) in &mut pictures {
        if let Some(line) = check_ready(&mut writing.0) {
            info!("print screen: {line}");
            log.tell(line);
            commands.entity(picture).despawn();
        }
    }
}

fn report(path: &Path, written: Result<(), String>) -> String {
    match written {
        Ok(()) => format!("Picture saved: {}", path.display()),
        Err(why) => format!("Picture not saved: {} ({why})", path.display()),
    }
}

/// `SRO[2026-12-28 18-45-01.250].jpg`, by the clocks at the player's place: a colon is no letter
/// for a file name everywhere.
fn picture_name(at: SystemTime) -> String {
    let since = at.duration_since(UNIX_EPOCH).unwrap_or_default();
    let shown = Duration::new(local(since.as_secs()), since.subsec_nanos());
    let time = utc_millis(UNIX_EPOCH + shown);
    let time = time.replace('T', " ").replace(':', "-");
    format!("SRO[{}].jpg", time.trim_end_matches('Z'))
}

fn write(path: &Path, frame: DynamicImage) -> ImageResult<()> {
    if let Some(folder) = path.parent() {
        fs::create_dir_all(folder)?;
    }
    let file = BufWriter::new(fs::File::create(path)?);
    // The alpha channel is no transparency (`plugins::screenshot`).
    JpegEncoder::new_with_quality(file, QUALITY).encode_image(&frame.to_rgb8())
}

#[cfg(test)]
mod tests {
    use bevy::tasks::TaskPool;

    use super::*;

    #[test]
    fn a_picture_is_named_after_its_time() {
        let at = SystemTime::UNIX_EPOCH + Duration::from_millis(1_794_499_509_250);
        assert_eq!(picture_name(at), "SRO[2026-11-12 17-05-09.250].jpg");
    }

    /// The folder is made for the first picture, and the line names the file once it is there.
    #[test]
    fn the_player_is_told_where_the_picture_is() {
        let folder = std::env::temp_dir().join(format!("openroad-picture-{}", std::process::id()));
        let path = folder.join(SCREENSHOT_DIR).join("a.jpg");
        write(&path, DynamicImage::new_rgba8(2, 2)).expect("written");
        assert!(path.is_file());
        fs::remove_dir_all(&folder).ok();

        let line = report(&path, Ok(()));
        assert!(line.contains(&path.display().to_string()), "{line}");

        let mut app = App::new();
        app.init_resource::<SystemMessageLog>()
            .add_systems(Update, tell_the_player);
        let told = line.clone();
        let task = IoTaskPool::get_or_init(TaskPool::default).spawn(async move { told });
        app.world_mut().spawn(Writing(task));
        for _ in 0..1000 {
            app.update();
            if app.world().resource::<SystemMessageLog>().pushed() > 0 {
                break;
            }
            std::thread::sleep(Duration::from_millis(1));
        }
        app.update();
        let log = app.world().resource::<SystemMessageLog>();
        let lines: Vec<_> = log.after(0).map(|line| line.text.clone()).collect();
        assert_eq!(lines, [line], "told once");
    }
}
