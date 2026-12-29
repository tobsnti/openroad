//! Print Screen keeps a picture of the game, as in the original [F OpenVSRO, e404152d5]: a JPEG
//! with the time in its name, next to what the `SCREENSHOT` run writes.
//!
//! The time is UTC's, for no crate here knows the zone of the player.

use std::fs;
use std::io::BufWriter;
use std::path::{Path, PathBuf};
use std::time::SystemTime;

use bevy::prelude::*;
use bevy::render::view::screenshot::{Screenshot, ScreenshotCaptured};
use bevy::tasks::IoTaskPool;
use image::codecs::jpeg::JpegEncoder;
use image::RgbImage;

use crate::plugins::net::packet_dump::utc_millis;
use crate::plugins::screenshot::SCREENSHOT_DIR;

/// [F OpenVSRO, e404152d5]
const QUALITY: u8 = 80;

pub struct PrintScreenPlugin;

impl Plugin for PrintScreenPlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(Update, take_picture);
    }
}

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
fn keep_picture(captured: On<ScreenshotCaptured>) {
    let frame = match captured.image.clone().try_into_dynamic() {
        // The alpha channel is no transparency (`plugins::screenshot`).
        Ok(frame) => frame.to_rgb8(),
        Err(why) => {
            error!("print screen: unsupported frame format: {why}");
            return;
        }
    };
    let path = picture_path(SystemTime::now());
    let writing = async move {
        match write(&path, &frame) {
            Ok(()) => info!("print screen: wrote {}", path.display()),
            Err(why) => error!("print screen: {} not written: {why}", path.display()),
        }
    };
    IoTaskPool::get().spawn(writing).detach();
}

/// `SRO[2026-12-28 18-45-01.250].jpg`: a colon is no letter for a file name everywhere.
fn picture_path(at: SystemTime) -> PathBuf {
    let time = utc_millis(at).replace('T', " ").replace(':', "-");
    let name = format!("SRO[{}].jpg", time.trim_end_matches('Z'));
    Path::new(SCREENSHOT_DIR).join(name)
}

fn write(path: &Path, frame: &RgbImage) -> image::ImageResult<()> {
    fs::create_dir_all(SCREENSHOT_DIR)?;
    let file = BufWriter::new(fs::File::create(path)?);
    JpegEncoder::new_with_quality(file, QUALITY).encode_image(frame)
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use super::*;

    #[test]
    fn a_picture_is_named_after_its_time() {
        let at = SystemTime::UNIX_EPOCH + Duration::from_millis(1_794_499_509_250);
        let path = Path::new(SCREENSHOT_DIR).join("SRO[2026-11-12 16-05-09.250].jpg");
        assert_eq!(picture_path(at), path);
    }
}
