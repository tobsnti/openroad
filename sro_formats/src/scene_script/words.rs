//! What the words of a line mean.

use std::str::FromStr;

use glam::{Vec2, Vec3};

use super::{Fade, Motion, Place, Spot, Step, View};

/// The words of a line, one after the other. What stands in quotes is one word.
pub(super) struct Words(std::vec::IntoIter<String>);

impl Words {
    pub(super) fn of(line: &str, random: &mut dyn FnMut(u32) -> u32) -> Words {
        let mut words = Vec::new();
        for (nth, part) in line.split('"').enumerate() {
            if nth % 2 == 1 {
                words.push(part.to_owned());
                continue;
            }
            for word in part.split_whitespace() {
                words.push(drawn(word, random).unwrap_or_else(|| word.to_owned()));
            }
        }
        Words(words.into_iter())
    }

    pub(super) fn step(&mut self) -> Option<Step> {
        Some(match self.text()?.as_str() {
            "S_Start" => Step::Start {
                alone: self.0.any(|word| word == "INVISIBLE_USER"),
            },
            "S_End" => Step::End { stays: self.yes()? },
            "S_SoundPlay" => Step::Sound(self.text()?),
            "S_SubTitle" => Step::Bars {
                come: self.text()? == "STITLE_START",
                seconds: self.number()?,
                height: self.number()?,
            },
            "S_StaticCreateEx" => self.caption()?,
            "S_StaticRelease" => Step::CaptionGone(self.text()?),
            "S_TextureFade" => {
                self.text()?; // a name that no line refers to
                Step::Picture {
                    size: self.spot()?.size,
                    fade: self.fade()?,
                    image: self.text()?,
                }
            }
            "S_Lighting" => self.flash()?,
            "S_CameraTeleport" => Step::Look(self.view()?),
            "S_CameraCreate" => Step::Ride,
            "S_CameraInsert" => Step::RidePoint(self.number()?, self.view()?),
            "S_CameraStart" => Step::RideStarts,
            "S_CameraRelease" => Step::RideEnds,
            "S_CameraShake" => {
                let ways = match self.text()?.as_str() {
                    "0" => Vec2::ONE,
                    "1" => Vec2::Y,
                    _ => Vec2::X,
                };
                Step::Shake {
                    reach: ways * self.number::<f32>()? / 100.0,
                    seconds: self.number::<f32>()? / 1000.0,
                    stay: self.number::<f32>()? / 1000.0,
                }
            }
            "S_ObjectCreate" => Step::Figure {
                name: self.text()?,
                code: self.text()?,
                at: self.place()?,
                heading: self.angle()?,
                size: self.number()?,
            },
            "S_ObjectCreateIndex" => Step::Somebody {
                name: self.text()?,
                looks: self.number()?,
                at: self.place()?,
                heading: self.angle()?,
                size: self.number()?,
            },
            "S_ObjectEquipSetIndex" => Step::Dress {
                name: self.text()?,
                level: self.number()?,
                armour: self.number()?,
                weapon: self.number()?,
                rare: self.yes()?,
            },
            "S_ObjectRelease" => Step::FigureGone(self.text()?),
            "S_Teleport" => Step::Stand {
                name: self.text()?,
                at: self.place()?,
                heading: self.angle()?,
            },
            // The last number turns the character itself too, which nobody sees meanwhile.
            "S_ObjectTurn" => Step::Turn {
                name: self.text()?,
                heading: self.angle()?,
            },
            "S_ObjectMoveTo" => Step::Walk {
                name: self.text()?,
                to: self.place()?,
            },
            "S_ObjectMotionState" => Step::Pace {
                name: self.text()?,
                runs: self.text()? != "1",
            },
            "S_ObjectOptionSet" => {
                let name = self.text()?;
                match self.text()?.as_str() {
                    "*SCR_OBJ_NOIDLE" => Step::Still(name),
                    speed @ ("*SCR_OBJ_WALKSPEED" | "*SCR_OBJ_RUNSPEED") => Step::Speed {
                        name,
                        runs: speed == "*SCR_OBJ_RUNSPEED",
                        speed: self.number()?,
                    },
                    _ => return None,
                }
            }
            "S_ObjectAniToIndex" => self.motion(|name| kind(&name).map(Motion::Kind))?,
            "S_ObjectAniToName" => self.motion(|file| Some(Motion::File(file)))?,
            "S_ObjectAniStopAll" => Step::Rest(self.text()?),
            "S_EffectCreate" => {
                self.text()?; // a name that no line refers to
                Step::Effect {
                    effect: self.text()?,
                    at: self.place()?,
                    heading: self.angle()?,
                    size: self.number()?,
                    again: self.yes()?,
                }
            }
            "S_DecoEftAdd" => {
                let (name, off) = (self.text()?, self.vector()?);
                self.text()?;
                let size = self.number()?;
                self.text()?; // for how long: always 0, until it is told to go
                Step::Glow {
                    name,
                    effect: self.text()?,
                    bone: self.text()?,
                    off,
                    size,
                }
            }
            "S_DecoEftClear" => Step::GlowGone(self.text()?),
            "S_DecoSkillTarget" => {
                self.text()?; // a name that no line refers to
                Step::Cast {
                    from: self.text()?,
                    to: self.text()?,
                    skill: self.text()?,
                }
            }
            _ => return None,
        })
    }

    fn caption(&mut self) -> Option<Step> {
        let (name, spot) = (self.text()?, self.spot()?);
        // Two sides that the original does not know in this place: its texts begin at the top
        // left whatever the scene says.
        self.side()?;
        self.side()?;
        let colour = self.colour()?;
        self.text()?; // the number of a font
        Some(Step::Caption {
            name,
            spot,
            colour,
            text: bare(&self.text()?),
        })
    }

    fn flash(&mut self) -> Option<Step> {
        let seconds: f32 = self.number()?;
        let opacity = self.number::<f32>()? / 255.0;
        let colour = self.colour()?;
        let none = Fade::default();
        let (opacity, fade) = match self.text()?.as_str() {
            "0" => (
                1.0,
                Fade {
                    go: seconds,
                    ..none
                },
            ),
            "1" => (
                1.0,
                Fade {
                    come: seconds,
                    ..none
                },
            ),
            "2" => (
                opacity,
                Fade {
                    stay: seconds,
                    ..none
                },
            ),
            _ => {
                let Fade { come, stay, go } = self.fade()?;
                // The original counts the whole seconds only.
                let whole = Fade {
                    come: come.trunc(),
                    stay: stay.trunc(),
                    go: go.trunc(),
                };
                (1.0, whole)
            }
        };
        Some(Step::Flash {
            colour,
            opacity,
            fade,
        })
    }

    fn motion(&mut self, motion: impl Fn(String) -> Option<Motion>) -> Option<Step> {
        let name = self.text()?;
        // Whether it blends with what the figure does already, and how much of it is seen.
        self.text()?;
        self.text()?;
        Some(Step::Move {
            name,
            motion: motion(self.text()?)?,
        })
    }

    fn view(&mut self) -> Option<View> {
        let (at, pitch, yaw) = (self.place()?, self.number()?, self.number()?);
        self.text()?; // how far it leans to the side: never, or so little that nobody sees it
        Some(View {
            at,
            pitch,
            yaw,
            distance: self.number()?,
        })
    }

    fn place(&mut self) -> Option<Place> {
        Some(Place {
            region: u16::from_le_bytes([self.number()?, self.number()?]),
            at: self.vector()?,
        })
    }

    fn vector(&mut self) -> Option<Vec3> {
        Some(Vec3::new(self.number()?, self.number()?, self.number()?))
    }

    fn spot(&mut self) -> Option<Spot> {
        Some(Spot {
            screen: Vec2::new(self.side()?, self.side()?),
            part: Vec2::new(self.side()?, self.side()?),
            size: Vec2::new(self.number()?, self.number()?),
            off: Vec2::new(self.number()?, self.number()?),
        })
    }

    fn side(&mut self) -> Option<f32> {
        match self.text()?.as_str() {
            "POS_LEFT" | "POS_TOP" => Some(0.0),
            "POS_CENTER" => Some(0.5),
            "POS_RIGHT" | "POS_BOTTOM" => Some(1.0),
            _ => None,
        }
    }

    fn fade(&mut self) -> Option<Fade> {
        Some(Fade {
            come: self.number()?,
            stay: self.number()?,
            go: self.number()?,
        })
    }

    fn colour(&mut self) -> Option<[u8; 3]> {
        Some([self.number()?, self.number()?, self.number()?])
    }

    /// Degrees in the file.
    fn angle(&mut self) -> Option<f32> {
        self.number().map(f32::to_radians)
    }

    fn yes(&mut self) -> Option<bool> {
        self.text().map(|word| word != "0")
    }

    pub(super) fn number<T: FromStr>(&mut self) -> Option<T> {
        self.text()?.parse().ok()
    }

    fn text(&mut self) -> Option<String> {
        self.0.next()
    }
}

/// `*NAME` stands for something the game knows by that name.
fn bare(name: &str) -> String {
    name.trim_start_matches('*').to_owned()
}

/// The number of an animation of every figure. The scenes use these alone.
fn kind(name: &str) -> Option<u32> {
    let name = bare(name);
    Some(match name.as_str() {
        "ANI_ATTACK1" => 2,
        "ANI_DIE1" => 4,
        "ANI_ATTREADY" => 6,
        "ANI_DIE1_RM" => 36,
        _ => {
            let emotion: u32 = name.strip_prefix("ANI_EMOTION")?.parse().ok()?;
            (1..=10).contains(&emotion).then(|| 49 + emotion)?
        }
    })
}

/// The number for `#rand(1,50)`: from the first one on, below the second.
fn drawn(word: &str, random: &mut dyn FnMut(u32) -> u32) -> Option<String> {
    let range = word.strip_prefix("#rand(")?.strip_suffix(')')?;
    let (least, end) = range.split_once(',')?;
    let (least, end): (u32, u32) = (least.parse().ok()?, end.parse().ok()?);
    (least < end).then(|| (least + random(end - least)).to_string())
}

#[cfg(test)]
mod tests {
    use super::super::Scene;
    use super::*;

    fn read(text: &str) -> Scene {
        Scene::read(text, &mut |_| 0)
    }

    fn step(line: &str) -> Step {
        let scene = read(line);
        assert_eq!(scene.unread, Vec::<String>::new());
        scene.steps[0].1.clone()
    }

    #[test]
    fn the_steps_come_in_the_order_of_their_seconds() {
        let scene = read(
            "4\tS_End 1 // over\r\n\r\n// nothing\r\n0 S_Start 1\r\n1.5 S_CameraStart\r\n\
             1.5 S_CameraSetState 1\r\n1.5 S_SoundPlay \"a b.wav\"\r\n",
        );
        assert_eq!(
            scene.steps,
            [
                (0.0, Step::Start { alone: false }),
                (1.5, Step::RideStarts),
                (1.5, Step::Sound("a b.wav".into())),
                (4.0, Step::End { stays: true }),
            ]
        );
        assert_eq!(scene.unread, Vec::<String>::new());
    }

    #[test]
    fn a_line_that_nobody_can_read_is_told() {
        let scene = read("0 S_Start 1\n1 S_CameraTeleport 3 128 x\n2 S_Dance obj01");
        assert_eq!(scene.steps.len(), 1);
        assert_eq!(
            scene.unread,
            ["1 S_CameraTeleport 3 128 x", "2 S_Dance obj01"]
        );
    }

    #[test]
    fn a_point_of_the_camera_s_ride() {
        let view = View {
            at: Place {
                region: 0x8003,
                at: Vec3::new(10.0, -20.5, -300.0),
            },
            pitch: 0.2,
            yaw: -0.6,
            distance: 90.0,
        };
        assert_eq!(
            step("1 S_CameraInsert 2.5 3 128 10 -20.5 -300 0.20 -0.6 0 90"),
            Step::RidePoint(2.5, view)
        );
    }

    #[test]
    fn a_text_on_the_screen() {
        assert_eq!(
            step(
                "1 S_StaticCreateEx tex01 POS_CENTER POS_BOTTOM POS_CENTER POS_CENTER 300 200 \
                 -300 0 POS_LEFT POS_TOP 255 254 253 4 *SN_A_TEXT"
            ),
            Step::Caption {
                name: "tex01".into(),
                spot: Spot {
                    screen: Vec2::new(0.5, 1.0),
                    part: Vec2::splat(0.5),
                    size: Vec2::new(300.0, 200.0),
                    off: Vec2::new(-300.0, 0.0),
                },
                colour: [255, 254, 253],
                text: "SN_A_TEXT".into(),
            }
        );
    }

    #[test]
    fn a_colour_over_the_screen() {
        let flash = |fade| Step::Flash {
            colour: [255, 255, 255],
            opacity: 1.0,
            fade,
        };
        let none = Fade::default();
        assert_eq!(
            step("0 S_Lighting 0.7 9 255 255 255 0"),
            flash(Fade { go: 0.7, ..none })
        );
        // Of the three times only the whole seconds count.
        assert_eq!(
            step("0 S_Lighting 3.8 1 255 255 255 3 1.5 0.8 1.5"),
            flash(Fade {
                come: 1.0,
                stay: 0.0,
                go: 1.0
            })
        );
    }

    #[test]
    fn figures_move_and_glow() {
        let kinds = [("DIE1", 4), ("EMOTION06", 55)];
        for (name, kind) in kinds {
            let line = format!("0 S_ObjectAniToIndex *player *SCR_ANI_NOBLEND 1 *ANI_{name}");
            let motion = Step::Move {
                name: "*player".into(),
                motion: Motion::Kind(kind),
            };
            assert_eq!(step(&line), motion);
        }
        assert_eq!(
            step("0 S_DecoEftAdd obj01 0 1 2 1 1.2 0 \"a\\b.efp\" \"Bip01 L Foot\""),
            Step::Glow {
                name: "obj01".into(),
                effect: "a\\b.efp".into(),
                bone: "Bip01 L Foot".into(),
                off: Vec3::new(0.0, 1.0, 2.0),
                size: 1.2,
            }
        );
    }

    #[test]
    fn some_numbers_are_left_to_chance() {
        let mut below = Vec::new();
        let line = "0 S_ObjectEquipSetIndex oj01 #rand(70,100) #rand(1,3) 4 1";
        let scene = Scene::read(line, &mut |end| {
            below.push(end);
            end - 1
        });
        assert_eq!(below, [30, 2]);
        assert_eq!(
            scene.steps[0].1,
            Step::Dress {
                name: "oj01".into(),
                level: 99,
                armour: 2,
                weapon: 4,
                rare: true,
            }
        );
    }

    /// Every scene of the player's own client. Needs `SRO_UNPACKED_DIR`.
    #[test]
    fn every_scene_is_understood() {
        let Some(files) = crate::unpacked::files(&["Media/script/q_script"], "txt") else {
            return;
        };
        for file in files {
            let bytes = std::fs::read(&file).unwrap();
            let scene = read(&encoding_rs::UTF_16LE.decode(&bytes).0);
            assert_eq!(scene.unread, Vec::<String>::new(), "{}", file.display());
            assert!(matches!(scene.steps[0].1, Step::Start { .. }));
            let ends = |(_, step): &(f32, Step)| matches!(step, Step::End { .. });
            assert!(scene.steps.iter().any(ends), "{}", file.display());
        }
    }
}
