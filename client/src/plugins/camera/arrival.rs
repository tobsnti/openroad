//! From where one looks at the character on coming into the world, after the login or a
//! teleport [F OpenVSRO, e404152d5: CNetProcessIn, CCharacterDependentData].

use std::f32::consts::PI;
use std::path::Path;

use bevy::prelude::*;

use super::CameraRig;
use crate::assets::textdata::decode::decode_textdata;
use crate::plugins::assets::sro::MediaArchive;

/// The places with a view of their own, in Media.pk2. A line has the x and z of the region,
/// a point in it, how far around that it counts, the pitch and the yaw in degrees and the
/// distance. The two in the file are where Europeans start [V PK2].
const PLACES: &str = "config/cameradata.txt";
/// The x of the region in a line for all places.
const EVERYWHERE: u8 = 0xFF;

/// The player's character is somewhere else now.
#[derive(Event)]
pub struct Arrived {
    pub region: u16,
    /// Where in the region.
    pub at: Vec3,
}

/// After the login one starts with the same view each time.
pub(super) fn start(mut rig: ResMut<CameraRig>) {
    *rig = CameraRig::default();
}

pub(super) fn look(
    arrived: On<Arrived>,
    media: Option<Res<MediaArchive>>,
    mut rig: ResMut<CameraRig>,
) {
    let Some(places) = media.and_then(|media| media.0.read_file_bytes(Path::new(PLACES))) else {
        return;
    };
    if let Some(view) = view(&decode_textdata(&places), arrived.region, arrived.at) {
        *rig = view;
    }
}

/// The view that `places` have for this one, if any. It does not matter where the line for
/// all places stands.
fn view(places: &str, region: u16, at: Vec3) -> Option<CameraRig> {
    let mut everywhere = None;
    for line in places.lines() {
        let numbers = line.split_whitespace().map_while(|word| word.parse().ok());
        let numbers: Vec<f32> = numbers.collect();
        let &[region_x, region_z, x, y, z, around, pitch, yaw, distance, ..] = &numbers[..] else {
            continue;
        };
        let view = CameraRig {
            distance,
            // the original's x axis is the other way round, and its yaw 0 is in the south
            yaw: PI - yaw.to_radians(),
            pitch: pitch.to_radians(),
        };
        // -1 stands for 255
        let [region_x, region_z] = [region_x, region_z].map(|number| number as i32 as u8);
        if region_x == EVERYWHERE {
            everywhere = Some(view);
        } else if region == u16::from_le_bytes([region_x, region_z])
            && at.distance(Vec3::new(x, y, z)) <= around
        {
            return Some(view);
        }
    }
    everywhere
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The two lines verbatim from the user's file.
    const FILE: &str = "-1\r\n79\t107\t1205\t80\t396\t30\t10\t0\t50\r\n\
                        77\t105\t1466\t79\t1488\t30\t10\t270\t50\r\n";
    const NORTH: Vec3 = Vec3::Z;
    /// The x axis is mirrored.
    const EAST: Vec3 = Vec3::NEG_X;

    /// On which side of the character the camera stands.
    fn side(rig: &CameraRig) -> Vec3 {
        Quat::from_rotation_y(rig.yaw) * Vec3::Z
    }

    #[test]
    fn one_arrives_at_a_place_with_its_own_view() {
        let at = Vec3::new(1205.0, 80.0, 396.0);
        let south = view(FILE, 27471, at + 29.0 * Vec3::X).unwrap();
        assert!(side(&south).distance(-NORTH) < 0.001);
        assert_eq!(south.distance, 50.0);
        assert_eq!(south.pitch, 10f32.to_radians());
        let east = view(FILE, 26957, Vec3::new(1466.0, 79.0, 1488.0)).unwrap();
        assert!(side(&east).distance(EAST) < 0.001);

        assert!(view(FILE, 27471, at + 31.0 * Vec3::Y).is_none());
        assert!(view(FILE, 27470, at).is_none());
    }

    #[test]
    fn a_line_for_everywhere_counts_where_no_other_does() {
        for all in [
            "-1 0 0 0 0 0 20 180 100\r\n",
            "255 0 0 0 0 0 20 180 100\r\n",
        ] {
            for places in [format!("{all}{FILE}"), format!("{FILE}{all}")] {
                let own = view(&places, 27471, Vec3::new(1205.0, 80.0, 396.0)).unwrap();
                assert_eq!(own.distance, 50.0);
                let other = view(&places, 25000, Vec3::ZERO).unwrap();
                assert_eq!(other.distance, 100.0);
                assert!(side(&other).distance(NORTH) < 0.001);
            }
        }
    }
}
