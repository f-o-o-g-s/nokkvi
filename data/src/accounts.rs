//! Saved accounts: every server and user nokkvi has logged in as, each with
//! its own saved session, so switching between them needs no password while
//! that session is still good.
//!
//! What is stored where (all in app.redb, next to the queue slots this
//! follows, `services::queue::slots`):
//!
//! - **The list** (`saved_accounts`): server URL + username of every account,
//!   in the order they were added. No password, ever.
//! - **The live session** (`jwt_token`, `subsonic_credential`,
//!   `session_owner`): the account in use, or the one a launch resumes. These
//!   are the keys nokkvi has always used, so a config.toml edited by hand and
//!   an older build both read them as before.
//! - **Parked sessions** (`account_session` + owner key): the saved session
//!   of every other account.
//!
//! Every write here runs in ONE redb transaction and names the account it is
//! for. A session's own writers (the refreshed JWT, the API-key upgrade) can
//! still be in flight when the user switches to another account, and they
//! must never land in that account's session: [`save_refreshed_jwt`] and
//! [`save_upgraded_credential`] check the owner inside the transaction and
//! write to wherever that owner's session now is, or nowhere.
//!
//! Navidrome's native API takes only the JWT, which the server stops
//! accepting after its `SessionTimeout` (48 h by default) without use. A
//! saved session past that point cannot come back without the password:
//! [`SavedAccount::needs_password`] says so up front from the JWT's own
//! `exp`.

use anyhow::Result;
use serde::{Deserialize, Serialize};
use tracing::{debug, info, warn};

use crate::{
    credentials::{LoadedSession, SessionOwner},
    services::{
        api::client::decode_jwt_exp,
        queue::slots::{self, QueueOwner, SEP},
        state_storage::{StateStorage, StorageTxn},
        storage_keys::{
            ACCOUNT_SESSION_PREFIX, JWT_TOKEN, SAVED_ACCOUNTS, SESSION_OWNER, SUBSONIC_CREDENTIAL,
        },
    },
};

/// Current wall-clock time as unix seconds, the clock
/// [`SavedAccount::needs_password`] is asked against.
pub fn unix_now() -> i64 {
    crate::services::api::client::unix_now()
}

// ── What the UI sees ────────────────────────────────────────────────────────

/// Whether an account has a saved session, as far as storage can tell.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SavedSessionState {
    /// No session is saved: the account was logged out, its session ended,
    /// or it has only ever been listed.
    None,
    /// A session is saved and its JWT says the server accepts it until this
    /// unix time (if it is used again before then).
    Until(i64),
    /// A session is saved, but its JWT does not say when it ends. The server
    /// decides when it is tried.
    Unknown,
}

/// One saved account, as the login screen and the account switcher show it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SavedAccount {
    /// The resolved server URL the account logs in to.
    pub server_url: String,
    pub username: String,
    pub session: SavedSessionState,
}

impl SavedAccount {
    /// The account as a session owner (the identity every call here takes).
    pub fn owner(&self) -> SessionOwner {
        SessionOwner {
            server_url: self.server_url.clone(),
            username: self.username.clone(),
        }
    }

    /// Whether `owner` names this account (URL normalized, username
    /// case-insensitive, like the queue's owner stamp).
    pub fn is(&self, owner: &SessionOwner) -> bool {
        owner.is(&self.server_url, &self.username)
    }

    /// Whether switching to this account needs its password: no session is
    /// saved, or the saved one's JWT has run out at `now` (unix seconds).
    pub fn needs_password(&self, now: i64) -> bool {
        match self.session {
            SavedSessionState::None => true,
            SavedSessionState::Until(exp) => exp <= now,
            SavedSessionState::Unknown => false,
        }
    }

    /// The server without its scheme, for display: `music.example.com`,
    /// `localhost:4533`, `example.com/navidrome`.
    pub fn host(&self) -> String {
        display_host(&self.server_url)
    }

    /// `username@host`, the name the CLI lists and takes.
    pub fn label(&self) -> String {
        format!("{}@{}", self.username, self.host())
    }
}

/// `server_url` without its scheme and trailing slash; input that is not a
/// URL is shown as typed.
pub(crate) fn display_host(server_url: &str) -> String {
    let trimmed = server_url.trim();
    match url::Url::parse(trimmed) {
        Ok(url) => match url.host_str() {
            Some(host) => {
                let port = url.port().map(|p| format!(":{p}")).unwrap_or_default();
                let path = url.path().trim_end_matches('/');
                format!("{host}{port}{path}")
            }
            None => trimmed.to_owned(),
        },
        Err(_) => trimmed.to_owned(),
    }
}

/// Why [`find`] named no single account.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum FindAccountError {
    /// The text is not `user@server`.
    Malformed,
    NotFound,
    /// More than one account answers to it (the same host over http and
    /// https, say): name the server by its full URL.
    Ambiguous,
}

impl std::fmt::Display for FindAccountError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(match self {
            Self::Malformed => "name the account as user@server",
            Self::NotFound => "no saved account by that name",
            Self::Ambiguous => {
                "more than one saved account matches: give the server's full URL (user@https://…)"
            }
        })
    }
}

/// The account `spec` names: `user@server`, where the server is the host as
/// [`SavedAccount::host`] shows it or the full URL. The split is at the LAST
/// `@`, since a username can hold one and a host cannot.
pub fn find<'a>(
    accounts: &'a [SavedAccount],
    spec: &str,
) -> Result<&'a SavedAccount, FindAccountError> {
    let (user, server) = spec
        .trim()
        .rsplit_once('@')
        .filter(|(user, server)| !user.is_empty() && !server.is_empty())
        .ok_or(FindAccountError::Malformed)?;
    // A full URL names one server exactly; a bare host can name several.
    let url_key = server.contains("://").then(|| slots::server_key(server));
    let mut matches = accounts.iter().filter(|account| {
        crate::services::auth::same_user(&account.username, user)
            && match &url_key {
                Some(key) => slots::server_key(&account.server_url) == *key,
                None => account
                    .host()
                    .eq_ignore_ascii_case(server.trim_end_matches('/')),
            }
    });
    let first = matches.next().ok_or(FindAccountError::NotFound)?;
    if matches.next().is_some() {
        return Err(FindAccountError::Ambiguous);
    }
    Ok(first)
}

// ── Stored shapes ───────────────────────────────────────────────────────────

/// One row of the stored list.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
struct AccountRecord {
    server_url: String,
    username: String,
}

impl AccountRecord {
    fn key(&self) -> QueueOwner {
        QueueOwner::new(&self.server_url, &self.username)
    }
}

/// A session saved for an account that is not the live one. No `Debug`: it
/// holds the JWT and the Subsonic credential.
#[derive(Clone, Serialize, Deserialize)]
struct ParkedSession {
    jwt_token: String,
    subsonic_credential: String,
}

fn parked_key(owner: &QueueOwner) -> String {
    format!("{ACCOUNT_SESSION_PREFIX}{SEP}{}", owner.key())
}

fn owner_key(owner: &SessionOwner) -> QueueOwner {
    QueueOwner::new(&owner.server_url, &owner.username)
}

/// The live session keys as one transaction reads them.
struct Live {
    jwt_token: String,
    subsonic_credential: String,
    /// `None` for a session saved before owners were stored, and for an owner
    /// that is stored but can't be read (which then belongs to no one).
    owner: Option<SessionOwner>,
    owner_stored: bool,
}

impl Live {
    fn read(txn: &StorageTxn<'_, '_>) -> Result<Self> {
        // A token that can't be read is no token.
        let string = |key: &str| -> Result<String> {
            Ok(txn
                .get(key)?
                .and_then(|bytes| serde_json::from_slice::<String>(&bytes).ok())
                .unwrap_or_default())
        };
        let owner_bytes = txn.get(SESSION_OWNER)?;
        Ok(Self {
            jwt_token: string(JWT_TOKEN)?,
            subsonic_credential: string(SUBSONIC_CREDENTIAL)?,
            owner: owner_bytes
                .as_deref()
                .and_then(|bytes| serde_json::from_slice(bytes).ok()),
            owner_stored: owner_bytes.is_some(),
        })
    }

    fn holds_session(&self) -> bool {
        !self.jwt_token.is_empty() && !self.subsonic_credential.is_empty()
    }

    /// The live keys hold `owner`'s session.
    fn is(&self, owner: &SessionOwner) -> bool {
        self.holds_session()
            && self
                .owner
                .as_ref()
                .is_some_and(|live| live.is(&owner.server_url, &owner.username))
    }

    /// A session saved before owners were stored: it follows config.toml, so
    /// it is whoever resumes it.
    fn is_unowned(&self) -> bool {
        self.holds_session() && !self.owner_stored
    }

    fn clear(txn: &mut StorageTxn<'_, '_>) -> Result<()> {
        // Empty strings, as nokkvi has always cleared them: every build reads
        // an empty token as no session.
        txn.put_json(JWT_TOKEN, &"")?;
        txn.put_json(SUBSONIC_CREDENTIAL, &"")?;
        txn.remove(SESSION_OWNER)
    }
}

fn read_list(txn: &StorageTxn<'_, '_>) -> Result<Option<Vec<AccountRecord>>> {
    match txn.get(SAVED_ACCOUNTS)? {
        Some(bytes) => match serde_json::from_slice(&bytes) {
            Ok(list) => Ok(Some(list)),
            Err(e) => {
                warn!(" [ACCOUNTS] The saved account list can't be read, starting it again: {e}");
                Ok(None)
            }
        },
        None => Ok(None),
    }
}

/// The stored list, started from what storage already knows the first time
/// (see [`seed`]).
fn list_or_seed(txn: &mut StorageTxn<'_, '_>) -> Result<Vec<AccountRecord>> {
    if let Some(list) = read_list(txn)? {
        return Ok(list);
    }
    let list = seed(txn)?;
    txn.put_json(SAVED_ACCOUNTS, &list)?;
    if !list.is_empty() {
        info!(
            " [ACCOUNTS] Started the saved account list with {} from earlier sessions",
            list.len()
        );
    }
    Ok(list)
}

/// The accounts storage already knows before the list exists (the first
/// launch of a build that has one, or a list that could not be read): the
/// live session's owner, every account with a parked session, then every
/// owner with a saved queue. So the account in use shows up on its own, and
/// so do the other servers whose queues are parked. The queue owners are
/// stored in key form, so their usernames come back lowercased.
fn seed(txn: &StorageTxn<'_, '_>) -> Result<Vec<AccountRecord>> {
    let mut list: Vec<AccountRecord> = Vec::new();
    let live = Live::read(txn)?;
    if live.holds_session()
        && let Some(owner) = live.owner
    {
        list.push(AccountRecord {
            server_url: owner.server_url,
            username: owner.username,
        });
    }
    // Every account with a parked session, then every owner of a queue. The
    // first only exist once a list has (they matter when the list itself was
    // lost: a session nothing lists could be neither used nor removed).
    let parked_prefix = format!("{ACCOUNT_SESSION_PREFIX}{SEP}");
    let parked_owners = txn
        .keys_with_prefix(&parked_prefix)?
        .into_iter()
        .filter_map(|key| {
            let (server_url, username) = key[parked_prefix.len()..].split_once(SEP)?;
            Some((server_url.to_owned(), username.to_owned()))
        });
    for (server_url, username) in parked_owners.chain(slots::known_owners(txn)?) {
        if server_url.is_empty() || username.is_empty() {
            continue;
        }
        let record = AccountRecord {
            server_url,
            username,
        };
        if !list.iter().any(|known| known.key() == record.key()) {
            list.push(record);
        }
    }
    Ok(list)
}

/// Put `owner` on the list if it is not there. An account already listed
/// keeps its place and takes the newer spelling.
fn ensure_listed(txn: &mut StorageTxn<'_, '_>, owner: &SessionOwner) -> Result<()> {
    let mut list = list_or_seed(txn)?;
    let key = owner_key(owner);
    let record = AccountRecord {
        server_url: owner.server_url.clone(),
        username: owner.username.clone(),
    };
    match list.iter_mut().find(|known| known.key() == key) {
        Some(known) if *known == record => return Ok(()),
        Some(known) => *known = record,
        None => list.push(record),
    }
    txn.put_json(SAVED_ACCOUNTS, &list)
}

fn session_state(jwt_token: &str) -> SavedSessionState {
    match decode_jwt_exp(jwt_token) {
        Ok(exp) => SavedSessionState::Until(exp),
        Err(_) => SavedSessionState::Unknown,
    }
}

fn read_parked(txn: &StorageTxn<'_, '_>, owner: &QueueOwner) -> Result<Option<ParkedSession>> {
    let Some(bytes) = txn.get(&parked_key(owner))? else {
        return Ok(None);
    };
    match serde_json::from_slice::<ParkedSession>(&bytes) {
        Ok(parked) if !parked.jwt_token.is_empty() && !parked.subsonic_credential.is_empty() => {
            Ok(Some(parked))
        }
        Ok(_) => Ok(None),
        Err(e) => {
            warn!(
                " [ACCOUNTS] The saved session of {} can't be read: {e}",
                owner.label()
            );
            Ok(None)
        }
    }
}

// ── Reads ───────────────────────────────────────────────────────────────────

/// Every saved account, in the order they were added, each with the state of
/// its saved session. The first call on a store without a list starts one
/// from the sessions and queues already there.
pub fn load(storage: &StateStorage) -> Result<Vec<SavedAccount>> {
    storage.transact(|txn| {
        let list = list_or_seed(txn)?;
        let live = Live::read(txn)?;
        list.into_iter()
            .map(|record| {
                let owner = SessionOwner {
                    server_url: record.server_url,
                    username: record.username,
                };
                let session = if live.is(&owner) {
                    session_state(&live.jwt_token)
                } else {
                    match read_parked(txn, &owner_key(&owner))? {
                        Some(parked) => session_state(&parked.jwt_token),
                        None => SavedSessionState::None,
                    }
                };
                Ok(SavedAccount {
                    server_url: owner.server_url,
                    username: owner.username,
                    session,
                })
            })
            .collect()
    })
}

/// The session saved for `owner`, live or parked, for a resume.
pub fn saved_session(
    storage: &StateStorage,
    owner: &SessionOwner,
) -> Result<Option<LoadedSession>> {
    storage.transact(|txn| {
        let live = Live::read(txn)?;
        if live.is(owner) {
            return Ok(Some(LoadedSession {
                jwt_token: live.jwt_token,
                subsonic_credential: live.subsonic_credential,
                owner: live.owner,
            }));
        }
        Ok(
            read_parked(txn, &owner_key(owner))?.map(|parked| LoadedSession {
                jwt_token: parked.jwt_token,
                subsonic_credential: parked.subsonic_credential,
                owner: Some(owner.clone()),
            }),
        )
    })
}

/// What a launch starts from.
#[derive(Debug, Default)]
pub struct Startup {
    /// The saved accounts, for the login screen.
    pub accounts: Vec<SavedAccount>,
    /// The session to resume without a password, and the server and user to
    /// resume it as.
    pub resume: Option<(SessionOwner, LoadedSession)>,
}

/// Read what a launch needs: the account list, and the session to resume
/// given config.toml's pair (`None` when config.toml has none).
///
/// The live session resumes while config.toml still names its owner
/// ([`crate::credentials::resume_identity`]). When config.toml names another
/// saved account instead (edited by hand, or the app quit between leaving one
/// account and reaching the next), that account's own parked session resumes.
/// A session never goes to a server or user other than its own.
pub fn startup(storage: &StateStorage, config: Option<&(String, String)>) -> Startup {
    let accounts = match load(storage) {
        Ok(accounts) => accounts,
        Err(e) => {
            warn!(" [ACCOUNTS] Could not read the saved accounts: {e:#}");
            Vec::new()
        }
    };

    let live = crate::credentials::load_session_from(storage);
    let live_identity = live
        .as_ref()
        .and_then(|session| crate::credentials::resume_identity(config, session.owner.as_ref()));
    if let Some((session, (server_url, username))) = live.zip(live_identity) {
        return Startup {
            accounts,
            resume: Some((
                SessionOwner {
                    server_url,
                    username,
                },
                session,
            )),
        };
    }

    let parked = config.and_then(|(server_url, username)| {
        let owner = SessionOwner {
            server_url: server_url.clone(),
            username: username.clone(),
        };
        match saved_session(storage, &owner) {
            Ok(session) => session.map(|session| (owner, session)),
            Err(e) => {
                warn!(" [ACCOUNTS] Could not read the saved session: {e:#}");
                None
            }
        }
    });
    Startup {
        accounts,
        resume: parked,
    }
}

// ── Writes ──────────────────────────────────────────────────────────────────

/// A login or resume as `owner` succeeded: its session becomes the live one.
///
/// Another account's session still in the live keys is parked under its own
/// owner first, so it stays one click away; an unowned one (saved before
/// owners were stored) is replaced, as it always was. `owner` joins the list
/// if it is new.
pub fn activate_session(
    storage: &StateStorage,
    owner: &SessionOwner,
    jwt_token: &str,
    subsonic_credential: &str,
) -> Result<()> {
    storage.transact(|txn| {
        let live = Live::read(txn)?;
        if live.holds_session()
            && let Some(previous) = live.owner.as_ref()
            && !previous.is(&owner.server_url, &owner.username)
        {
            txn.put_json(
                &parked_key(&owner_key(previous)),
                &ParkedSession {
                    jwt_token: live.jwt_token.clone(),
                    subsonic_credential: live.subsonic_credential.clone(),
                },
            )?;
            ensure_listed(txn, previous)?;
        }
        txn.put_json(JWT_TOKEN, &jwt_token)?;
        txn.put_json(SUBSONIC_CREDENTIAL, &subsonic_credential)?;
        txn.put_json(SESSION_OWNER, owner)?;
        txn.remove(&parked_key(&owner_key(owner)))?;
        ensure_listed(txn, owner)
    })?;
    debug!(" [ACCOUNTS] Saved the live session");
    Ok(())
}

/// The user switched away from `owner`: keep its session (the tokens the
/// session holds in memory, which are the freshest) for the switch back, and
/// leave the live keys empty for the account that comes next.
///
/// With no tokens to keep this ends the session like [`end_session`].
pub fn park_session(
    storage: &StateStorage,
    owner: &SessionOwner,
    jwt_token: &str,
    subsonic_credential: &str,
) -> Result<()> {
    if jwt_token.is_empty() || subsonic_credential.is_empty() {
        return end_session(storage, owner);
    }
    storage.transact(|txn| {
        let live = Live::read(txn)?;
        txn.put_json(
            &parked_key(&owner_key(owner)),
            &ParkedSession {
                jwt_token: jwt_token.to_owned(),
                subsonic_credential: subsonic_credential.to_owned(),
            },
        )?;
        if live.is(owner) || live.is_unowned() {
            Live::clear(txn)?;
        }
        ensure_listed(txn, owner)
    })?;
    debug!(" [ACCOUNTS] Parked a session");
    Ok(())
}

/// `owner`'s session is over (a logout, a session the server stopped taking,
/// a resume it refused): forget its tokens, live or parked, and nobody
/// else's. The account stays on the list and needs its password next time.
///
/// A live session saved before owners were stored goes too: only the resume
/// that follows config.toml can have been using it.
pub fn end_session(storage: &StateStorage, owner: &SessionOwner) -> Result<()> {
    storage.transact(|txn| end_session_in(txn, owner))?;
    info!(" [ACCOUNTS] Cleared a saved session");
    Ok(())
}

fn end_session_in(txn: &mut StorageTxn<'_, '_>, owner: &SessionOwner) -> Result<()> {
    let live = Live::read(txn)?;
    if live.is(owner) || live.is_unowned() {
        Live::clear(txn)?;
    }
    txn.remove(&parked_key(&owner_key(owner)))
}

/// Take `owner` off the list and forget its saved session. Its parked queue
/// stays, so adding the account again brings the queue back.
pub fn remove(storage: &StateStorage, owner: &SessionOwner) -> Result<()> {
    storage.transact(|txn| {
        let live = Live::read(txn)?;
        if live.is(owner) {
            Live::clear(txn)?;
        }
        txn.remove(&parked_key(&owner_key(owner)))?;
        let mut list = list_or_seed(txn)?;
        let key = owner_key(owner);
        list.retain(|known| known.key() != key);
        txn.put_json(SAVED_ACCOUNTS, &list)
    })?;
    info!(" [ACCOUNTS] Removed a saved account");
    Ok(())
}

/// Where a session's own late write went.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SessionWrite {
    /// Into the live session, which is still this owner's.
    Live,
    /// Into this owner's parked session: the user has switched away.
    Parked,
    /// Nowhere: this owner has no saved session any more (logged out,
    /// removed), and a late write must not bring one back.
    Dropped,
}

/// Persist a JWT the server refreshed for `owner`'s session
/// (`X-ND-Authorization`). The answer that carries it can arrive after the
/// user switched to another account, so the owner is checked in the same
/// transaction as the write.
pub fn save_refreshed_jwt(
    storage: &StateStorage,
    owner: &SessionOwner,
    jwt_token: &str,
) -> Result<SessionWrite> {
    let written = storage.transact(|txn| {
        if Live::read(txn)?.is(owner) {
            txn.put_json(JWT_TOKEN, &jwt_token)?;
            return Ok(SessionWrite::Live);
        }
        let key = owner_key(owner);
        let Some(mut parked) = read_parked(txn, &key)? else {
            return Ok(SessionWrite::Dropped);
        };
        jwt_token.clone_into(&mut parked.jwt_token);
        txn.put_json(&parked_key(&key), &parked)?;
        Ok(SessionWrite::Parked)
    })?;
    debug!(" [ACCOUNTS] Refreshed JWT: {written:?}");
    Ok(written)
}

/// Persist the `/rest` credential `owner`'s session moved to mid-run (a
/// resumed token session that took an API key), leaving its JWT alone: the
/// JWT on disk is whatever the refresh policy last persisted and must not be
/// rolled back. Owner-checked like [`save_refreshed_jwt`].
pub fn save_upgraded_credential(
    storage: &StateStorage,
    owner: &SessionOwner,
    subsonic_credential: &str,
) -> Result<SessionWrite> {
    let written = storage.transact(|txn| {
        if Live::read(txn)?.is(owner) {
            txn.put_json(SUBSONIC_CREDENTIAL, &subsonic_credential)?;
            return Ok(SessionWrite::Live);
        }
        let key = owner_key(owner);
        let Some(mut parked) = read_parked(txn, &key)? else {
            return Ok(SessionWrite::Dropped);
        };
        subsonic_credential.clone_into(&mut parked.subsonic_credential);
        txn.put_json(&parked_key(&key), &parked)?;
        Ok(SessionWrite::Parked)
    })?;
    debug!(" [ACCOUNTS] Upgraded credential: {written:?}");
    Ok(written)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::services::storage_keys::{QUEUE_OWNER, QUEUE_SLOT_PREFIX};

    fn storage() -> (StateStorage, tempfile::TempDir) {
        let temp = tempfile::TempDir::new().expect("temp dir");
        let storage = StateStorage::new(temp.path().join("accounts.redb")).expect("storage");
        (storage, temp)
    }

    fn owner(server_url: &str, username: &str) -> SessionOwner {
        SessionOwner {
            server_url: server_url.into(),
            username: username.into(),
        }
    }

    fn alice() -> SessionOwner {
        owner("https://music.example.com", "alice")
    }

    fn bob() -> SessionOwner {
        owner("http://localhost:4533", "bob")
    }

    /// Base64url without padding, for building a JWT payload.
    fn base64url(input: &[u8]) -> String {
        const ALPHABET: &[u8; 64] =
            b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789-_";
        let mut out = String::new();
        for chunk in input.chunks(3) {
            let n = chunk
                .iter()
                .enumerate()
                .fold(0_u32, |n, (i, b)| n | (u32::from(*b) << (16 - 8 * i)));
            for i in 0..=chunk.len() {
                out.push(ALPHABET[((n >> (18 - 6 * i)) & 63) as usize] as char);
            }
        }
        out
    }

    /// A JWT whose payload carries `exp` (unsigned: nothing here verifies).
    fn jwt(exp: i64) -> String {
        let payload = base64url(format!("{{\"exp\":{exp}}}").as_bytes());
        format!("e30.{payload}.sig")
    }

    fn live(storage: &StateStorage) -> Option<LoadedSession> {
        crate::credentials::load_session_from(storage)
    }

    fn labels(storage: &StateStorage) -> Vec<String> {
        load(storage)
            .unwrap()
            .iter()
            .map(SavedAccount::label)
            .collect()
    }

    fn state_of(storage: &StateStorage, who: &SessionOwner) -> SavedSessionState {
        load(storage)
            .unwrap()
            .into_iter()
            .find(|account| account.is(who))
            .expect("the account is listed")
            .session
    }

    #[test]
    fn a_login_lists_the_account_and_saves_its_session() {
        let (storage, _dir) = storage();
        activate_session(&storage, &alice(), &jwt(1000), "u=alice&s=a&t=b").unwrap();

        assert_eq!(labels(&storage), vec!["alice@music.example.com"]);
        assert_eq!(state_of(&storage, &alice()), SavedSessionState::Until(1000));
        let session = live(&storage).expect("a live session");
        assert_eq!(session.owner, Some(alice()));
        assert_eq!(session.subsonic_credential, "u=alice&s=a&t=b");
    }

    /// The order is the order accounts were added, whichever is in use.
    #[test]
    fn accounts_keep_the_order_they_were_added_in() {
        let (storage, _dir) = storage();
        activate_session(&storage, &alice(), &jwt(1), "a").unwrap();
        park_session(&storage, &alice(), &jwt(1), "a").unwrap();
        activate_session(&storage, &bob(), &jwt(2), "b").unwrap();
        park_session(&storage, &bob(), &jwt(2), "b").unwrap();
        activate_session(&storage, &alice(), &jwt(3), "a").unwrap();

        assert_eq!(
            labels(&storage),
            vec!["alice@music.example.com", "bob@localhost:4533"]
        );
    }

    /// The same account spelled another way is the same row.
    #[test]
    fn a_respelled_account_is_not_listed_twice() {
        let (storage, _dir) = storage();
        activate_session(&storage, &alice(), &jwt(1), "a").unwrap();
        let respelled = owner("https://Music.Example.com/", "Alice");
        activate_session(&storage, &respelled, &jwt(2), "a").unwrap();

        assert_eq!(labels(&storage), vec!["Alice@music.example.com"]);
    }

    #[test]
    fn a_switch_parks_one_session_and_brings_the_other_back() {
        let (storage, _dir) = storage();
        activate_session(&storage, &alice(), &jwt(100), "cred-a").unwrap();

        // Away from alice: her freshest tokens are kept, the live keys empty.
        park_session(&storage, &alice(), &jwt(150), "cred-a2").unwrap();
        assert!(live(&storage).is_none());
        assert_eq!(state_of(&storage, &alice()), SavedSessionState::Until(150));

        activate_session(&storage, &bob(), &jwt(200), "cred-b").unwrap();
        assert_eq!(live(&storage).unwrap().owner, Some(bob()));

        // And back.
        park_session(&storage, &bob(), &jwt(250), "cred-b").unwrap();
        let back = saved_session(&storage, &alice())
            .unwrap()
            .expect("alice's parked session");
        assert_eq!(back.jwt_token, jwt(150));
        assert_eq!(back.subsonic_credential, "cred-a2");
        activate_session(
            &storage,
            &alice(),
            &back.jwt_token,
            &back.subsonic_credential,
        )
        .unwrap();
        assert_eq!(live(&storage).unwrap().owner, Some(alice()));
        assert_eq!(state_of(&storage, &bob()), SavedSessionState::Until(250));
        assert!(
            saved_session(&storage, &bob()).unwrap().is_some(),
            "bob's stays one click away"
        );
    }

    /// The interlock this module exists for: account A's refreshed JWT, still
    /// on its way when the user switched to B, must not become B's JWT.
    #[test]
    fn a_stragglers_refreshed_jwt_never_lands_in_the_next_accounts_session() {
        let (storage, _dir) = storage();
        activate_session(&storage, &alice(), &jwt(100), "cred-a").unwrap();
        park_session(&storage, &alice(), &jwt(100), "cred-a").unwrap();
        activate_session(&storage, &bob(), &jwt(200), "cred-b").unwrap();

        // alice's last native answer lands now.
        let written = save_refreshed_jwt(&storage, &alice(), &jwt(999)).unwrap();

        assert_eq!(written, SessionWrite::Parked);
        let bobs = live(&storage).expect("bob's live session");
        assert_eq!(bobs.owner, Some(bob()));
        assert_eq!(bobs.jwt_token, jwt(200), "bob's JWT is untouched");
        assert_eq!(
            saved_session(&storage, &alice())
                .unwrap()
                .unwrap()
                .jwt_token,
            jwt(999),
            "alice's parked session takes her newer JWT"
        );
    }

    #[test]
    fn a_stragglers_credential_upgrade_follows_its_owner() {
        let (storage, _dir) = storage();
        activate_session(&storage, &alice(), &jwt(100), "u=alice&s=a&t=b").unwrap();
        park_session(&storage, &alice(), &jwt(100), "u=alice&s=a&t=b").unwrap();
        activate_session(&storage, &bob(), &jwt(200), "cred-b").unwrap();

        let written = save_upgraded_credential(&storage, &alice(), "apiKey=nds_a").unwrap();

        assert_eq!(written, SessionWrite::Parked);
        assert_eq!(live(&storage).unwrap().subsonic_credential, "cred-b");
        let parked = saved_session(&storage, &alice()).unwrap().unwrap();
        assert_eq!(parked.subsonic_credential, "apiKey=nds_a");
        assert_eq!(parked.jwt_token, jwt(100), "the JWT is not rolled back");
    }

    /// A late write must not bring back a session the user ended.
    #[test]
    fn a_late_write_after_logout_or_removal_is_dropped() {
        let (storage, _dir) = storage();
        activate_session(&storage, &alice(), &jwt(100), "cred-a").unwrap();
        end_session(&storage, &alice()).unwrap();

        assert_eq!(
            save_refreshed_jwt(&storage, &alice(), &jwt(999)).unwrap(),
            SessionWrite::Dropped
        );
        assert_eq!(
            save_upgraded_credential(&storage, &alice(), "apiKey=x").unwrap(),
            SessionWrite::Dropped
        );
        assert!(live(&storage).is_none());
        assert!(saved_session(&storage, &alice()).unwrap().is_none());
        assert_eq!(state_of(&storage, &alice()), SavedSessionState::None);
    }

    #[test]
    fn a_live_sessions_own_writes_land_live() {
        let (storage, _dir) = storage();
        activate_session(&storage, &alice(), &jwt(100), "u=alice&s=a&t=b").unwrap();

        assert_eq!(
            save_refreshed_jwt(&storage, &alice(), &jwt(300)).unwrap(),
            SessionWrite::Live
        );
        assert_eq!(
            save_upgraded_credential(&storage, &alice(), "apiKey=nds_a").unwrap(),
            SessionWrite::Live
        );
        let session = live(&storage).unwrap();
        assert_eq!(session.jwt_token, jwt(300));
        assert_eq!(session.subsonic_credential, "apiKey=nds_a");
        assert_eq!(session.owner, Some(alice()));
    }

    /// A refused resume of the account being switched TO clears only that
    /// account: the one the user came from stays parked.
    #[test]
    fn ending_one_accounts_session_leaves_the_others() {
        let (storage, _dir) = storage();
        activate_session(&storage, &alice(), &jwt(100), "cred-a").unwrap();
        park_session(&storage, &alice(), &jwt(100), "cred-a").unwrap();
        activate_session(&storage, &bob(), &jwt(200), "cred-b").unwrap();
        park_session(&storage, &bob(), &jwt(200), "cred-b").unwrap();

        // The switch back to alice is refused by her server.
        end_session(&storage, &alice()).unwrap();

        assert!(saved_session(&storage, &alice()).unwrap().is_none());
        assert_eq!(state_of(&storage, &alice()), SavedSessionState::None);
        assert!(saved_session(&storage, &bob()).unwrap().is_some());

        // And ending a parked account never clears the live one.
        activate_session(&storage, &bob(), &jwt(200), "cred-b").unwrap();
        end_session(&storage, &alice()).unwrap();
        assert_eq!(live(&storage).unwrap().owner, Some(bob()));
    }

    /// Logout keeps the account on the list, needing its password.
    #[test]
    fn a_logout_keeps_the_account_listed() {
        let (storage, _dir) = storage();
        activate_session(&storage, &alice(), &jwt(100), "cred-a").unwrap();
        end_session(&storage, &alice()).unwrap();

        assert_eq!(labels(&storage), vec!["alice@music.example.com"]);
        let account = &load(&storage).unwrap()[0];
        assert!(account.needs_password(0));
        // Cleared the way every build reads as "no session".
        let stored_jwt: Option<String> = storage.load(JWT_TOKEN).unwrap();
        assert_eq!(stored_jwt.as_deref(), Some(""));
        let stored_owner: Option<SessionOwner> = storage.load(SESSION_OWNER).unwrap();
        assert_eq!(stored_owner, None, "the owner goes with the tokens");
    }

    /// The teardown's ordering: a tracked writer still running when the
    /// session ends is drained to completion BEFORE the session is cleared,
    /// so the clear is the last write and no token survives a logout.
    #[tokio::test(start_paused = true)]
    async fn ending_a_session_after_the_drain_wins_over_an_in_flight_writer() {
        use std::{
            sync::{
                Arc,
                atomic::{AtomicBool, Ordering},
            },
            time::Duration,
        };

        use crate::services::task_manager::{TASK_DRAIN_BUDGET, TaskManager};

        let (storage, _dir) = storage();
        activate_session(&storage, &alice(), &jwt(100), "cred-a").unwrap();

        // It does not stop at the token, so it stands in for a writer that
        // is past its last await when the teardown starts.
        let tm = TaskManager::new();
        let storage_clone = storage.clone();
        let wrote = Arc::new(AtomicBool::new(false));
        let wrote2 = wrote.clone();
        tm.spawn_cancellable("straggler_save", move |_token| async move {
            tokio::time::sleep(Duration::from_millis(20)).await;
            save_refreshed_jwt(&storage_clone, &alice(), "STALE_JWT").expect("straggler write");
            wrote2.store(true, Ordering::SeqCst);
        });

        let _clean = tm.shutdown_all(TASK_DRAIN_BUDGET).await;
        assert!(
            wrote.load(Ordering::SeqCst),
            "the drain must wait for the straggler's write"
        );
        end_session(&storage, &alice()).unwrap();

        assert!(live(&storage).is_none());
        let stored_jwt: Option<String> = storage.load(JWT_TOKEN).unwrap();
        assert_eq!(stored_jwt.as_deref(), Some(""));
    }

    #[test]
    fn removing_an_account_forgets_its_session_and_keeps_its_queue() {
        let (storage, _dir) = storage();
        activate_session(&storage, &alice(), &jwt(100), "cred-a").unwrap();
        park_session(&storage, &alice(), &jwt(100), "cred-a").unwrap();
        activate_session(&storage, &bob(), &jwt(200), "cred-b").unwrap();
        let queue_key = format!(
            "{QUEUE_SLOT_PREFIX}{SEP}{}{SEP}order",
            owner_key(&alice()).key()
        );
        storage.save(&queue_key, &"alice's queue").unwrap();

        remove(&storage, &alice()).unwrap();

        assert_eq!(labels(&storage), vec!["bob@localhost:4533"]);
        assert!(saved_session(&storage, &alice()).unwrap().is_none());
        assert_eq!(live(&storage).unwrap().owner, Some(bob()));
        assert!(
            storage.load_raw(&queue_key).unwrap().is_some(),
            "the parked queue stays for when the account is added again"
        );
    }

    /// A login while another account's session still sits in the live keys
    /// (config.toml was edited to name another server) parks it instead of
    /// overwriting its only copy.
    #[test]
    fn a_login_over_another_accounts_live_session_parks_it() {
        let (storage, _dir) = storage();
        activate_session(&storage, &alice(), &jwt(100), "cred-a").unwrap();
        activate_session(&storage, &bob(), &jwt(200), "cred-b").unwrap();

        assert_eq!(live(&storage).unwrap().owner, Some(bob()));
        let alices = saved_session(&storage, &alice()).unwrap().unwrap();
        assert_eq!(alices.subsonic_credential, "cred-a");
    }

    #[test]
    fn needs_password_follows_the_jwts_own_expiry() {
        let account = |session| SavedAccount {
            server_url: "https://m".into(),
            username: "a".into(),
            session,
        };
        assert!(account(SavedSessionState::None).needs_password(0));
        assert!(!account(SavedSessionState::Until(100)).needs_password(99));
        assert!(account(SavedSessionState::Until(100)).needs_password(100));
        // A token that names no expiry is the server's to judge.
        assert!(!account(SavedSessionState::Unknown).needs_password(i64::MAX));

        let (storage, _dir) = storage();
        activate_session(&storage, &alice(), "not-a-jwt", "cred").unwrap();
        assert_eq!(state_of(&storage, &alice()), SavedSessionState::Unknown);
    }

    // ── First run on an existing store ──────────────────────────────────

    /// Updating nokkvi with a session saved by the build before: the account
    /// in use is listed without logging in again.
    #[test]
    fn an_existing_session_seeds_the_list() {
        let (storage, _dir) = storage();
        storage.save(JWT_TOKEN, &jwt(500)).unwrap();
        storage.save(SUBSONIC_CREDENTIAL, &"cred").unwrap();
        storage.save(SESSION_OWNER, &alice()).unwrap();

        assert_eq!(labels(&storage), vec!["alice@music.example.com"]);
        assert_eq!(state_of(&storage, &alice()), SavedSessionState::Until(500));
    }

    /// Servers whose queues are parked were logged in to before: they are
    /// listed too, needing their password.
    #[test]
    fn parked_queues_seed_the_list_once() {
        let (storage, _dir) = storage();
        let demo = QueueOwner::new("https://demo.navidrome.org", "Demo");
        let local = QueueOwner::new("http://localhost:4533", "foogs");
        storage.save(QUEUE_OWNER, &local.key()).unwrap();
        for part in ["order", "songs", "playlist"] {
            storage
                .save(
                    &format!("{QUEUE_SLOT_PREFIX}{SEP}{}{SEP}{part}", demo.key()),
                    &0_u8,
                )
                .unwrap();
        }

        assert_eq!(
            labels(&storage),
            vec!["foogs@localhost:4533", "demo@demo.navidrome.org"]
        );
        assert!(load(&storage).unwrap().iter().all(|a| a.needs_password(0)));

        // Seeded once: a removed account does not come back from its queue.
        remove(&storage, &owner("https://demo.navidrome.org", "demo")).unwrap();
        assert_eq!(labels(&storage), vec!["foogs@localhost:4533"]);
    }

    /// A list that can no longer be read is started again from what storage
    /// holds, the parked sessions included: one that nothing lists could be
    /// neither switched to nor removed, its tokens left on disk.
    #[test]
    fn an_unreadable_list_is_rebuilt_with_every_saved_session() {
        let (storage, _dir) = storage();
        activate_session(&storage, &alice(), &jwt(100), "cred-a").unwrap();
        park_session(&storage, &alice(), &jwt(100), "cred-a").unwrap();
        activate_session(&storage, &bob(), &jwt(200), "cred-b").unwrap();
        storage.save(SAVED_ACCOUNTS, &"not a list").unwrap();

        let accounts = load(&storage).unwrap();

        let names: Vec<String> = accounts.iter().map(SavedAccount::label).collect();
        assert_eq!(names, vec!["bob@localhost:4533", "alice@music.example.com"]);
        assert!(
            accounts.iter().all(|account| !account.needs_password(0)),
            "both sessions are still usable"
        );
        remove(&storage, &alice()).unwrap();
        assert!(saved_session(&storage, &alice()).unwrap().is_none());
    }

    #[test]
    fn an_empty_store_has_no_accounts() {
        let (storage, _dir) = storage();
        assert!(load(&storage).unwrap().is_empty());
    }

    // ── Startup ─────────────────────────────────────────────────────────

    fn pair(owner: &SessionOwner) -> (String, String) {
        (owner.server_url.clone(), owner.username.clone())
    }

    #[test]
    fn startup_resumes_the_live_session_config_names() {
        let (storage, _dir) = storage();
        activate_session(&storage, &alice(), &jwt(100), "cred-a").unwrap();

        let startup = startup(&storage, Some(&pair(&alice())));

        let (who, session) = startup.resume.expect("a resume");
        assert_eq!(who, alice());
        assert_eq!(session.subsonic_credential, "cred-a");
        assert_eq!(startup.accounts.len(), 1);
    }

    /// config.toml names a saved account other than the live one: that
    /// account resumes from its own parked session, never the live tokens.
    #[test]
    fn startup_resumes_the_parked_session_of_the_account_config_names() {
        let (storage, _dir) = storage();
        activate_session(&storage, &alice(), &jwt(100), "cred-a").unwrap();
        park_session(&storage, &alice(), &jwt(100), "cred-a").unwrap();
        activate_session(&storage, &bob(), &jwt(200), "cred-b").unwrap();

        let startup = startup(&storage, Some(&pair(&alice())));

        let (who, session) = startup.resume.expect("a resume");
        assert_eq!(who, alice());
        assert_eq!(session.subsonic_credential, "cred-a");
    }

    /// The app quit after parking one account and before reaching the next:
    /// the live keys are empty and config.toml still names the parked one.
    #[test]
    fn startup_after_an_unfinished_switch_resumes_the_account_left() {
        let (storage, _dir) = storage();
        activate_session(&storage, &alice(), &jwt(100), "cred-a").unwrap();
        park_session(&storage, &alice(), &jwt(100), "cred-a").unwrap();

        let startup = startup(&storage, Some(&pair(&alice())));

        assert_eq!(startup.resume.expect("a resume").0, alice());
    }

    #[test]
    fn startup_resumes_nothing_for_an_account_without_a_session() {
        let (storage, _dir) = storage();
        activate_session(&storage, &alice(), &jwt(100), "cred-a").unwrap();
        let carol = owner("https://music.example.com", "carol");

        let startup = startup(&storage, Some(&pair(&carol)));

        assert!(startup.resume.is_none(), "alice's tokens stay home");
        assert_eq!(startup.accounts.len(), 1);
    }

    /// A session saved before owners were stored follows config.toml, as it
    /// always did, and a refused resume clears it.
    #[test]
    fn a_session_without_an_owner_still_resumes_and_can_be_ended() {
        let (storage, _dir) = storage();
        storage.save(JWT_TOKEN, &jwt(100)).unwrap();
        storage.save(SUBSONIC_CREDENTIAL, &"u=a&s=b&t=c").unwrap();

        let startup = startup(&storage, Some(&pair(&alice())));
        assert_eq!(startup.resume.expect("a resume").0, alice());

        end_session(&storage, &alice()).unwrap();
        assert!(live(&storage).is_none());
    }

    // ── Naming an account ───────────────────────────────────────────────

    #[test]
    fn host_drops_the_scheme_and_keeps_port_and_path() {
        assert_eq!(
            display_host("https://music.example.com"),
            "music.example.com"
        );
        assert_eq!(display_host("http://localhost:4533/"), "localhost:4533");
        assert_eq!(
            display_host("https://example.com/navidrome/"),
            "example.com/navidrome"
        );
        assert_eq!(display_host("not a url"), "not a url");
    }

    #[test]
    fn find_takes_user_at_host_or_user_at_url() {
        let accounts = vec![
            SavedAccount {
                server_url: "http://localhost:4533".into(),
                username: "foogs".into(),
                session: SavedSessionState::None,
            },
            SavedAccount {
                server_url: "https://demo.navidrome.org".into(),
                username: "demo".into(),
                session: SavedSessionState::None,
            },
            SavedAccount {
                server_url: "http://localhost:4533".into(),
                username: "me@home".into(),
                session: SavedSessionState::None,
            },
        ];
        let label = |spec| find(&accounts, spec).map(SavedAccount::label);

        assert_eq!(
            label("foogs@localhost:4533").unwrap(),
            "foogs@localhost:4533"
        );
        assert_eq!(
            label("Demo@DEMO.navidrome.org").unwrap(),
            "demo@demo.navidrome.org"
        );
        assert_eq!(
            label("demo@https://demo.navidrome.org/").unwrap(),
            "demo@demo.navidrome.org"
        );
        // A username with an `@` splits at the last one.
        assert_eq!(
            label("me@home@localhost:4533").unwrap(),
            "me@home@localhost:4533"
        );
        assert_eq!(
            label("nobody@localhost:4533"),
            Err(FindAccountError::NotFound)
        );
        assert_eq!(label("foogs"), Err(FindAccountError::Malformed));
        assert_eq!(label("@localhost:4533"), Err(FindAccountError::Malformed));
    }

    #[test]
    fn find_refuses_a_host_two_accounts_share() {
        let accounts = vec![
            SavedAccount {
                server_url: "http://music.example.com".into(),
                username: "a".into(),
                session: SavedSessionState::None,
            },
            SavedAccount {
                server_url: "https://music.example.com".into(),
                username: "a".into(),
                session: SavedSessionState::None,
            },
        ];
        assert_eq!(
            find(&accounts, "a@music.example.com").map(SavedAccount::label),
            Err(FindAccountError::Ambiguous)
        );
        assert_eq!(
            find(&accounts, "a@https://music.example.com")
                .unwrap()
                .server_url,
            "https://music.example.com"
        );
    }

    /// Nothing that holds a session's tokens prints them: what a launch
    /// resumes leaves them out, and a parked session can't be printed at all.
    #[test]
    fn no_session_prints_its_tokens() {
        use std::{fmt::Debug, marker::PhantomData};

        let (storage, _dir) = storage();
        let hidden = "apiKey=nds_HIDE";
        activate_session(&storage, &alice(), "JWT_HIDE.x.y", hidden).unwrap();
        let launch = startup(&storage, None);
        assert!(launch.resume.is_some(), "the launch carries the session");
        let debug = format!("{launch:?}");
        assert!(debug.contains("alice"));
        assert!(!debug.contains("HIDE"), "{debug}");

        // For a type that has Debug the inherent const wins over the trait's.
        trait Unprintable {
            const PRINTS: bool = false;
        }
        struct Type<T>(PhantomData<T>);
        impl<T> Unprintable for Type<T> {}
        impl<T: Debug> Type<T> {
            const PRINTS: bool = true;
        }
        let prints = [Type::<SavedAccount>::PRINTS, Type::<ParkedSession>::PRINTS];
        assert_eq!(prints, [true, false], "a parked session has no Debug");
    }
}
