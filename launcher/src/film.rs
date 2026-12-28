//! Film mode: with `OPENROAD_FILM=<dir>` the launcher records itself, so the
//! film of the game can open on it (docs/launcher-film.md).
//!
//! Idea: the launcher draws itself; iced can read back what it drew
//! (`window::screenshot`). A tick at a fixed 30 frames per second asks for one
//! picture and writes it as `<dir>/frame_00000.png`; the frame number, not the
//! wall clock, places a picture in the film. There is no remote control, so a
//! short fixed script sends the clicks a player would make.

use std::path::PathBuf;
use std::time::{Duration, Instant};

use iced::{Task, window};

use crate::Message;
use crate::ui::launcher_buttons::LauncherButtonKind;

pub const FPS: u32 = 30;

/// What the film shows, by second: open the second notice, then press Start.
/// Start ends the launcher in film mode; the client takes over from there.
fn script() -> Vec<(f32, Message)> {
    let start = LauncherButtonKind::Start;
    vec![
        (3.0, Message::SelectNews(1)),
        (6.5, Message::ButtonHover(start, true)),
        (7.5, Message::ButtonPress(start)),
        (8.0, Message::ButtonRelease(start)),
    ]
}

pub struct Film {
    dir: PathBuf,
    start: Instant,
    frame: u32,
    script: Vec<(f32, Message)>,
}

impl Film {
    /// The film mode, when `OPENROAD_FILM` names a directory (created if missing).
    pub fn from_env() -> Option<Self> {
        let dir = PathBuf::from(std::env::var_os("OPENROAD_FILM")?);
        if let Err(e) = std::fs::create_dir_all(&dir) {
            eprintln!("OPENROAD_FILM={}: {e}", dir.display());
            return None;
        }
        let mut script = script();
        script.reverse();
        Some(Self {
            dir,
            start: Instant::now(),
            frame: 0,
            script,
        })
    }

    /// One tick: a picture for this frame, the script steps that are due, and
    /// the next tick at its place on the 30 fps grid.
    pub fn tick(&mut self) -> Task<Message> {
        let n = self.frame;
        self.frame += 1;
        let now = n as f32 / FPS as f32;
        let mut tasks = vec![
            window::get_latest()
                .and_then(window::screenshot)
                .map(move |shot| Message::FilmFrame(n, shot)),
        ];
        while self.script.last().is_some_and(|(at, _)| *at <= now) {
            let (_, message) = self.script.pop().expect("checked");
            tasks.push(Task::done(message));
        }
        let next = self.start + Duration::from_secs_f64(f64::from(n + 1) / f64::from(FPS));
        tasks.push(Task::perform(
            async move { std::thread::sleep(next.saturating_duration_since(Instant::now())) },
            |()| Message::FilmTick,
        ));
        Task::batch(tasks)
    }

    pub fn save(&self, n: u32, shot: &window::Screenshot) {
        let path = self.dir.join(format!("frame_{n:05}.png"));
        let (w, h) = (shot.size.width, shot.size.height);
        if let Err(e) = image::save_buffer(&path, &shot.bytes, w, h, image::ColorType::Rgba8) {
            eprintln!("film: {}: {e}", path.display());
        }
    }
}
