use std::{path::PathBuf, sync::Arc};

use anyhow::Result;
use redb::{Database, ReadableDatabase, ReadableTable, TableDefinition};
use serde::{Deserialize, Serialize};

const STATE_TABLE: TableDefinition<&str, &[u8]> = TableDefinition::new("queue");

/// nokkvi's own play record: one row per play, keyed by the account's owner key
/// (`QueueOwner`) and the play's start in unix milliseconds, a JSON `PlayRow`.
/// A table of its own, so an older nokkvi, which opens only the one above,
/// leaves it alone. See `services::play_record_store`.
const PLAY_RECORD_TABLE: TableDefinition<(&str, i64), &[u8]> = TableDefinition::new("play_record");

/// The play record's table inside a write transaction.
pub(crate) type PlayRecordTable<'txn> = redb::Table<'txn, (&'static str, i64), &'static [u8]>;
/// The play record's table as it stood when it was opened.
pub(crate) type PlayRecordRows = redb::ReadOnlyTable<(&'static str, i64), &'static [u8]>;

/// Redb-based storage backend for application state persistence
///
/// This provides ACID transaction guarantees and better performance
/// than JSON file storage for frequent updates.
///
/// Wraps `Database` in `Arc` so the same underlying DB can be shared
/// across multiple managers (e.g. `QueueManager` and `SettingsManager`).
#[derive(Clone)]
pub struct StateStorage {
    db: Arc<Database>,
    /// Set once the session this handle was made for has ended
    /// ([`Self::retire`]): every write through it, and through its clones,
    /// then fails. A fresh [`Self::session_view`] of the same database is
    /// unaffected.
    retired: Arc<std::sync::atomic::AtomicBool>,
    /// Test-only fault switch, shared by every clone: which of the writes
    /// from now on fail before they start.
    #[cfg(test)]
    failing_writes: Arc<std::sync::Mutex<std::ops::Range<usize>>>,
    /// Test-only count of what each key was written with, shared by every
    /// clone ([`Self::writes_to_for_test`]).
    #[cfg(test)]
    write_log: WriteLog,
}

/// How often a key was written and how many bytes went in, all told
/// ([`StateStorage::writes_to_for_test`]).
#[cfg(test)]
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(crate) struct KeyWrites {
    pub(crate) writes: usize,
    pub(crate) bytes: usize,
}

/// The test-only write count behind [`StateStorage::writes_to_for_test`]:
/// every put, through every write path, by key.
#[cfg(test)]
#[derive(Clone, Default)]
struct WriteLog(Arc<std::sync::Mutex<std::collections::HashMap<String, KeyWrites>>>);

#[cfg(test)]
impl WriteLog {
    fn note(&self, key: &str, bytes: usize) {
        let mut log = self
            .0
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        let entry = log.entry(key.to_owned()).or_default();
        entry.writes += 1;
        entry.bytes += bytes;
    }

    fn of(&self, key: &str) -> KeyWrites {
        self.0
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .get(key)
            .copied()
            .unwrap_or_default()
    }
}

impl StateStorage {
    /// Create or open a state storage database
    pub fn new(path: PathBuf) -> Result<Self> {
        // Ensure parent directory exists
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent)?;
        }

        let db = Database::create(&path)?;

        // Tighten to owner-only (0600). app.redb holds session tokens (JWT,
        // Subsonic credential) and radio-scrobble keys in cleartext; the
        // default umask would otherwise leave it world-readable. Best-effort —
        // a failure here must not block startup.
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            if let Ok(meta) = std::fs::metadata(&path) {
                let mut perms = meta.permissions();
                perms.set_mode(0o600);
                if let Err(e) = std::fs::set_permissions(&path, perms) {
                    tracing::warn!(
                        "could not make {} owner-only (it holds session tokens): {e}",
                        path.display()
                    );
                }
            }
        }

        Ok(Self {
            db: Arc::new(db),
            retired: Arc::default(),
            #[cfg(test)]
            failing_writes: Arc::default(),
            #[cfg(test)]
            write_log: WriteLog::default(),
        })
    }

    /// A handle on the same database for ONE session: its own retire switch,
    /// shared by its clones and by nothing else. `AppService` takes one, so
    /// everything a session builds (queue, settings, its token writers)
    /// stores through it, and ending the session ([`Self::retire`]) cuts all
    /// of them off at once.
    #[must_use]
    pub fn session_view(&self) -> Self {
        Self {
            db: self.db.clone(),
            retired: Arc::default(),
            #[cfg(test)]
            failing_writes: self.failing_writes.clone(),
            #[cfg(test)]
            write_log: self.write_log.clone(),
        }
    }

    /// The session this handle was made for is over: refuse every later
    /// write through it and its clones. Reads still work.
    ///
    /// A session's tasks can outlive it (an iced task holding the backend
    /// keeps running after a logout or an account switch). Their saves are
    /// whole blobs under fixed keys (the queue, the settings), so one landing
    /// after the next session started would put the old account's data under
    /// the new account's keys. The teardown retires the old session's handle
    /// as its last step, so such a save fails instead.
    pub fn retire(&self) {
        self.retired
            .store(true, std::sync::atomic::Ordering::Release);
    }

    /// Every write starts here, so the test-only fault switch covers them all.
    fn begin_write(&self) -> Result<redb::WriteTransaction> {
        if self.retired.load(std::sync::atomic::Ordering::Acquire) {
            anyhow::bail!("not saved: the session this belongs to has ended");
        }
        #[cfg(test)]
        {
            let mut failing = self
                .failing_writes
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            let fails = failing.contains(&0);
            *failing = failing.start.saturating_sub(1)..match failing.end {
                usize::MAX => usize::MAX,
                end => end.saturating_sub(1),
            };
            anyhow::ensure!(!fails, "injected write failure");
        }
        Ok(self.db.begin_write()?)
    }

    /// Make every write through this storage (and its clones) fail until
    /// switched back off.
    #[cfg(test)]
    pub(crate) fn fail_writes_for_test(&self, fail: bool) {
        self.fail_these_writes_for_test(0..if fail { usize::MAX } else { 0 });
    }

    /// Make only `writes` fail, counted from the next one (0), so a test can
    /// break one write of several.
    #[cfg(test)]
    pub(crate) fn fail_these_writes_for_test(&self, writes: std::ops::Range<usize>) {
        *self
            .failing_writes
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner) = writes;
    }

    /// How often `key` was written through this storage, its clones and its
    /// session views, and how many bytes went in, since it was opened.
    #[cfg(test)]
    pub(crate) fn writes_to_for_test(&self, key: &str) -> KeyWrites {
        self.write_log.of(key)
    }

    /// Put `bytes` under `key` in an open write transaction's table: every
    /// write path's one insert, so the test-only write count sees them all.
    #[cfg_attr(
        not(test),
        expect(clippy::unused_self, reason = "the write count is test-only")
    )]
    fn insert(
        &self,
        table: &mut redb::Table<'_, &'static str, &'static [u8]>,
        key: &str,
        bytes: &[u8],
    ) -> Result<()> {
        #[cfg(test)]
        self.write_log.note(key, bytes.len());
        table.insert(key, bytes)?;
        Ok(())
    }

    /// Save data as JSON (small/debuggable payloads like queue order)
    pub fn save<T: Serialize>(&self, key: &str, data: &T) -> Result<()> {
        let serialized = serde_json::to_vec(data)?;

        let write_txn = self.begin_write()?;
        {
            let mut table = write_txn.open_table(STATE_TABLE)?;
            self.insert(&mut table, key, serialized.as_slice())?;
        }
        write_txn.commit()?;

        Ok(())
    }

    /// Load data from JSON
    pub fn load<T: for<'de> Deserialize<'de>>(&self, key: &str) -> Result<Option<T>> {
        let read_txn = self.db.begin_read()?;

        // If table doesn't exist yet, return None (empty queue)
        let table = match read_txn.open_table(STATE_TABLE) {
            Ok(table) => table,
            Err(_) => return Ok(None),
        };

        match table.get(key)? {
            Some(value) => {
                let bytes: &[u8] = value.value();
                let data = serde_json::from_slice(bytes)?;
                Ok(Some(data))
            }
            None => Ok(None),
        }
    }

    /// Save data as bincode (large payloads like song pool — ~3× faster, ~3× smaller).
    /// Uses native bincode Encode trait (not serde) to avoid serde-attribute
    /// incompatibilities like `#[serde(untagged)]`.
    pub fn save_binary<T: bincode_next::Encode>(&self, key: &str, data: &T) -> Result<()> {
        let serialized = bincode_next::encode_to_vec(data, bincode_next::config::standard())
            .map_err(|e| anyhow::anyhow!("bincode encode: {e}"))?;

        let write_txn = self.begin_write()?;
        {
            let mut table = write_txn.open_table(STATE_TABLE)?;
            self.insert(&mut table, key, serialized.as_slice())?;
        }
        write_txn.commit()?;

        Ok(())
    }

    /// Atomically persist several bincode-encoded payloads in a SINGLE redb
    /// write transaction. Either every entry commits together or none does —
    /// a crash/kill mid-batch can never leave a torn (some-new, some-stale)
    /// snapshot on disk.
    ///
    /// Callers encode each value to `Vec<u8>` (via
    /// `bincode_next::encode_to_vec(.., bincode_next::config::standard())`,
    /// matching [`Self::save_binary`]'s on-disk format) and pass the
    /// `(key, bytes)` pairs. Used by `QueueManager::save_all` to commit the
    /// queue ORDER and SONG-POOL blobs together so a reload always sees a
    /// consistent pair.
    pub fn save_binary_batch(&self, entries: &[(&str, &[u8])]) -> Result<()> {
        let write_txn = self.begin_write()?;
        {
            let mut table = write_txn.open_table(STATE_TABLE)?;
            for (key, bytes) in entries {
                self.insert(&mut table, key, bytes)?;
            }
        }
        write_txn.commit()?;

        Ok(())
    }

    /// Apply several raw puts and removals in ONE redb write transaction:
    /// every entry commits together or none does. The bytes are stored as
    /// given (already-encoded blobs, moved between keys unchanged).
    pub fn write_batch(&self, puts: &[(&str, &[u8])], removes: &[&str]) -> Result<()> {
        let write_txn = self.begin_write()?;
        {
            let mut table = write_txn.open_table(STATE_TABLE)?;
            for (key, bytes) in puts {
                self.insert(&mut table, key, bytes)?;
            }
            for key in removes {
                table.remove(*key)?;
            }
        }
        write_txn.commit()?;
        Ok(())
    }

    /// Run `f` inside ONE redb write transaction: it reads and writes through
    /// the [`StorageTxn`] it is handed, and everything it wrote commits
    /// together when it returns `Ok`. An `Err` writes nothing. redb runs one
    /// write transaction at a time, so a read here cannot go stale before
    /// the write that depends on it: the check-then-write shape the saved
    /// sessions need (`crate::accounts`).
    pub fn transact<T>(&self, f: impl FnOnce(&mut StorageTxn<'_, '_>) -> Result<T>) -> Result<T> {
        let write_txn = self.begin_write()?;
        let out = {
            let mut table = write_txn.open_table(STATE_TABLE)?;
            f(&mut StorageTxn {
                storage: self,
                table: &mut table,
            })?
        };
        write_txn.commit()?;
        Ok(out)
    }

    /// Run `f` on the play record inside one write transaction: all of it
    /// commits, or on an `Err` none.
    pub(crate) fn write_play_record(
        &self,
        f: impl FnOnce(&mut PlayRecordTable<'_>) -> Result<()>,
    ) -> Result<()> {
        let write_txn = self.begin_write()?;
        f(&mut write_txn.open_table(PLAY_RECORD_TABLE)?)?;
        write_txn.commit()?;
        Ok(())
    }

    /// The play record; `None` before its first row was written.
    pub(crate) fn play_record(&self) -> Result<Option<PlayRecordRows>> {
        match self.db.begin_read()?.open_table(PLAY_RECORD_TABLE) {
            Ok(table) => Ok(Some(table)),
            Err(redb::TableError::TableDoesNotExist(_)) => Ok(None),
            Err(e) => Err(e.into()),
        }
    }

    /// The raw bytes stored under `key`, undecoded.
    pub fn load_raw(&self, key: &str) -> Result<Option<Vec<u8>>> {
        let read_txn = self.db.begin_read()?;
        let table = match read_txn.open_table(STATE_TABLE) {
            Ok(table) => table,
            Err(_) => return Ok(None),
        };
        Ok(table.get(key)?.map(|value| value.value().to_vec()))
    }

    /// Load data from bincode (native Decode trait).
    pub fn load_binary<T: bincode_next::Decode<()>>(&self, key: &str) -> Result<Option<T>> {
        let read_txn = self.db.begin_read()?;

        let table = match read_txn.open_table(STATE_TABLE) {
            Ok(table) => table,
            Err(_) => return Ok(None),
        };

        match table.get(key)? {
            Some(value) => {
                let bytes: &[u8] = value.value();
                let (data, _) = bincode_next::decode_from_slice::<T, _>(
                    bytes,
                    bincode_next::config::standard(),
                )
                .map_err(|e| anyhow::anyhow!("bincode decode: {e}"))?;
                Ok(Some(data))
            }
            None => Ok(None),
        }
    }

    /// Remove a key. No-op on the stored value when the key is absent. Opening
    /// the write table materializes an empty `STATE_TABLE` on a brand-new DB
    /// (redb's `open_table` is create-or-open) — a negligible one-time cost.
    pub fn remove(&self, key: &str) -> Result<()> {
        let write_txn = self.begin_write()?;
        {
            let mut table = write_txn.open_table(STATE_TABLE)?;
            table.remove(key)?;
        }
        write_txn.commit()?;
        Ok(())
    }
}

/// The open write transaction [`StateStorage::transact`] hands its closure.
pub struct StorageTxn<'a, 'txn> {
    storage: &'a StateStorage,
    table: &'a mut redb::Table<'txn, &'static str, &'static [u8]>,
}

impl StorageTxn<'_, '_> {
    /// The raw bytes stored under `key`, as this transaction sees them.
    pub fn get(&self, key: &str) -> Result<Option<Vec<u8>>> {
        Ok(self.table.get(key)?.map(|value| value.value().to_vec()))
    }

    /// The JSON value stored under `key`.
    pub fn get_json<T: for<'de> Deserialize<'de>>(&self, key: &str) -> Result<Option<T>> {
        match self.get(key)? {
            Some(bytes) => Ok(Some(serde_json::from_slice(&bytes)?)),
            None => Ok(None),
        }
    }

    /// Whether anything is stored under `key`.
    pub fn contains(&self, key: &str) -> Result<bool> {
        Ok(self.table.get(key)?.is_some())
    }

    /// Store `bytes` under `key` as given.
    pub fn put(&mut self, key: &str, bytes: &[u8]) -> Result<()> {
        self.storage.insert(self.table, key, bytes)
    }

    /// Store `value` under `key` as JSON, the way [`StateStorage::save`] does.
    pub fn put_json<T: Serialize>(&mut self, key: &str, value: &T) -> Result<()> {
        self.put(key, &serde_json::to_vec(value)?)
    }

    /// Remove `key`; nothing happens when it is absent.
    pub fn remove(&mut self, key: &str) -> Result<()> {
        self.table.remove(key)?;
        Ok(())
    }

    /// Every key that starts with `prefix`, in key order.
    pub fn keys_with_prefix(&self, prefix: &str) -> Result<Vec<String>> {
        let mut keys = Vec::new();
        for entry in self.table.range::<&str>(prefix..)? {
            let (key, _) = entry?;
            if !key.value().starts_with(prefix) {
                break;
            }
            keys.push(key.value().to_owned());
        }
        Ok(keys)
    }
}

/// A redb path under the temp dir that no other test opens: the process id
/// keeps concurrent `cargo test` runs apart and a per-process counter keeps
/// this run's tests apart. A clock reading is not unique enough: two tests
/// building their database in the same nanosecond on a busy CI runner got
/// one path, and the second open failed with "Database already open". A
/// file left by an earlier process with the same id is removed.
///
/// The UI crate keeps its own copy in `src/test_helpers.rs` (this one is
/// compiled only into the data crate's tests).
#[cfg(test)]
pub(crate) fn test_db_path(prefix: &str) -> PathBuf {
    use std::sync::atomic::{AtomicU64, Ordering};

    static NEXT: AtomicU64 = AtomicU64::new(0);
    let n = NEXT.fetch_add(1, Ordering::Relaxed);
    let path = std::env::temp_dir().join(format!("{prefix}_{}_{n}.redb", std::process::id()));
    let _ = std::fs::remove_file(&path);
    path
}

#[cfg(test)]
mod tests {
    use serde::{Deserialize, Serialize};

    use super::*;

    #[derive(
        Debug, Clone, PartialEq, Serialize, Deserialize, bincode_next::Encode, bincode_next::Decode,
    )]
    struct TestQueue {
        songs: Vec<String>,
        index: usize,
    }

    /// The DB file holds cleartext session + scrobble secrets, so it must be
    /// created owner-only (0600), never world-readable.
    #[cfg(unix)]
    #[test]
    fn new_creates_owner_only_db_file() {
        use std::os::unix::fs::PermissionsExt;

        let dir = tempfile::TempDir::new().unwrap();
        let path = dir.path().join("perms.redb");
        let _storage = StateStorage::new(path.clone()).unwrap();

        let mode = std::fs::metadata(&path).unwrap().permissions().mode() & 0o777;
        assert_eq!(mode, 0o600, "app.redb must be created 0600, got {mode:o}");
    }

    /// The table and the two encodings an app.redb is read with: under
    /// another name or another encoding every saved thing reads as absent.
    #[test]
    fn the_file_keeps_its_table_and_its_encodings() {
        let dir = tempfile::TempDir::new().unwrap();
        let path = dir.path().join("app.redb");
        let storage = StateStorage::new(path.clone()).unwrap();
        storage.save("json", &["a", "b"]).unwrap();
        storage
            .save_binary("binary", &(300_u32, "a".to_owned()))
            .unwrap();
        storage
            .write_play_record(|table| {
                table.insert(("owner", -5), b"row".as_slice())?;
                Ok(())
            })
            .unwrap();
        drop(storage);

        let table: TableDefinition<&str, &[u8]> = TableDefinition::new("queue");
        let plays: TableDefinition<(&str, i64), &[u8]> = TableDefinition::new("play_record");
        let txn = Database::open(&path).unwrap().begin_read().unwrap();
        let table = txn.open_table(table).expect("the table is still named so");
        let plays = txn.open_table(plays).expect("the play record's too");
        assert_eq!(plays.get(("owner", -5)).unwrap().unwrap().value(), b"row");
        let raw = |key: &str| table.get(key).unwrap().unwrap().value().to_vec();
        assert_eq!(raw("json"), br#"["a","b"]"#);
        assert_eq!(raw("binary"), [251, 44, 1, 1, b'a']);
    }

    /// A transaction's reads see its own writes, everything commits
    /// together, and an `Err` leaves the store as it was.
    #[test]
    fn transact_commits_together_or_not_at_all() {
        let dir = tempfile::TempDir::new().unwrap();
        let storage = StateStorage::new(dir.path().join("txn.redb")).unwrap();
        storage.save("kept", &1_u32).unwrap();

        let seen = storage
            .transact(|txn| {
                txn.put_json("a", &"one")?;
                txn.remove("kept")?;
                txn.get_json::<String>("a")
            })
            .unwrap();
        assert_eq!(seen.as_deref(), Some("one"));
        assert_eq!(storage.load::<u32>("kept").unwrap(), None);

        let failed: Result<()> = storage.transact(|txn| {
            txn.put_json("b", &"two")?;
            txn.remove("a")?;
            anyhow::bail!("changed my mind")
        });
        assert!(failed.is_err());
        assert_eq!(storage.load::<String>("a").unwrap().as_deref(), Some("one"));
        assert_eq!(storage.load::<String>("b").unwrap(), None);
    }

    /// The write count sees every write path, through session views too,
    /// by key.
    #[test]
    fn the_write_count_sees_every_write_path() {
        let dir = tempfile::TempDir::new().unwrap();
        let root = StateStorage::new(dir.path().join("count.redb")).unwrap();
        let session = root.session_view();
        root.save("a", &1_u8).unwrap();
        session.save_binary("a", &2_u8).unwrap();
        session
            .save_binary_batch(&[("a", b"xyz"), ("b", b"q")])
            .unwrap();
        root.write_batch(&[("a", b"xy")], &[]).unwrap();
        session.transact(|txn| txn.put("a", b"wxyz")).unwrap();

        assert_eq!(
            root.writes_to_for_test("a"),
            KeyWrites {
                writes: 5,
                bytes: 1 + 1 + 3 + 2 + 4
            }
        );
        assert_eq!(session.writes_to_for_test("b").writes, 1);
        assert_eq!(root.writes_to_for_test("never").writes, 0);
    }

    /// A retired session's handle refuses writes, clones included, while the
    /// database itself and the next session's handle carry on.
    #[test]
    fn a_retired_session_view_refuses_writes_and_only_it() {
        let dir = tempfile::TempDir::new().unwrap();
        let root = StateStorage::new(dir.path().join("retire.redb")).unwrap();
        let old_session = root.session_view();
        let old_clone = old_session.clone();
        old_session.save("queue", &"old account's queue").unwrap();

        old_session.retire();
        let next_session = root.session_view();
        next_session.save("queue", &"new account's queue").unwrap();

        assert!(old_session.save("queue", &"a late save").is_err());
        assert!(old_clone.save_binary("queue", &1_u8).is_err());
        assert!(old_clone.write_batch(&[("queue", b"x")], &[]).is_err());
        assert!(old_clone.remove("queue").is_err());
        assert!(old_clone.transact(|txn| txn.remove("queue")).is_err());
        assert_eq!(
            root.load::<String>("queue").unwrap().as_deref(),
            Some("new account's queue"),
            "the late save changed nothing"
        );
        assert_eq!(
            old_session.load::<String>("queue").unwrap().as_deref(),
            Some("new account's queue"),
            "reads still work"
        );
        root.save("other", &1_u8).unwrap();
    }

    #[test]
    fn keys_with_prefix_stops_at_the_prefix() {
        let dir = tempfile::TempDir::new().unwrap();
        let storage = StateStorage::new(dir.path().join("prefix.redb")).unwrap();
        for key in ["slot\u{1f}a", "slot\u{1f}b", "slots", "other", "sloz"] {
            storage.save(key, &0_u8).unwrap();
        }
        let keys = storage
            .transact(|txn| txn.keys_with_prefix("slot\u{1f}"))
            .unwrap();
        assert_eq!(keys, vec!["slot\u{1f}a", "slot\u{1f}b"]);
    }

    #[test]
    fn test_save_and_load() {
        let db_path = test_db_path("test_queue");

        let storage = StateStorage::new(db_path.clone()).unwrap();

        let test_queue = TestQueue {
            songs: vec!["song1".to_string(), "song2".to_string()],
            index: 1,
        };

        // Save
        storage.save("current_queue", &test_queue).unwrap();

        // Load
        let loaded: Option<TestQueue> = storage.load("current_queue").unwrap();
        assert_eq!(loaded, Some(test_queue));

        // Clean up
        std::fs::remove_file(db_path).unwrap();
    }

    #[test]
    fn test_binary_round_trip() {
        let db_path = test_db_path("test_binary_rt");

        let storage = StateStorage::new(db_path.clone()).unwrap();

        let data = TestQueue {
            songs: vec!["alpha".to_string(), "beta".to_string(), "gamma".to_string()],
            index: 2,
        };

        // Save as bincode
        storage.save_binary("pool", &data).unwrap();

        // Load via load_binary
        let loaded: Option<TestQueue> = storage.load_binary("pool").unwrap();
        assert_eq!(loaded, Some(data));

        std::fs::remove_file(db_path).unwrap();
    }

    #[test]
    fn save_binary_batch_is_atomic_round_trip() {
        let db_path = test_db_path("test_binary_batch");

        let storage = StateStorage::new(db_path.clone()).unwrap();

        // ORDER references ids {a, b, c}; POOL contains exactly {a, b, c}.
        let order = TestQueue {
            songs: vec!["a".to_string(), "b".to_string(), "c".to_string()],
            index: 0,
        };
        let pool = vec!["a".to_string(), "b".to_string(), "c".to_string()];

        let order_bytes =
            bincode_next::encode_to_vec(&order, bincode_next::config::standard()).unwrap();
        let pool_bytes =
            bincode_next::encode_to_vec(&pool, bincode_next::config::standard()).unwrap();

        storage
            .save_binary_batch(&[
                ("batch_order", order_bytes.as_slice()),
                ("batch_pool", pool_bytes.as_slice()),
            ])
            .unwrap();

        // Reopen the SAME path with a fresh StateStorage.
        drop(storage);
        let storage = StateStorage::new(db_path.clone()).unwrap();

        let loaded_order: TestQueue = storage.load_binary("batch_order").unwrap().unwrap();
        let loaded_pool: Vec<String> = storage.load_binary("batch_pool").unwrap().unwrap();

        // (1) Every id referenced by the loaded order resolves in the loaded pool.
        for id in &loaded_order.songs {
            assert!(
                loaded_pool.contains(id),
                "dangling reference: {id} not in pool",
            );
        }
        // (2) Both loaded blobs equal what was written.
        assert_eq!(loaded_order, order);
        assert_eq!(loaded_pool, pool);

        std::fs::remove_file(db_path).unwrap();
    }
}
