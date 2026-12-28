//! Per-opcode dump of every packet payload for offline re-analysis:
//! `packet_dump/<opcode>.log` gets one `<RFC3339-ms UTC> <hex payload> <E|P>`
//! line per received packet, appended across runs.
//!
//! The third column is the frame's wire `0x8000` bit — `E` = the body arrived
//! blowfish-encrypted, `P` = plaintext (#459). Without it a length read out of
//! an old log is ambiguous: an encrypted frame's payload is padded to the
//! block, so a later analyst cannot tell a real body length from a padded one
//! (12 of 58 captured opcodes are undecidable from length alone). The flag is
//! a *suffix*, so `cut -d' ' -f2` still yields the hex payload and lines
//! written before 2026-08-14 — which simply lack a third column — stay
//! parseable, with their encryption state unknown. Payloads are captured *before*
//! deserialization so unknown/unhandled opcodes are recorded too, and file
//! handles are cached per opcode so the hot receive path only pays for a
//! buffered line write.
//!
//! Sent packets go to `packet_dump/c2s/<opcode>.log` instead, captured before
//! the frame is serialized so the body is plaintext even once the outbound
//! encryption policy is on. The separate directory is what keeps the two
//! directions apart: several opcodes (`0x2001`, `0x6100`, ...) are used in
//! both, so a shared file would interleave request and response bodies. The
//! two logins carry the account password, so their line holds `-` instead of a
//! body, as the server's wire log does.
//!
//! What a frame proves depends on who sent it — our stub, a vSRO server, a
//! foreign emulator — and the dumps accumulate across runs against all of
//! them. So every connection also appends one line to `packet_dump/
//! sessions.log`: `<RFC3339-ms UTC> peer=<addr> module=<name> client=<build>`.
//! A frame belongs to the latest session line before its timestamp.
//!
//! The folder is bounded (C E-12, Nachtrag 1 L-7): once a generation holds
//! [`GENERATION_MIB`], `packet_dump/` is closed as `packet_dump.<UTC time>/`
//! and a new one begins, with the current session line again. There are at
//! most two generations. The closed one goes only once the export into the
//! capture corpus has marked it ([`EXPORTED`]); until then the dump stops,
//! warns once and counts what it drops.

use bevy::log::{info, warn};
use bevy::prelude::Resource;
use std::collections::HashMap;
use std::fmt::Write as _;
use std::fs::{File, OpenOptions};
use std::io::Write as _;
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

use crate::plugins::net::plugin::carries_credentials;

const DUMP_DIR: &str = "packet_dump";
/// Subdirectory of [`DUMP_DIR`] holding the client → server direction.
const SENT_SUBDIR: &str = "c2s";
/// One line per connection, naming its peer (see the module doc).
const SESSIONS_FILE: &str = "sessions.log";
/// The size of one generation [F PLAN M3.10, C E-12 / Nachtrag 1 L-7: a day of
/// capture at today's rate].
pub const GENERATION_MIB: u64 = 256;
/// The running generation and one closed one (C Nachtrag 1 L-7).
const GENERATIONS: usize = 2;
/// The file the export tool puts into a closed generation once it is in the
/// capture corpus (KONZEPT/06 §6.6.3).
pub const EXPORTED: &str = "exported";

#[derive(Resource)]
pub struct PacketDump {
    /// Dump root; only tests point it anywhere but [`DUMP_DIR`].
    root: PathBuf,
    /// Keyed by (subdirectory, opcode) so the two directions never share a
    /// file handle for an opcode both of them use.
    files: HashMap<(&'static str, u16), File>,
    /// Set after the first unrecoverable I/O error so we warn once instead of
    /// spamming the log every packet.
    failed: bool,
    /// Bytes one generation may hold.
    limit: u64,
    /// Bytes in the running generation, counted from the disk on first use.
    written: Option<u64>,
    /// The session line, written again at the top of a new generation.
    session: Option<String>,
    /// Lines not written because the closed generation awaits its export.
    dropped: u64,
}

impl Default for PacketDump {
    fn default() -> Self {
        Self {
            root: PathBuf::from(DUMP_DIR),
            files: HashMap::new(),
            failed: false,
            limit: GENERATION_MIB << 20,
            written: None,
            session: None,
            dropped: 0,
        }
    }
}

impl PacketDump {
    /// Record a received (server → client) payload. `encrypted` is the frame's
    /// wire `0x8000` bit, recorded as the line's third column.
    pub fn dump(&mut self, opcode: u16, data: &[u8], encrypted: bool) {
        self.write("", opcode, Some(data), encrypted);
    }

    /// Record that a connection to `peer` began (see the module doc).
    pub fn session(&mut self, peer: &str) {
        let line = format!(
            "{} {peer} client={}\n",
            utc_millis(SystemTime::now()),
            crate::plugins::dev::build_info::build_label()
        );
        self.session = Some(line.clone());
        self.write_session(&line);
    }

    fn write_session(&mut self, line: &str) {
        if self.failed {
            return;
        }
        let written = std::fs::create_dir_all(&self.root).and_then(|()| {
            OpenOptions::new()
                .create(true)
                .append(true)
                .open(self.root.join(SESSIONS_FILE))?
                .write_all(line.as_bytes())
        });
        match written {
            Ok(()) => *self.written() += line.len() as u64,
            Err(e) => {
                warn!("packet_dump: disabled after I/O error on {SESSIONS_FILE}: {e}");
                self.failed = true;
            }
        }
    }

    /// Lines not written since the closed generation awaits its export.
    pub fn dropped(&self) -> u64 {
        self.dropped
    }

    /// Record a sent (client → server) payload. Call before serialization so
    /// the recorded body is plaintext regardless of the encryption policy —
    /// hence the `P` column on every c2s line: it describes the bytes in the
    /// log, not what went on the wire.
    pub fn dump_sent(&mut self, opcode: u16, data: &[u8]) {
        let body = (!carries_credentials(opcode)).then_some(data);
        self.write(SENT_SUBDIR, opcode, body, false);
    }

    /// `None` withholds the body.
    fn write(&mut self, subdir: &'static str, opcode: u16, data: Option<&[u8]>, encrypted: bool) {
        if self.failed {
            return;
        }
        if let Err(e) = self.try_dump(subdir, opcode, data, encrypted) {
            warn!("packet_dump: disabled after I/O error on {opcode:#06x}.log: {e}");
            self.failed = true;
        }
    }

    fn try_dump(
        &mut self,
        subdir: &'static str,
        opcode: u16,
        data: Option<&[u8]>,
        encrypted: bool,
    ) -> std::io::Result<()> {
        if self.dropped > 0 {
            self.dropped += 1;
            return Ok(());
        }
        let mut line = String::with_capacity(32 + data.map_or(1, |data| data.len() * 2));
        line.push_str(&utc_millis(SystemTime::now()));
        line.push(' ');
        match data {
            Some(data) => {
                for byte in data {
                    let _ = write!(line, "{byte:02x}");
                }
            }
            None => line.push('-'),
        }
        line.push(' ');
        line.push(if encrypted { 'E' } else { 'P' });
        line.push('\n');
        if *self.written() + line.len() as u64 > self.limit && !self.rotate()? {
            if self.dropped == 0 {
                warn!(
                    "packet_dump: stopped, the closed generation beside {} waits for its export",
                    self.root.display()
                );
            }
            self.dropped += 1;
            return Ok(());
        }
        if !self.files.contains_key(&(subdir, opcode)) {
            let dir = self.root.join(subdir);
            std::fs::create_dir_all(&dir)?;
            let file = OpenOptions::new()
                .create(true)
                .append(true)
                .open(dir.join(format!("{opcode:#06x}.log")))?;
            self.files.insert((subdir, opcode), file);
        }
        *self.written() += line.len() as u64;
        self.files
            .get_mut(&(subdir, opcode))
            .expect("inserted above")
            .write_all(line.as_bytes())
    }

    fn written(&mut self) -> &mut u64 {
        let root = &self.root;
        self.written.get_or_insert_with(|| folder_size(root))
    }

    /// Close the running generation and begin a new one, or `false` when the
    /// closed one may not go yet because it has not been exported.
    fn rotate(&mut self) -> std::io::Result<bool> {
        let name = self.root.file_name().unwrap_or_default().to_string_lossy();
        let prefix = format!("{name}.");
        let parent = match self.root.parent() {
            Some(parent) if !parent.as_os_str().is_empty() => parent,
            _ => Path::new("."),
        };
        let mut closed: Vec<PathBuf> = std::fs::read_dir(parent)?
            .filter_map(|entry| entry.ok().map(|entry| entry.path()))
            .filter(|path| path.is_dir())
            .filter(|path| {
                let file = path.file_name().unwrap_or_default().to_string_lossy();
                file.starts_with(&prefix)
            })
            .collect();
        closed.sort();
        while closed.len() >= GENERATIONS - 1 {
            let oldest = closed.remove(0);
            if !oldest.join(EXPORTED).exists() {
                return Ok(false);
            }
            std::fs::remove_dir_all(&oldest)?;
        }
        self.files.clear();
        let stamp = utc_millis(SystemTime::now()).replace(':', "-");
        let to = self.root.with_file_name(format!("{prefix}{stamp}"));
        std::fs::rename(&self.root, &to)?;
        info!("packet_dump: generation closed as {}", to.display());
        self.written = Some(0);
        if let Some(line) = self.session.clone() {
            self.write_session(&line);
        }
        Ok(true)
    }
}

/// The bytes of the files in `dir` and its subfolders (0 when it is not there).
fn folder_size(dir: &Path) -> u64 {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return 0;
    };
    entries
        .filter_map(Result::ok)
        .map(|entry| match entry.metadata() {
            Ok(meta) if meta.is_dir() => folder_size(&entry.path()),
            Ok(meta) => meta.len(),
            Err(_) => 0,
        })
        .sum()
}

/// `at` in RFC 3339, UTC, with milliseconds — `2026-08-10T18:19:22.552Z`, the
/// stamp every dump line and session line starts with and the dump readers
/// parse. The civil date comes from the days since 1970 by Howard Hinnant's
/// `civil_from_days` (public domain), so the dump needs no date crate.
pub(crate) fn utc_millis(at: SystemTime) -> String {
    let since = at.duration_since(UNIX_EPOCH).unwrap_or_default();
    let secs = since.as_secs();
    let (days, rem) = (secs / 86_400, secs % 86_400);
    let z = days + 719_468;
    let era = z / 146_097;
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1_460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let day = doy - (153 * mp + 2) / 5 + 1;
    let month = if mp < 10 { mp + 3 } else { mp - 9 };
    let year = yoe + era * 400 + u64::from(month <= 2);
    format!(
        "{year:04}-{month:02}-{day:02}T{:02}:{:02}:{:02}.{:03}Z",
        rem / 3_600,
        rem / 60 % 60,
        rem % 60,
        since.subsec_millis()
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The stamp is the one chrono wrote (`to_rfc3339_opts(Millis, true)`):
    /// three fraction digits always, `Z`, across a leap day and a year end.
    #[test]
    fn the_stamp_is_rfc3339_utc_with_milliseconds() {
        let at = |ms| utc_millis(UNIX_EPOCH + std::time::Duration::from_millis(ms));
        assert_eq!(at(0), "1970-01-01T00:00:00.000Z");
        assert_eq!(at(1_786_385_962_552), "2026-08-10T18:19:22.552Z");
        assert_eq!(at(1_709_251_199_999), "2024-02-29T23:59:59.999Z");
        assert_eq!(at(951_868_800_000), "2000-03-01T00:00:00.000Z");
        assert_eq!(at(1_767_225_599_001), "2025-12-31T23:59:59.001Z");
    }

    /// `0x2001` (and the login opcodes) travel in both directions, so a shared
    /// per-opcode file would interleave request and response bodies and make
    /// the corpus useless for layout work. Sent packets must land under
    /// `c2s/`, received ones stay at the root where the existing corpus lives.
    #[test]
    fn the_two_directions_never_share_a_file() {
        let root = std::env::temp_dir().join(format!("openroad-dump-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let mut dump = PacketDump {
            root: root.clone(),
            ..Default::default()
        };

        dump.dump(0x2001, &[0xAA], false);
        dump.dump_sent(0x2001, &[0xBB]);

        let received = std::fs::read_to_string(root.join("0x2001.log")).expect("s2c log");
        let sent = std::fs::read_to_string(root.join("c2s").join("0x2001.log")).expect("c2s log");
        assert!(received.trim_end().ends_with(" aa P"), "got {received:?}");
        assert!(sent.trim_end().ends_with(" bb P"), "got {sent:?}");

        std::fs::remove_dir_all(&root).expect("clean up");
    }

    /// The two logins carry the account password: their line stays, their body
    /// never reaches the disk.
    #[test]
    fn a_login_body_is_withheld() {
        let root = std::env::temp_dir().join(format!("openroad-login-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let mut dump = PacketDump {
            root: root.clone(),
            ..Default::default()
        };

        for opcode in [0x6102, 0x6103] {
            dump.dump_sent(opcode, b"secret");
            let log = root.join("c2s").join(format!("{opcode:#06x}.log"));
            let line = std::fs::read_to_string(log).expect("c2s log");
            assert!(line.trim_end().ends_with("Z - P"), "got {line:?}");
        }

        std::fs::remove_dir_all(&root).expect("clean up");
    }

    /// Each connection leaves one line naming its peer, so a frame can be
    /// traced to the server that sent it.
    #[test]
    fn a_session_line_names_the_peer() {
        let root = std::env::temp_dir().join(format!("openroad-dump-ses-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let mut dump = PacketDump {
            root: root.clone(),
            ..Default::default()
        };

        dump.session("peer=127.0.0.1:4011 module=GatewayServer");
        dump.session("peer=127.0.0.1:4012 module=AgentServer");

        let log = std::fs::read_to_string(root.join(SESSIONS_FILE)).expect("sessions log");
        let lines: Vec<&str> = log.lines().collect();
        assert_eq!(lines.len(), 2, "got {log:?}");
        assert!(
            lines[1].contains(" peer=127.0.0.1:4012 module=AgentServer client="),
            "got {:?}",
            lines[1]
        );

        std::fs::remove_dir_all(&root).expect("clean up");
    }

    /// #459: a dump line used to be `<ts> <hex>`, so a padded encrypted body
    /// and a plaintext one of the same length were indistinguishable after the
    /// fact. The flag is the third column — deliberately a suffix, so the
    /// documented `cut -d' ' -f2 | xxd -r -p` recipe and every pre-existing
    /// log line keep working.
    #[test]
    fn each_line_records_the_frames_encryption_bit() {
        let root = std::env::temp_dir().join(format!("openroad-dump-enc-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let mut dump = PacketDump {
            root: root.clone(),
            ..Default::default()
        };

        dump.dump(0x3020, &[0xB5, 0xA8], true);
        dump.dump(0x3020, &[0xB5, 0xA8], false);

        let log = std::fs::read_to_string(root.join("0x3020.log")).expect("s2c log");
        let lines: Vec<&str> = log.lines().collect();
        assert_eq!(lines.len(), 2, "got {log:?}");
        assert!(lines[0].ends_with(" b5a8 E"), "got {:?}", lines[0]);
        assert!(lines[1].ends_with(" b5a8 P"), "got {:?}", lines[1]);
        // The payload stays field 2 for `cut -d' ' -f2`.
        for line in lines {
            assert_eq!(line.split(' ').nth(1), Some("b5a8"), "got {line:?}");
        }

        std::fs::remove_dir_all(&root).expect("clean up");
    }

    /// A dump under `<temp>/<name>/packet_dump` with a generation of `limit`
    /// bytes; the closed generations lie beside it.
    fn bounded(name: &str, limit: u64) -> (PacketDump, PathBuf) {
        let parent = std::env::temp_dir().join(format!("openroad-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&parent);
        std::fs::create_dir_all(&parent).expect("the parent");
        let dump = PacketDump {
            root: parent.join(DUMP_DIR),
            limit,
            ..Default::default()
        };
        (dump, parent)
    }

    fn closed(parent: &Path) -> Vec<PathBuf> {
        let mut closed: Vec<PathBuf> = std::fs::read_dir(parent)
            .unwrap()
            .map(|entry| entry.unwrap().path())
            .filter(|path| {
                path.file_name()
                    .unwrap()
                    .to_string_lossy()
                    .starts_with("packet_dump.")
            })
            .collect();
        closed.sort();
        closed
    }

    /// PLAN M3.10 with a generation of 300 bytes instead of 256 MiB: while
    /// the export marks each closed generation, the dump goes on through
    /// generation after generation and the folder stays under two of them.
    /// A new generation begins with the session line again.
    #[test]
    fn the_folder_stays_under_two_generations() {
        let (mut dump, parent) = bounded("dump-rot", 300);
        dump.session("peer=127.0.0.1:4012 module=AgentServer");
        let (mut rotations, mut lines) = (0, 0);
        for _ in 0..40 {
            dump.dump(0x3020, &[0xB5; 8], false);
            for generation in closed(&parent) {
                if generation.join(EXPORTED).exists() {
                    continue;
                }
                // what the export tool does once the corpus has the generation
                let log = std::fs::read_to_string(generation.join("0x3020.log")).unwrap();
                lines += log.lines().count();
                rotations += 1;
                std::fs::write(generation.join(EXPORTED), "").unwrap();
            }
            assert!(folder_size(&parent) <= 2 * 300, "{}", folder_size(&parent));
        }
        let running = std::fs::read_to_string(dump.root.join("0x3020.log")).unwrap();
        assert!(rotations >= 3, "{rotations}");
        assert_eq!(lines + running.lines().count(), 40, "no line is lost");
        assert_eq!(closed(&parent).len(), 1);
        assert_eq!(dump.dropped(), 0);
        let sessions = std::fs::read_to_string(dump.root.join(SESSIONS_FILE)).unwrap();
        assert!(sessions.contains("module=AgentServer"), "{sessions:?}");

        std::fs::remove_dir_all(&parent).expect("clean up");
    }

    /// A closed generation without the export marker is never deleted: the
    /// dump stops instead and counts what it drops.
    #[test]
    fn an_unexported_generation_stays_and_the_dump_stops() {
        let (mut dump, parent) = bounded("dump-keep", 300);
        for _ in 0..40 {
            dump.dump(0x3020, &[0xB5; 8], false);
        }
        let closed = closed(&parent);
        assert_eq!(closed.len(), 1, "{closed:?}");
        assert!(closed[0].join("0x3020.log").exists());
        assert!(dump.dropped() > 0);
        assert!(folder_size(&dump.root) <= 300);

        std::fs::remove_dir_all(&parent).expect("clean up");
    }
}
