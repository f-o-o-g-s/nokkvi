//! Centralized path management for all application storage.
//!
//! Per-user files split between two XDG basedir roots:
//!
//! - `$XDG_CONFIG_HOME/nokkvi/` (`~/.config/nokkvi/`):
//!   - `config.toml`: server URL, username, theme & visualizer settings (user-editable)
//!   - `themes/`: color-only theme TOML files (built-ins seeded on first run)
//!   - `sfx/`: user-customizable sound effects (WAV files, seeded from bundled defaults)
//!
//! - `$XDG_STATE_HOME/nokkvi/` (`~/.local/state/nokkvi/`):
//!   - `app.redb`: unified persistence (session tokens, queue state, settings, hotkeys)
//!   - `nokkvi.log`: file log (truncated on every launch)
//!
//! Artwork is fetched on demand from the Navidrome server — there is no client-side
//! cache directory.
//!
//! A test build keeps all of it under a per-process temp root instead
//! ([`TEST_DIRS`]), so the suite never touches the files of whoever runs it.

use std::{
    collections::{HashMap, hash_map::DefaultHasher},
    hash::{Hash, Hasher},
    path::{Path, PathBuf},
    sync::{
        OnceLock,
        atomic::{AtomicUsize, Ordering},
    },
    time::{Duration, Instant},
};

use anyhow::{Context, Result};
use parking_lot::Mutex;

const APP_NAME: &str = "nokkvi";

/// Whether this build keeps every app dir (config, state, data, cache) under a
/// per-process temp root instead of the user's real XDG dirs.
///
/// True in test builds only: this crate's own tests (`cfg(test)`), and the UI
/// crate's, whose dev-dependency turns on the `hermetic-test-dirs` feature.
/// The suite used to read the runner's `config.debug.toml` and write it back
/// (it dropped `[views]` and `[hotkeys]` and stripped `[settings]` values on
/// every run) and to open the real `app.redb`.
///
/// Never true in a release build, whatever the features say, and the app's
/// `main` refuses to start when it is: only a test harness may run this way.
pub const TEST_DIRS: bool = cfg!(any(
    test,
    all(feature = "hermetic-test-dirs", debug_assertions)
));

/// The per-user roots the app dirs hang off.
#[derive(Clone, Copy)]
enum Root {
    Config,
    State,
    Data,
    Cache,
}

/// One of the per-user roots: from the XDG Base Directory Specification
/// (through `directories`), or under the test root in a test build
/// ([`TEST_DIRS`]), laid out like a home dir so a path still reads
/// `.config/nokkvi`, `.local/state/nokkvi`, ...
fn root_dir(root: Root) -> Result<PathBuf> {
    if TEST_DIRS {
        return Ok(test_dirs::root().join(match root {
            Root::Config => ".config",
            Root::State => ".local/state",
            Root::Data => ".local/share",
            Root::Cache => ".cache",
        }));
    }
    let base_dirs = directories::BaseDirs::new()
        .ok_or_else(|| anyhow::anyhow!("Could not find home directory"))?;
    Ok(match root {
        Root::Config => base_dirs.config_dir(),
        // A platform with no state dir (`directories` has one only on Linux)
        // falls back to the local data dir.
        Root::State => base_dirs
            .state_dir()
            .unwrap_or_else(|| base_dirs.data_local_dir()),
        Root::Data => base_dirs.data_dir(),
        Root::Cache => base_dirs.cache_dir(),
    }
    .to_path_buf())
}

/// The per-process temp root test builds keep their app dirs under. Compiled
/// into every build so both halves of [`root_dir`] are always checked; only
/// reached when [`TEST_DIRS`] is true.
mod test_dirs {
    use std::{
        path::{Path, PathBuf},
        sync::OnceLock,
        time::{Duration, SystemTime},
    };

    /// `<temp dir>/nokkvi-test-<pid>`: one per test process, so two suites
    /// running at once never share a config file or a database.
    const PREFIX: &str = "nokkvi-test-";

    /// Where no pid can be probed, a leftover root this old is dead: no test
    /// process runs for hours.
    const STALE_AFTER: Duration = Duration::from_secs(6 * 60 * 60);

    /// This process's root, empty on first use. Leftovers of finished test
    /// processes are removed on the way: nothing runs at exit to do it.
    pub(super) fn root() -> &'static Path {
        static ROOT: OnceLock<PathBuf> = OnceLock::new();
        ROOT.get_or_init(|| {
            let tmp = std::env::temp_dir();
            remove_dead_roots(&tmp);
            let root = tmp.join(format!("{PREFIX}{}", std::process::id()));
            // A leftover under this very pid (the pid was reused): start empty.
            remove_root(&root);
            root
        })
    }

    fn remove_dead_roots(tmp: &Path) {
        let Ok(entries) = std::fs::read_dir(tmp) else {
            return;
        };
        for entry in entries.flatten() {
            let name = entry.file_name();
            let Some(pid) = name
                .to_str()
                .and_then(|name| name.strip_prefix(PREFIX))
                .and_then(|pid| pid.parse::<u32>().ok())
            else {
                continue;
            };
            if pid != std::process::id() && owner_is_gone(pid, &entry.path()) {
                remove_root(&entry.path());
            }
        }
    }

    /// Linux asks procfs whether the pid still runs; elsewhere the root's age
    /// decides.
    fn owner_is_gone(pid: u32, root: &Path) -> bool {
        if cfg!(target_os = "linux") {
            return !Path::new(&format!("/proc/{pid}")).exists();
        }
        root.metadata()
            .and_then(|meta| meta.modified())
            .ok()
            .and_then(|modified| SystemTime::now().duration_since(modified).ok())
            .is_some_and(|age| age > STALE_AFTER)
    }

    /// Best effort: another test process may be removing the same leftover.
    fn remove_root(root: &Path) {
        if let Err(e) = std::fs::remove_dir_all(root)
            && e.kind() != std::io::ErrorKind::NotFound
        {
            tracing::debug!("could not remove the test dir {}: {e}", root.display());
        }
    }
}

/// Config filename. Debug builds use a separate file so `cargo run` against a
/// dev build doesn't clobber the user's real `config.toml` (server creds,
/// theme, hotkeys, etc.).
#[cfg(debug_assertions)]
const CONFIG_FILENAME: &str = "config.debug.toml";
#[cfg(not(debug_assertions))]
const CONFIG_FILENAME: &str = "config.toml";

/// Guards the legacy `~/.config/nokkvi/` → `~/.local/state/nokkvi/` migration
/// so it runs at most once per process. The migration is invoked explicitly
/// from `main` after tracing is initialised — earlier callers (notably the
/// tracing init itself, via `get_log_path`) would lose their log output to a
/// not-yet-registered subscriber.
static MIGRATION_DONE: OnceLock<()> = OnceLock::new();

/// How long an internal-write record remains valid for self-write suppression.
/// A config-watcher event that matches a recorded `(path, content-hash)` inside
/// this window is treated as the app's own write and ignored; anything older or
/// non-matching is a genuine external edit and reloads.
const SUPPRESSION_WINDOW: Duration = Duration::from_millis(500);

/// One recorded internal write: the content hash of the bytes that were written
/// and the monotonic instant at which the write landed. `recorded_at` uses
/// `Instant` (not wall-clock) so `elapsed()` is saturating and a backward OS
/// clock step (NTP, suspend/resume, manual change) can never underflow the
/// window comparison.
#[derive(Clone, Copy)]
struct WriteRecord {
    content_hash: u64,
    recorded_at: Instant,
}

/// Per-path registry of the app's own recent config/theme writes, keyed by the
/// normalized file path. Replaces the former single process-global wall-clock
/// timestamp: identity-based suppression (exact path + content hash, within a
/// monotonic recency window) lets a genuine external edit reload even when it
/// lands inside the time shadow of an unrelated internal write, while still
/// ignoring true self-writes that would otherwise trigger a hot-reload
/// feedback loop.
static INTERNAL_WRITES: Mutex<Option<HashMap<PathBuf, WriteRecord>>> = Mutex::new(None);

/// Hash arbitrary bytes with the std `DefaultHasher`. Config/theme files are
/// small, so hashing the full contents is cheap and precisely distinguishes
/// "the exact bytes we wrote" from "a different external edit".
pub fn hash_config_bytes(bytes: &[u8]) -> u64 {
    let mut hasher = DefaultHasher::new();
    bytes.hash(&mut hasher);
    hasher.finish()
}

/// Normalize a path for registry keying so the record side (`write_atomic`,
/// raw paths) and the check side (`poll_changes`, which receives canonicalized
/// config paths and raw inotify theme paths) reconcile. `canonicalize` resolves
/// symlinks the same way inotify does. A file that is not there (not created
/// yet, or renamed away) is keyed by its canonical directory and its name; when
/// even the directory can't be resolved, by the path as given, so a missing
/// canonical form does not silently disable suppression.
fn normalize_path(path: &Path) -> PathBuf {
    path.canonicalize().unwrap_or_else(|_| {
        // A file not there yet: its directory may still be a link (the
        // owner's config directory is), and the key must be the one the file
        // gets once it exists.
        match (path.parent().map(Path::canonicalize), path.file_name()) {
            (Some(Ok(parent)), Some(name)) => parent.join(name),
            _ => path.to_path_buf(),
        }
    })
}

/// Record that the app itself just wrote `content` to `path`. Called from
/// `write_atomic` after the temp file is renamed into place, using the exact
/// bytes written (never a re-read) so an external edit landing between write
/// and read cannot be mistaken for the self-write.
pub fn record_internal_write(path: &Path, content: &str) {
    let record = WriteRecord {
        content_hash: hash_config_bytes(content.as_bytes()),
        recorded_at: Instant::now(),
    };
    let mut guard = INTERNAL_WRITES.lock();
    let map = guard.get_or_insert_with(HashMap::new);
    // Opportunistically evict stale entries so the map stays bounded to the
    // handful of config/theme files written in any 500ms window.
    map.retain(|_, rec| rec.recorded_at.elapsed() < SUPPRESSION_WINDOW);
    map.insert(normalize_path(path), record);
}

/// Returns `true` only when the registry holds an entry for `path` whose stored
/// content hash equals `content_hash` AND was recorded within the monotonic
/// suppression window. Any mismatch (unknown path, different content, or a stale
/// record) returns `false` so the change is treated as a genuine external edit
/// and reloads — the fail-toward-showing-the-user's-edit direction.
pub fn was_internal_write(path: &Path, content_hash: u64) -> bool {
    let key = normalize_path(path);
    let mut guard = INTERNAL_WRITES.lock();
    let Some(map) = guard.as_mut() else {
        return false;
    };
    // Evict stale entries opportunistically on the read side too.
    map.retain(|_, rec| rec.recorded_at.elapsed() < SUPPRESSION_WINDOW);
    match map.get(&key) {
        Some(rec) => {
            rec.content_hash == content_hash && rec.recorded_at.elapsed() < SUPPRESSION_WINDOW
        }
        None => false,
    }
}

/// The content of each settings file as the settings in memory last matched
/// it: what the loader last read ([`record_loaded`]) or the app last wrote over
/// content it had loaded. A file that reads differently holds an edit from
/// outside that memory has not taken in yet (the watcher polls, and its reload
/// is a task), so a write of what memory holds would put the old values back
/// over it, and the watcher would then take the file for the app's own and
/// never reload (the owner, 2026-12-10: a script's edit followed 0-100 ms
/// later by a layout save lost the edit every time).
///
/// `None` for a file the loader could not read ([`record_unreadable`]): memory
/// matches nothing it can hold.
///
/// Only files a loader registers are tracked: a theme file has no entry, and
/// writes to it go on as before.
static LOADED: Mutex<Option<HashMap<PathBuf, Option<u64>>>> = Mutex::new(None);

/// The settings loader has just read `content` from `path` (empty for a file
/// that does not exist) and is about to put it in memory.
pub fn record_loaded(path: &Path, content: &str) {
    LOADED.lock().get_or_insert_with(HashMap::new).insert(
        normalize_path(path),
        Some(hash_config_bytes(content.as_bytes())),
    );
}

/// The settings loader could not read `path`, or not as TOML: memory holds
/// none of it, so the file the user makes of it is an edit from outside until
/// a load has read that.
pub fn record_unreadable(path: &Path) {
    LOADED
        .lock()
        .get_or_insert_with(HashMap::new)
        .insert(normalize_path(path), None);
}

/// Whether `content`, just read from `path`, holds an edit from outside that
/// the settings in memory have not loaded. False for a file no loader tracks.
fn holds_unloaded_edit(path: &Path, content: &str) -> bool {
    LOADED
        .lock()
        .as_ref()
        .and_then(|map| map.get(&normalize_path(path)))
        .is_some_and(|loaded| *loaded != Some(hash_config_bytes(content.as_bytes())))
}

/// The app wrote `content` over content it had loaded: memory matches it.
fn record_loaded_if_tracked(path: &Path, content: &str) {
    if let Some(loaded) = LOADED
        .lock()
        .as_mut()
        .and_then(|map| map.get_mut(&normalize_path(path)))
    {
        *loaded = Some(hash_config_bytes(content.as_bytes()));
    }
}

/// Monotonic counter used to build unique temp-file names for `write_atomic`.
/// A fixed temp suffix (e.g. `"config.toml.tmp"`) would race when two writers
/// land on the same path concurrently — the counter eliminates collisions
/// without forcing a global write lock.
static TEMP_WRITE_ID: AtomicUsize = AtomicUsize::new(0);

/// Serializes any test that observes / mutates the global internal-write
/// registry (`INTERNAL_WRITES`). Lives at module scope (not inside `mod tests`)
/// so behavioral tests in sibling modules (`credentials`, `services::theme_loader`)
/// can take the same lock and avoid racing each other's registry assertions
/// under parallel `cargo test`. `parking_lot::Mutex` is used so a test panic
/// doesn't poison the lock and cascade-fail the group — same precedent as
/// `src/widgets/boat_tests.rs::THEME_MUTATION_LOCK`.
#[cfg(test)]
pub(crate) static INTERNAL_WRITE_TEST_LOCK: parking_lot::Mutex<()> = parking_lot::Mutex::new(());

/// Atomically write `content` to `path`, suppressing the config-watcher's
/// feedback event. Uses a per-write counter-suffixed temp name to avoid
/// collisions under concurrent writers.
///
/// All production writes to `~/.config/nokkvi/` must route through this
/// helper so the internal-write registry is reliably recorded — bypassing it
/// re-introduces the spurious-reload class the registry exists to close.
pub fn write_atomic(path: &Path, content: &str) -> Result<()> {
    write_renamed(path, content)?;

    // Record AFTER the rename lands, using the exact content written, so the
    // watcher can identity-match its own write and suppress the spurious reload.
    record_internal_write(path, content);
    record_loaded_if_tracked(path, content);

    tracing::debug!(" [ATOMIC WRITE] Atomic write to {}", path.display());
    Ok(())
}

/// Write `content` to `path` through a temp file and a rename, recording
/// nothing: the watcher takes the change for one from outside and reloads.
fn write_renamed(path: &Path, content: &str) -> Result<()> {
    let id = TEMP_WRITE_ID.fetch_add(1, Ordering::Relaxed);
    let temp_name = format!(
        "{}.{}.tmp",
        path.file_name().unwrap_or_default().to_string_lossy(),
        id
    );
    let temp_path = path.with_file_name(temp_name);

    std::fs::write(&temp_path, content)
        .with_context(|| format!("Failed to write temp file: {}", temp_path.display()))?;

    std::fs::rename(&temp_path, path)
        .with_context(|| format!("Failed to rename temp file to: {}", path.display()))
}

// =============================================================================
// Read-edit-write skeleton
//
// Every surgical edit of a TOML file under `~/.config/nokkvi/` goes through
// one of the two entry points below. They fail loudly: a read error or a
// parse error returns `Err` before anything is written, so a typo in the file
// (or a stray non-UTF-8 byte) can never be "repaired" by rewriting it with
// only the keys the current edit touches.
//
// The two entry points deliberately keep separate missing-file policies — do
// NOT unify them: config.toml writers start from an empty document (the write
// creates the file), while theme writers must error on a missing file
// (silently creating one would mask a broken `theme = "name"` pointer). Path
// resolution stays AT THE CALL SITE (`get_config_path()` vs the active theme
// path) so config-vs-theme routing remains visible at every caller.
// =============================================================================

/// Read-edit-write for config.toml: parse `path` as a `toml_edit` document
/// (comments and layout survive), apply `f`, and write the result back
/// through [`write_atomic`] so the config watcher suppresses its own echo.
///
/// A missing file starts from an empty document. A read error, a parse error,
/// or an `Err` from `f` aborts before anything is written.
pub fn edit_config_doc(
    path: &Path,
    f: impl FnOnce(&mut toml_edit::DocumentMut) -> Result<()>,
) -> Result<()> {
    edit_toml_file(path, true, |doc, _| f(doc))
}

/// [`edit_config_doc`] for an edit that writes what memory holds rather than
/// one value: `f` is also told whether the file holds an edit from outside
/// that memory has not loaded ([`LOADED`]), which it must then leave standing
/// wherever the app itself changed nothing.
pub fn edit_config_doc_from_memory(
    path: &Path,
    f: impl FnOnce(&mut toml_edit::DocumentMut, bool) -> Result<()>,
) -> Result<()> {
    edit_toml_file(path, true, f)
}

/// Read-edit-write for targets that must already exist (the active theme
/// file): same contract as [`edit_config_doc`], except a missing file is an
/// error rather than a fresh document.
pub fn edit_existing_config_doc(
    path: &Path,
    f: impl FnOnce(&mut toml_edit::DocumentMut) -> Result<()>,
) -> Result<()> {
    edit_toml_file(path, false, |doc, _| f(doc))
}

fn edit_toml_file(
    path: &Path,
    missing_starts_empty: bool,
    f: impl FnOnce(&mut toml_edit::DocumentMut, bool) -> Result<()>,
) -> Result<()> {
    let content = match std::fs::read_to_string(path) {
        Ok(content) => content,
        Err(e) if missing_starts_empty && e.kind() == std::io::ErrorKind::NotFound => String::new(),
        Err(e) => return Err(e).with_context(|| format!("Failed to read {}", path.display())),
    };
    let unloaded_edit = holds_unloaded_edit(path, &content);
    let mut doc: toml_edit::DocumentMut = content
        .parse()
        .with_context(|| format!("Failed to parse {} as TOML", path.display()))?;
    f(&mut doc, unloaded_edit)?;
    if unloaded_edit {
        // The file now holds the outside edit and the app's: memory holds
        // only the app's. Left unrecorded, the write is the watcher's cue to
        // reload, and the file stays "edited from outside" for every write
        // until that reload has run.
        tracing::debug!(
            " [ATOMIC WRITE] {} was edited from outside; writing over it for the watcher to reload",
            path.display()
        );
        return write_renamed(path, &doc.to_string());
    }
    write_atomic(path, &doc.to_string())
}

/// Get the configuration directory (`~/.config/nokkvi`).
///
/// Holds user-editable configuration: `config.toml`, `themes/`, `sfx/`.
pub(crate) fn get_app_dir() -> Result<PathBuf> {
    let app_dir = root_dir(Root::Config)?.join(APP_NAME);

    if !app_dir.exists() {
        std::fs::create_dir_all(&app_dir).context(format!(
            "Failed to create app directory: {}",
            app_dir.display()
        ))?;
    }

    Ok(app_dir)
}

/// Get the state directory (`~/.local/state/nokkvi`).
///
/// Holds runtime state and logs that aren't user-editable configuration:
/// `app.redb`, `nokkvi.log`. Per the XDG Base Directory Specification,
/// `$XDG_STATE_HOME` is the right home for this kind of persisted-but-not-
/// portable data.
pub(crate) fn get_state_dir() -> Result<PathBuf> {
    let state_dir = root_dir(Root::State)?.join(APP_NAME);

    if !state_dir.exists() {
        std::fs::create_dir_all(&state_dir).context(format!(
            "Failed to create state directory: {}",
            state_dir.display()
        ))?;
    }

    Ok(state_dir)
}

/// Get the data directory (`~/.local/share/nokkvi`).
///
/// Holds larger, non-portable client-side data (the lyrics store). Per the XDG
/// Base Directory Specification this is `$XDG_DATA_HOME`, distinct from config
/// (`~/.config`) and state (`~/.local/state`).
pub(crate) fn get_data_dir() -> Result<PathBuf> {
    let data_dir = root_dir(Root::Data)?.join(APP_NAME);

    if !data_dir.exists() {
        std::fs::create_dir_all(&data_dir).context(format!(
            "Failed to create data directory: {}",
            data_dir.display()
        ))?;
    }

    Ok(data_dir)
}

/// Get the lyrics store directory (`~/.local/share/nokkvi/lyrics`).
///
/// A standalone `.lrc` corpus plus fetched-lyrics cache, matched to playing
/// tracks by their internal tags. Kept out of the music library so album
/// folders stay clean.
pub fn get_lyrics_dir() -> Result<PathBuf> {
    let lyrics_dir = get_data_dir()?.join("lyrics");

    if !lyrics_dir.exists() {
        std::fs::create_dir_all(&lyrics_dir).context(format!(
            "Failed to create lyrics directory: {}",
            lyrics_dir.display()
        ))?;
    }

    Ok(lyrics_dir)
}

/// Get the cache directory (`~/.cache/nokkvi`).
///
/// Holds data nokkvi can always rebuild: the Waveform seek bar's per-song
/// envelopes and the AutoEq downloads. Per the XDG Base Directory
/// Specification this is `$XDG_CACHE_HOME`; deleting it costs only a re-scan
/// or a download.
pub fn get_cache_dir() -> Result<PathBuf> {
    Ok(root_dir(Root::Cache)?.join(APP_NAME))
}

/// Get the AutoEq cache directory (`~/.cache/nokkvi/autoeq`): the headphone
/// list and the profiles picked from it (`services::autoeq`). Not created
/// here; the first write creates it.
pub fn get_autoeq_dir() -> Result<PathBuf> {
    Ok(get_cache_dir()?.join("autoeq"))
}

/// Get the listening history's directory (`~/.cache/nokkvi/history`): one kept
/// play log per account (`services::history_store`). Not created here; the
/// first write creates it.
pub fn get_history_dir() -> Result<PathBuf> {
    Ok(get_cache_dir()?.join("history"))
}

/// Get the credentials config file path (`~/.config/nokkvi/config.toml`,
/// or `config.debug.toml` in debug builds — see `CONFIG_FILENAME`).
pub fn get_config_path() -> Result<PathBuf> {
    Ok(get_app_dir()?.join(CONFIG_FILENAME))
}

/// Get the unified app database path (`~/.local/state/nokkvi/app.redb`).
///
/// Both QueueManager and SettingsManager share this single database file
/// via a cloneable `StateStorage` backed by `Arc<Database>`.
pub fn get_app_db_path() -> Result<PathBuf> {
    Ok(get_state_dir()?.join("app.redb"))
}

/// Get the file log path (`~/.local/state/nokkvi/nokkvi.log`).
///
/// Truncated on every launch. Captures full debug context for bug reports
/// regardless of how the app was launched (terminal, .desktop file, hotkey).
pub fn get_log_path() -> Result<PathBuf> {
    Ok(get_state_dir()?.join("nokkvi.log"))
}

/// Get the sound effects directory (`~/.config/nokkvi/sfx`).
///
/// Users can customize sounds by placing WAV files here.
/// On first run, bundled defaults are seeded into this directory.
pub fn get_sfx_dir() -> Result<PathBuf> {
    let sfx_dir = get_app_dir()?.join("sfx");

    if !sfx_dir.exists() {
        std::fs::create_dir_all(&sfx_dir).context(format!(
            "Failed to create sfx directory: {}",
            sfx_dir.display()
        ))?;
    }

    Ok(sfx_dir)
}

/// MilkDrop curation filename. Debug builds use a separate file, as with
/// `config.debug.toml`, so a dev `cargo run` never rewrites the real one.
#[cfg(debug_assertions)]
const MILKDROP_CURATION_FILENAME: &str = "curation.debug.toml";
#[cfg(not(debug_assertions))]
const MILKDROP_CURATION_FILENAME: &str = "curation.toml";

/// The user's MilkDrop directory (`~/.config/nokkvi/milkdrop`): extra `*.json`
/// presets (a same-named file shadows a bundled preset) and the curation file.
/// Not created here; the first curation save creates it.
pub fn get_milkdrop_dir() -> Result<PathBuf> {
    Ok(get_app_dir()?.join("milkdrop"))
}

/// Hidden + favorite MilkDrop presets (`~/.config/nokkvi/milkdrop/curation.toml`).
pub fn get_milkdrop_curation_path() -> Result<PathBuf> {
    Ok(get_milkdrop_dir()?.join(MILKDROP_CURATION_FILENAME))
}

/// Get the themes directory (`~/.config/nokkvi/themes`).
///
/// Contains color-only theme TOML files. Built-in themes are seeded
/// here on first run; users can edit in-place or add custom themes.
pub fn get_themes_dir() -> Result<PathBuf> {
    let themes_dir = get_app_dir()?.join("themes");

    if !themes_dir.exists() {
        std::fs::create_dir_all(&themes_dir).context(format!(
            "Failed to create themes directory: {}",
            themes_dir.display()
        ))?;
    }

    Ok(themes_dir)
}

/// One-time migration from the legacy "everything under ~/.config/nokkvi/"
/// layout to the XDG-compliant split layout. OnceLock-guarded internally,
/// so repeat calls in the same process are cheap no-ops.
///
/// Call this from `main` after tracing is initialised so the migration's log
/// output is visible. (Calling it during tracing init would lose the output
/// because the subscriber isn't registered yet.)
///
/// Behavior:
/// - If `~/.config/nokkvi/app.redb` exists and the new location does not,
///   move it via `rename` (cross-filesystem fallback to copy + remove).
/// - If both locations have an `app.redb`, prefer the new one and warn —
///   the old file is left in place so the user can inspect / delete it.
/// - If `~/.config/nokkvi/nokkvi.log` exists, delete it. The log is
///   truncated on every launch, so a stale orphan in the config dir
///   has no value.
pub fn migrate_to_state_dir() {
    if MIGRATION_DONE.set(()).is_err() {
        return;
    }

    let Ok(config_dir) = get_app_dir() else {
        return;
    };
    let Ok(state_dir) = get_state_dir() else {
        return;
    };
    migrate_between(&config_dir, &state_dir);
}

/// Whether two paths name one folder: equal as written, or equal once
/// symlinks are resolved. A path that can't be resolved counts as its own
/// folder.
fn same_dir(a: &Path, b: &Path) -> bool {
    a == b
        || matches!(
            (std::fs::canonicalize(a), std::fs::canonicalize(b)),
            (Ok(a), Ok(b)) if a == b
        )
}

/// The body of [`migrate_to_state_dir`], on explicit dirs so a test can run it
/// on scratch ones.
fn migrate_between(config_dir: &Path, state_dir: &Path) {
    // One dir for both (XDG_CONFIG_HOME and XDG_STATE_HOME pointed at the same
    // folder, one symlinked to the other, or a platform with no state dir):
    // nothing to move, and the "old" log is the one this launch already opened.
    if same_dir(config_dir, state_dir) {
        return;
    }
    let old_db = config_dir.join("app.redb");
    let new_db = state_dir.join("app.redb");
    if old_db.exists() {
        if new_db.exists() {
            tracing::warn!(
                target: "nokkvi::migration",
                " [migration] app.redb exists in both {} and {} — using the new location, leaving the old file in place for manual cleanup",
                old_db.display(),
                new_db.display()
            );
        } else {
            match std::fs::rename(&old_db, &new_db) {
                Ok(()) => tracing::info!(
                    target: "nokkvi::migration",
                    " [migration] moved app.redb {} → {}",
                    old_db.display(),
                    new_db.display()
                ),
                Err(e) => {
                    tracing::debug!(
                        " [migration] rename failed ({e}), falling back to copy + remove"
                    );
                    if let Err(e) = std::fs::copy(&old_db, &new_db) {
                        tracing::warn!(
                            target: "nokkvi::migration",
                            " [migration] failed to copy {} → {}: {e}",
                            old_db.display(),
                            new_db.display()
                        );
                    } else if let Err(e) = std::fs::remove_file(&old_db) {
                        tracing::warn!(
                            target: "nokkvi::migration",
                            " [migration] copied app.redb but failed to remove old {}: {e}",
                            old_db.display()
                        );
                    } else {
                        tracing::info!(
                            target: "nokkvi::migration",
                            " [migration] moved app.redb {} → {} (copy fallback)",
                            old_db.display(),
                            new_db.display()
                        );
                    }
                }
            }
        }
    }

    let old_log = config_dir.join("nokkvi.log");
    if old_log.exists() {
        match std::fs::remove_file(&old_log) {
            Ok(()) => tracing::info!(
                target: "nokkvi::migration",
                " [migration] removed orphaned log file {}",
                old_log.display()
            ),
            Err(e) => tracing::debug!(
                " [migration] failed to remove orphaned log {}: {e}",
                old_log.display()
            ),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_migration_keeps_everything_when_config_and_state_share_a_dir() {
        // XDG_CONFIG_HOME and XDG_STATE_HOME pointed at one folder: the "old"
        // log is the live one, opened before the migration runs.
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join("app.redb"), b"db").unwrap();
        std::fs::write(dir.path().join("nokkvi.log"), b"log").unwrap();
        migrate_between(dir.path(), dir.path());
        assert!(
            dir.path().join("nokkvi.log").exists(),
            "the live log was deleted"
        );
        assert!(dir.path().join("app.redb").exists());
    }

    #[test]
    fn the_migration_keeps_the_log_when_the_state_dir_links_to_the_config_dir() {
        // `~/.local/state/nokkvi` symlinked to `~/.config/nokkvi`: two paths,
        // one folder, so the "old" log is again the live one.
        let root = tempfile::tempdir().unwrap();
        let config = root.path().join("config");
        std::fs::create_dir(&config).unwrap();
        let state = root.path().join("state");
        std::os::unix::fs::symlink(&config, &state).unwrap();
        std::fs::write(config.join("app.redb"), b"db").unwrap();
        std::fs::write(config.join("nokkvi.log"), b"log").unwrap();
        migrate_between(&config, &state);
        assert!(
            config.join("nokkvi.log").exists(),
            "the live log was deleted"
        );
        assert!(config.join("app.redb").exists());
    }

    #[test]
    fn the_migration_moves_the_db_and_drops_the_old_log() {
        let config = tempfile::tempdir().unwrap();
        let state = tempfile::tempdir().unwrap();
        std::fs::write(config.path().join("app.redb"), b"db").unwrap();
        std::fs::write(config.path().join("nokkvi.log"), b"log").unwrap();
        migrate_between(config.path(), state.path());
        assert!(!config.path().join("app.redb").exists());
        assert!(state.path().join("app.redb").exists());
        assert!(!config.path().join("nokkvi.log").exists());
    }

    #[test]
    fn every_app_dir_sits_under_this_process_temp_root() {
        const { assert!(TEST_DIRS) };
        let root = std::env::temp_dir().join(format!("nokkvi-test-{}", std::process::id()));
        for dir in [
            get_app_dir().unwrap(),
            get_state_dir().unwrap(),
            get_data_dir().unwrap(),
            get_cache_dir().unwrap(),
            get_autoeq_dir().unwrap(),
        ] {
            assert!(
                dir.starts_with(&root),
                "{} is outside {}",
                dir.display(),
                root.display()
            );
        }
        assert!(get_config_path().unwrap().starts_with(&root));
        assert!(get_app_db_path().unwrap().starts_with(&root));
    }

    #[test]
    fn test_config_paths_under_config_dir() {
        let app_dir = get_app_dir().unwrap();
        assert!(app_dir.to_string_lossy().contains(".config/nokkvi"));

        let config_path = get_config_path().unwrap();
        assert!(config_path.starts_with(&app_dir));
    }

    #[test]
    fn test_state_paths_under_state_dir() {
        let state_dir = get_state_dir().unwrap();
        assert!(state_dir.to_string_lossy().contains(".local/state/nokkvi"));

        let db_path = get_app_db_path().unwrap();
        assert!(db_path.starts_with(&state_dir));

        let log_path = get_log_path().unwrap();
        assert!(log_path.starts_with(&state_dir));
    }

    // ══════════════════════════════════════════════════════════════════
    //  write_atomic — the consolidated config-write helper
    // ══════════════════════════════════════════════════════════════════

    #[test]
    fn test_write_atomic_happy_path() {
        let dir = tempfile::TempDir::new().unwrap();
        let path = dir.path().join("config.toml");
        write_atomic(&path, "key = \"value\"\n").unwrap();

        let content = std::fs::read_to_string(&path).unwrap();
        assert_eq!(content, "key = \"value\"\n");

        // No leftover *.tmp files in the directory
        let leftovers: Vec<_> = std::fs::read_dir(dir.path())
            .unwrap()
            .filter_map(|e| e.ok())
            .filter(|e| {
                e.path()
                    .extension()
                    .and_then(|s| s.to_str())
                    .is_some_and(|s| s == "tmp")
            })
            .collect();
        assert!(
            leftovers.is_empty(),
            "expected no leftover .tmp files, got: {leftovers:?}"
        );
    }

    #[test]
    fn test_write_atomic_records_internal_write() {
        let _guard = super::INTERNAL_WRITE_TEST_LOCK.lock();

        let dir = tempfile::TempDir::new().unwrap();
        let path = dir.path().join("config.toml");

        let content = "k = 1\n";
        write_atomic(&path, content).unwrap();

        // After the atomic write, the registry must identity-match the exact
        // bytes at the exact (canonicalized) path so the watcher suppresses
        // its own write instead of looping a spurious reload.
        assert!(
            was_internal_write(&path, hash_config_bytes(content.as_bytes())),
            "write_atomic must record the (path, content-hash) so was_internal_write matches"
        );
    }

    // ══════════════════════════════════════════════════════════════════
    //  Internal-write suppression registry (N11 + N12)
    // ══════════════════════════════════════════════════════════════════

    #[test]
    fn was_internal_write_true_only_for_matching_path_and_hash() {
        let _guard = super::INTERNAL_WRITE_TEST_LOCK.lock();

        let dir = tempfile::TempDir::new().unwrap();
        let path = dir.path().join("config.toml");
        let content = "theme = \"everforest\"\n";
        // Create the file so canonicalize() resolves the same on record + check.
        std::fs::write(&path, content).unwrap();

        record_internal_write(&path, content);

        // Exact self-write: matching path + matching content hash.
        assert!(
            was_internal_write(&path, hash_config_bytes(content.as_bytes())),
            "exact (path, content-hash) self-write must be recognized"
        );
    }

    #[test]
    fn external_edit_to_unwritten_path_is_not_suppressed() {
        let _guard = super::INTERNAL_WRITE_TEST_LOCK.lock();

        let dir = tempfile::TempDir::new().unwrap();
        let path_a = dir.path().join("config.toml");
        let path_b = dir.path().join("themes").join("custom.toml");
        std::fs::create_dir_all(path_b.parent().unwrap()).unwrap();
        let content_a = "a = 1\n";
        std::fs::write(&path_a, content_a).unwrap();
        std::fs::write(&path_b, "b = 1\n").unwrap();

        record_internal_write(&path_a, content_a);

        let hash_a = hash_config_bytes(content_a.as_bytes());
        let hash_other = hash_config_bytes(b"a = 2\n");
        let hash_b = hash_config_bytes(b"b = 1\n");

        // A different path is never a self-write of path_a — even inside the
        // 500ms window of path_a's internal write (the N12 lost-update fix).
        assert!(
            !was_internal_write(&path_b, hash_b),
            "an external edit to a DIFFERENT path must not be suppressed"
        );
        // The SAME path with DIFFERENT content (external re-edit of the file we
        // just wrote) must not be suppressed either.
        assert!(
            !was_internal_write(&path_a, hash_other),
            "an external edit to the same path with different content must not be suppressed"
        );
        // Sanity: the exact self-write still matches.
        assert!(
            was_internal_write(&path_a, hash_a),
            "the exact self-write must still be recognized"
        );
    }

    #[test]
    fn suppression_window_uses_saturating_math() {
        let _guard = super::INTERNAL_WRITE_TEST_LOCK.lock();

        let dir = tempfile::TempDir::new().unwrap();
        let path = dir.path().join("config.toml");
        let content = "k = 1\n";
        std::fs::write(&path, content).unwrap();

        // Record an internal write, then immediately check. The registry's
        // recency uses Instant::elapsed (saturating), so no wall-clock skew —
        // forward OR backward — can underflow the comparison and leak the
        // self-write through as a spurious reload. This is the N11 fail-closed
        // guarantee expressed structurally: a fresh record always suppresses.
        record_internal_write(&path, content);
        assert!(
            was_internal_write(&path, hash_config_bytes(content.as_bytes())),
            "a freshly recorded internal write must always be suppressed; \
             Instant::elapsed cannot underflow on a backward OS clock step"
        );
    }

    #[test]
    fn test_write_atomic_no_temp_collision() {
        // 20 threads write concurrently to the same path. The counter-suffixed
        // temp name must prevent collisions; the final file must hold one of
        // the writes' content; no temp files may be left behind.
        let dir = tempfile::TempDir::new().unwrap();
        let path = dir.path().join("config.toml");

        let mut handles = vec![];
        for i in 0..20 {
            let p = path.clone();
            handles.push(std::thread::spawn(move || {
                let content = format!("thread_val = {i}\n");
                let _ = write_atomic(&p, &content);
            }));
        }

        for h in handles {
            let _ = h.join();
        }

        let content = std::fs::read_to_string(&path).expect("final file must exist");
        assert!(
            content.starts_with("thread_val = "),
            "file must hold one writer's content, got: {content:?}"
        );

        let leftovers: Vec<_> = std::fs::read_dir(dir.path())
            .unwrap()
            .filter_map(|e| e.ok())
            .filter(|e| {
                e.path()
                    .extension()
                    .and_then(|s| s.to_str())
                    .is_some_and(|s| s == "tmp")
            })
            .collect();
        assert!(
            leftovers.is_empty(),
            "expected no leftover .tmp files after concurrent writes, got: {leftovers:?}"
        );
    }

    #[test]
    fn test_write_atomic_overwrites_existing() {
        let dir = tempfile::TempDir::new().unwrap();
        let path = dir.path().join("config.toml");

        write_atomic(&path, "first = true\n").unwrap();
        assert_eq!(
            std::fs::read_to_string(&path).unwrap(),
            "first = true\n",
            "first write must land"
        );

        write_atomic(&path, "second = true\n").unwrap();
        assert_eq!(
            std::fs::read_to_string(&path).unwrap(),
            "second = true\n",
            "second write must replace first via rename"
        );
    }

    // ══════════════════════════════════════════════════════════════════
    //  edit_config_doc / edit_existing_config_doc — fail-loud RMW
    // ══════════════════════════════════════════════════════════════════

    #[expect(
        clippy::unnecessary_wraps,
        reason = "an edit_config_doc closure, also stored as `fn(..) -> Result<()>` beside a failing one"
    )]
    fn set_key(doc: &mut toml_edit::DocumentMut) -> Result<()> {
        doc["added"] = toml_edit::value(true);
        Ok(())
    }

    #[test]
    fn edit_config_doc_preserves_comments_and_records_internal_write() {
        let _guard = INTERNAL_WRITE_TEST_LOCK.lock();
        let dir = tempfile::TempDir::new().unwrap();
        let path = dir.path().join("config.toml");
        std::fs::write(&path, "# keep me\nkept = 1\n").unwrap();

        edit_config_doc(&path, set_key).unwrap();

        let on_disk = std::fs::read_to_string(&path).unwrap();
        assert_eq!(on_disk, "# keep me\nkept = 1\nadded = true\n");
        assert!(
            was_internal_write(&path, hash_config_bytes(on_disk.as_bytes())),
            "the edit must go through write_atomic so the watcher suppresses it"
        );
    }

    #[test]
    fn edit_config_doc_creates_a_missing_file() {
        let dir = tempfile::TempDir::new().unwrap();
        let path = dir.path().join("config.toml");

        edit_config_doc(&path, set_key).unwrap();

        assert_eq!(std::fs::read_to_string(&path).unwrap(), "added = true\n");
    }

    #[test]
    fn edit_existing_config_doc_errors_on_a_missing_file_without_creating_it() {
        let dir = tempfile::TempDir::new().unwrap();
        let path = dir.path().join("theme.toml");

        assert!(edit_existing_config_doc(&path, set_key).is_err());
        assert!(!path.exists(), "a missing theme file must not be created");
    }

    /// Every failure mode leaves the file byte-identical: a parse error, a
    /// read error (non-UTF-8 byte), and an `Err` from the edit closure.
    #[test]
    fn edit_config_doc_never_writes_on_failure() {
        let dir = tempfile::TempDir::new().unwrap();
        let path = dir.path().join("config.toml");
        type Edit = fn(&mut toml_edit::DocumentMut) -> Result<()>;
        let cases: [(&str, &[u8], Edit); 3] = [
            ("parse error", b"kept = 1\n[settings\n", set_key),
            ("read error", b"name = \"caf\xe9\"\n", set_key),
            ("closure error", b"kept = 1\n", |_| {
                anyhow::bail!("edit refused")
            }),
        ];
        for (label, original, edit) in cases {
            std::fs::write(&path, original).unwrap();
            assert!(
                edit_config_doc(&path, edit).is_err(),
                "{label}: must return Err"
            );
            assert!(
                edit_existing_config_doc(&path, edit).is_err(),
                "{label}: must return Err"
            );
            assert_eq!(
                std::fs::read(&path).unwrap(),
                original,
                "{label}: the file must be left exactly as it was"
            );
        }
    }

    // ══════════════════════════════════════════════════════════════════
    //  An edit from outside that memory has not loaded
    // ══════════════════════════════════════════════════════════════════

    #[test]
    fn a_write_over_an_unloaded_edit_is_left_for_the_watcher() {
        let _guard = INTERNAL_WRITE_TEST_LOCK.lock();
        let dir = tempfile::TempDir::new().unwrap();
        let path = dir.path().join("config.toml");
        std::fs::write(&path, "a = 1\n").unwrap();
        record_loaded(&path, "a = 1\n");
        let on_file = || std::fs::read_to_string(&path).unwrap();
        let ours = |text: &str| was_internal_write(&path, hash_config_bytes(text.as_bytes()));

        // Over what was loaded: the app's own write, and loaded still.
        edit_config_doc_from_memory(&path, |doc, unloaded_edit| {
            assert!(!unloaded_edit);
            set_key(doc)
        })
        .unwrap();
        assert!(ours(&on_file()));

        // Edited from outside: the edit is kept, the write is not ours, and
        // the file stays edited-from-outside for the next write too.
        std::fs::write(&path, format!("{}b = 2\n", on_file())).unwrap();
        for _ in 0..2 {
            edit_config_doc_from_memory(&path, |doc, unloaded_edit| {
                assert!(unloaded_edit);
                set_key(doc)
            })
            .unwrap();
            assert!(on_file().contains("b = 2"));
            assert!(!ours(&on_file()), "the watcher must reload");
        }

        // Reloaded: the app's own again.
        record_loaded(&path, &on_file());
        edit_config_doc(&path, set_key).unwrap();
        assert!(ours(&on_file()));
    }

    /// A file no loader reads into memory (a theme file) has nothing that an
    /// edit could be newer than: its writes stay the app's own.
    #[test]
    fn a_file_no_loader_tracks_is_written_as_before() {
        let _guard = INTERNAL_WRITE_TEST_LOCK.lock();
        let dir = tempfile::TempDir::new().unwrap();
        let path = dir.path().join("theme.toml");
        std::fs::write(&path, "a = 1\n").unwrap();
        edit_config_doc(&path, set_key).unwrap();
        std::fs::write(&path, "a = 1\nb = 2\n").unwrap();
        edit_config_doc_from_memory(&path, |doc, unloaded_edit| {
            assert!(!unloaded_edit);
            set_key(doc)
        })
        .unwrap();
        let text = std::fs::read_to_string(&path).unwrap();
        assert!(was_internal_write(
            &path,
            hash_config_bytes(text.as_bytes())
        ));
    }

    /// A config.toml that was not there when the settings loaded and is put
    /// there from outside is an edit like any other.
    #[test]
    fn a_file_created_from_outside_after_the_load_is_an_unloaded_edit() {
        let _guard = INTERNAL_WRITE_TEST_LOCK.lock();
        let dir = tempfile::TempDir::new().unwrap();
        let path = dir.path().join("config.toml");
        record_loaded(&path, "");
        std::fs::write(&path, "b = 2\n").unwrap();
        edit_config_doc_from_memory(&path, |doc, unloaded_edit| {
            assert!(unloaded_edit);
            set_key(doc)
        })
        .unwrap();
    }
}
