//! The scenes of the quests. A scene is a little film in the world, written down in the user's
//! `Media/script/q_script/<name>.txt`: on every line the second, a command and its words. What
//! they mean is what the original does with them [F OpenVSRO, e404152d5: CGScript::ParseCommand
//! and its `Parse_S_...`].

use glam::{Vec2, Vec3};

use words::Words;

mod words;

/// What the scenes call the player's own character.
pub const PLAYER: &str = "*player";

/// What does nothing here. The camera is theirs until they end, no figure is left out and
/// nobody's name is shown whether they ask for it or not. How far one sees is the player's own
/// choice, and the one music that a scene asks for is not among the game's.
const LEFT_OUT: [&str; 5] = [
    "S_CameraSetState",
    "S_ViewSightRanger",
    "S_SetBGM",
    "*SCR_OBJ_NOFRUSTUM",
    "*SCR_OBJ_NODRAWNAME",
];

/// A scene as its file tells it.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Scene {
    /// What is done, each step behind its second, one after the other.
    pub steps: Vec<(f32, Step)>,
    /// The lines that nobody here can read.
    pub unread: Vec<String>,
}

/// A point of a region.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Place {
    pub region: u16,
    pub at: Vec3,
}

/// What the camera looks at, the angles from which it does so (radians) and how far away it is.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct View {
    pub at: Place,
    pub pitch: f32,
    pub yaw: f32,
    pub distance: f32,
}

/// Where a box is on the screen: which part of the screen and which part of the box come
/// together (0 is left or the top, 1 is right or the bottom), and how far off it is from there.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Spot {
    pub screen: Vec2,
    pub part: Vec2,
    pub size: Vec2,
    pub off: Vec2,
}

/// The seconds in which a picture comes, stays and goes.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Fade {
    pub come: f32,
    pub stay: f32,
    pub go: f32,
}

impl Fade {
    /// How much is to be seen of the picture (0 to 1) after so many seconds. `None` once it is gone.
    pub fn share(&self, seconds: f32) -> Option<f32> {
        let left = self.come + self.stay + self.go - seconds;
        (left > 0.0).then(|| {
            let coming = if seconds < self.come {
                seconds / self.come
            } else {
                1.0
            };
            let going = if left < self.go { left / self.go } else { 1.0 };
            coming.min(going)
        })
    }
}

/// An animation: one that every figure has, by its number in the figure's own file, or a file.
#[derive(Clone, Debug, PartialEq)]
pub enum Motion {
    Kind(u32),
    File(String),
}

/// What a line has done. A figure and a caption go by a name of the scene's own.
#[derive(Clone, Debug, PartialEq)]
pub enum Step {
    /// It begins. `alone`: the other players are not to be seen, nor anybody's pets.
    Start {
        alone: bool,
    },
    /// It is over. `stays`: the player goes on seeing the world from where the camera is now.
    End {
        stays: bool,
    },
    Sound(String),
    /// Black bars come from the top and the bottom, or go back there.
    Bars {
        come: bool,
        seconds: f32,
        height: f32,
    },
    /// A text on the screen, by its key.
    Caption {
        name: String,
        spot: Spot,
        colour: [u8; 3],
        text: String,
    },
    CaptionGone(String),
    /// A picture in the middle of the screen. Of its size only the shape counts: it is as high
    /// as the screen.
    Picture {
        size: Vec2,
        fade: Fade,
        image: String,
    },
    /// A colour all over the screen.
    Flash {
        colour: [u8; 3],
        opacity: f32,
        fade: Fade,
    },
    Look(View),
    /// A ride of the camera, still without a point.
    Ride,
    /// A point of the ride, and how many seconds after its start the camera is there.
    RidePoint(f32, View),
    RideStarts,
    RideEnds,
    /// The view shakes: how far to the side and how far up it goes at first, and for how long
    /// it stays at each point.
    Shake {
        reach: Vec2,
        seconds: f32,
        stay: f32,
    },
    /// Somebody of `characterdata`, by its code name.
    Figure {
        name: String,
        code: String,
        at: Place,
        heading: f32,
        size: f32,
    },
    /// A player, by the number of its looks.
    Somebody {
        name: String,
        looks: u32,
        at: Place,
        heading: f32,
        size: f32,
    },
    /// It wears what a player of this level does: which of the three kinds of armour and which
    /// weapon, and whether they are rare ones.
    Dress {
        name: String,
        level: u32,
        armour: u32,
        weapon: u32,
        rare: bool,
    },
    FigureGone(String),
    Stand {
        name: String,
        at: Place,
        heading: f32,
    },
    Turn {
        name: String,
        heading: f32,
    },
    Walk {
        name: String,
        to: Place,
    },
    /// Whether it runs from now on.
    Pace {
        name: String,
        runs: bool,
    },
    Speed {
        name: String,
        runs: bool,
        speed: f32,
    },
    /// It stands without a gesture now and then.
    Still(String),
    Move {
        name: String,
        motion: Motion,
    },
    Rest(String),
    Effect {
        effect: String,
        at: Place,
        heading: f32,
        size: f32,
        again: bool,
    },
    /// An effect on a bone of a figure.
    Glow {
        name: String,
        effect: String,
        bone: String,
        off: Vec3,
        size: f32,
    },
    GlowGone(String),
    /// What one sees when `from` casts the skill on `to`, by the name of its effect.
    Cast {
        from: String,
        to: String,
        skill: String,
    },
}

impl Scene {
    /// The scene in `text`. `random` gives a whole number below the given one, for what the
    /// scene leaves to chance (`#rand(1,50)`).
    pub fn read(text: &str, random: &mut dyn FnMut(u32) -> u32) -> Scene {
        let mut scene = Scene::default();
        for line in text.lines() {
            let line = line.split("//").next().unwrap_or_default().trim();
            if line.is_empty() || LEFT_OUT.iter().any(|word| line.contains(word)) {
                continue;
            }
            let mut words = Words::of(line, random);
            match words.number().zip(words.step()) {
                Some(step) => scene.steps.push(step),
                None => scene.unread.push(line.to_owned()),
            }
        }
        scene.steps.sort_by(|a, b| a.0.total_cmp(&b.0));
        scene
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_picture_comes_stays_and_goes() {
        let fade = Fade {
            come: 2.0,
            stay: 1.0,
            go: 4.0,
        };
        let shares = [0.0, 1.0, 2.5, 5.0, 7.0].map(|seconds| fade.share(seconds));
        assert_eq!(shares, [Some(0.0), Some(0.5), Some(1.0), Some(0.5), None]);
    }

    #[test]
    fn a_flash_is_there_at_once() {
        let fade = Fade {
            go: 1.0,
            ..Fade::default()
        };
        assert_eq!(fade.share(0.0), Some(1.0));
        assert_eq!(fade.share(0.25), Some(0.75));
    }
}
