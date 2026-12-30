//! The client's crash report (C E-12, KONZEPT/06 §6.6.2): a panic writes
//! `crash/<UTC time>.txt` with the time, the build, the last scene, the panic
//! and its backtrace, and then goes on as before (the previous hook still
//! prints it).
//!
//! Idea: the hook runs outside the ECS, so it cannot ask for the scene. A
//! system copies the scene into a `static` whenever it changes, and the hook
//! reads that. Nothing leaves the machine.

use std::backtrace::Backtrace;
use std::io::{ErrorKind, Write};
use std::panic::PanicHookInfo;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, PoisonError};
use std::time::SystemTime;

use bevy::app::{PanicHandlerPlugin, PluginGroupBuilder};
use bevy::prelude::*;

use crate::plugins::dev::build_info::build_label;
use crate::plugins::net::packet_dump::utc_millis;
use crate::scenes::SceneState;

/// Where the reports go: next to the configuration (the working directory).
pub const CRASH_DIR: &str = "crash";

/// The last scene, as the hook finds it.
static SCENE: Mutex<Option<SceneState>> = Mutex::new(None);

/// Puts the report in front of the hook that was there.
pub fn install(dir: PathBuf) {
    let previous = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |info| {
        let scene = *SCENE.lock().unwrap_or_else(PoisonError::into_inner);
        let text = report(SystemTime::now(), scene, info, &Backtrace::force_capture());
        if let Err(e) = write_report(&dir, &text) {
            eprintln!("crash report not written to {}: {e}", dir.display());
        }
        previous(info);
    }));
}

/// Leaves [`install`]'s hook the only one, so its place against Bevy's does
/// not matter. Natively Bevy's `PanicHandlerPlugin` wraps the hook it finds
/// and skips it on a thread that formatted a `BevyError` while panicking: the
/// report would be missing. Without the plugin only its shorter output for
/// that case goes. In the browser the plugin sets `console_error_panic_hook`,
/// so it stays there.
pub fn without_panic_handler(plugins: PluginGroupBuilder) -> PluginGroupBuilder {
    if cfg!(target_arch = "wasm32") {
        plugins
    } else {
        plugins.disable::<PanicHandlerPlugin>()
    }
}

/// Keeps the scene for the hook.
pub struct CrashPlugin;

impl Plugin for CrashPlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(Update, remember_scene.run_if(state_changed::<SceneState>));
    }
}

fn remember_scene(scene: Res<State<SceneState>>) {
    *SCENE.lock().unwrap_or_else(PoisonError::into_inner) = Some(*scene.get());
}

fn report(
    at: SystemTime,
    scene: Option<SceneState>,
    info: &PanicHookInfo,
    backtrace: &Backtrace,
) -> String {
    let payload = info.payload();
    let message = payload
        .downcast_ref::<&str>()
        .copied()
        .or_else(|| payload.downcast_ref::<String>().map(String::as_str))
        .unwrap_or("(no text)");
    let location = info.location().map_or("-".to_string(), ToString::to_string);
    let scene = scene.map_or("-".to_string(), |scene| format!("{scene:?}"));
    format!(
        "time: {}\nbuild: {}\nscene: {scene}\npanic: {message}\nat: {location}\n\nbacktrace:\n{backtrace}\n",
        utc_millis(at),
        build_label()
    )
}

/// `crash/2026-12-28T13-05-02.123Z.txt`: the time without colons, which a
/// file name on Windows cannot have.
fn write_report(dir: &Path, text: &str) -> std::io::Result<()> {
    std::fs::create_dir_all(dir)?;
    let stamp = text
        .lines()
        .next()
        .and_then(|line| line.strip_prefix("time: "))
        .unwrap_or("unknown")
        .replace(':', "-");
    // two threads may panic in the same millisecond, and each has its report
    let mut name = format!("{stamp}.txt");
    let mut nth = 1;
    loop {
        match std::fs::File::create_new(dir.join(&name)) {
            Err(e) if e.kind() == ErrorKind::AlreadyExists => {
                nth += 1;
                name = format!("{stamp}-{nth}.txt");
            }
            file => return file?.write_all(text.as_bytes()),
        }
    }
}

#[cfg(test)]
mod tests {
    use std::panic::AssertUnwindSafe;
    use std::sync::Arc;

    use super::*;

    #[test]
    fn two_reports_of_one_millisecond_are_two_files() {
        let dir = std::env::temp_dir().join(format!("openroad-crash-two-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        for _ in 0..2 {
            write_report(&dir, "time: 2026-12-28T14:43:27.757Z\n").expect("a report");
        }
        assert_eq!(std::fs::read_dir(&dir).expect("the folder").count(), 2);
        std::fs::remove_dir_all(&dir).expect("clean up");
    }

    /// PLAN M3.10: a panic in a system leaves a report with the time, the
    /// build, the last scene and the panic. The hook is the process's, so
    /// other tests that panic meanwhile add files too; this one looks for its
    /// own, and puts the hook back that it found.
    #[test]
    fn a_panic_in_a_system_writes_a_report() {
        // Bevy's PanicHandlerPlugin, which app_start's test builds alongside, wraps the hook it
        // finds once per process, and on a thread that has formatted a `BevyError` while
        // panicking it skips the hook it wrapped. Doing that wrap first leaves ours outside it,
        // whichever of the two tests starts first (gate15, 29.12.2026: no report).
        App::new().add_plugins(bevy::app::PanicHandlerPlugin);
        let dir = std::env::temp_dir().join(format!("openroad-crash-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let found = Arc::new(std::panic::take_hook());
        let previous = Arc::clone(&found);
        std::panic::set_hook(Box::new(move |info| previous(info)));
        install(dir.clone());
        let mut app = App::new();
        app.add_plugins((bevy::state::app::StatesPlugin, CrashPlugin))
            .insert_state(SceneState::GameWorld)
            .add_systems(Update, |mut frames: Local<u32>| {
                *frames += 1;
                assert!(*frames < 2, "a system out of step");
            });
        app.update();
        let result = std::panic::catch_unwind(AssertUnwindSafe(|| app.update()));
        std::panic::set_hook(Box::new(move |info| found(info)));
        assert!(result.is_err());

        let reports: Vec<String> = std::fs::read_dir(&dir)
            .expect("the crash folder")
            .map(|entry| std::fs::read_to_string(entry.unwrap().path()).unwrap())
            .filter(|text| text.contains("panic: a system out of step"))
            .collect();
        assert_eq!(reports.len(), 1, "{reports:?}");
        let report = &reports[0];
        let fields: Vec<&str> = report.lines().take(5).collect();
        assert!(fields[0].starts_with("time: 20"), "{report}");
        assert!(fields[1].starts_with("build: "), "{report}");
        // the hook is the process's: another test may have moved the scene
        assert!(
            fields[2].starts_with("scene: ") && fields[2] != "scene: -",
            "{report}"
        );
        assert!(fields[4].contains("crash.rs"), "{report}");
        assert!(report.contains("backtrace:"), "{report}");

        std::fs::remove_dir_all(&dir).expect("clean up");
    }
}
