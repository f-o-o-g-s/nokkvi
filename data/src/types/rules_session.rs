//! Rules-session domain state (iced-free) — what the UI's rules editor
//! session is ABOUT, as opposed to how it renders (`src/state/` owns that).

use serde_json::Value;

use crate::{backend::playlists::PlaylistUIViewData, types::playlist::Playlist};

/// The fields a rules save overwrites, as the server last held them: what
/// Save compares against the server's current playlist, so it refuses to
/// clobber an edit made elsewhere.
///
/// Never `updatedAt`: reading a smart playlist's tracks makes Navidrome
/// re-evaluate it when due and stamp `updatedAt`, so a row goes stale by being
/// looked at (the Playlists collage reads them), while a public flip on the
/// server stamps nothing.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RulesBaseline {
    pub name: String,
    pub comment: String,
    pub public: bool,
    /// The raw criteria (`None` for a regular playlist; never `Some(Null)`).
    pub rules: Option<Value>,
}

impl RulesBaseline {
    /// Whether the server's playlist holds something else by now.
    pub fn differs_from(&self, current: &Playlist) -> bool {
        *self != Self::from(current)
    }
}

impl From<&Playlist> for RulesBaseline {
    fn from(playlist: &Playlist) -> Self {
        Self {
            name: playlist.name.clone(),
            comment: playlist.comment.clone(),
            public: playlist.public,
            rules: playlist.rules.clone().filter(|r| !r.is_null()),
        }
    }
}

impl From<&PlaylistUIViewData> for RulesBaseline {
    fn from(row: &PlaylistUIViewData) -> Self {
        Self {
            name: row.name.clone(),
            comment: row.comment.clone(),
            public: row.public,
            rules: row.rules.clone().filter(|r| !r.is_null()),
        }
    }
}

/// What a rules session edits.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RulesTarget {
    /// Creating a new smart playlist. Carries no name/public payload — the
    /// one-screen create flow seeds those in the session UI state
    /// (placeholder name, `public: false`) and the edit-bar collects them;
    /// the finalize is where the name lands.
    Create,
    /// Editing an existing smart playlist's rules.
    Edit {
        playlist_id: String,
        /// A scanner-synced file backs this playlist — its file's rules
        /// overwrite API rule edits on every scan while `sync` holds.
        file_backed: bool,
        sync: bool,
        /// What the server held when the session opened, last saved or last
        /// reloaded: Save surfaces the conflict flow when the server holds
        /// something else. `None` after "Overwrite anyway", which skips that.
        baseline: Option<RulesBaseline>,
    },
}

/// The private draft workspace playlist backing server-truth previews.
/// `None` until the first draft POST — which, for blank creates, happens at
/// the first validation-passing Preview press, never at session open.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DraftInfo {
    /// The draft playlist's server id.
    pub id: String,
    /// The strict-grammar marker comment the draft carries
    /// (`nokkvi-draft/<version> pid=<pid> ts=<ts>` — see
    /// [`crate::types::playlist::DraftMarker`]). Every draft write mints a
    /// fresh `ts`, so an actively-previewing session never ages out of the
    /// orphan sweep's protection.
    pub marker: String,
}

/// The display name every draft is created under — drafts ARE visible in
/// other clients (web UI, Feishin, phone) during a session; the name
/// self-explains a sighting.
pub const DRAFT_DISPLAY_NAME: &str = "nokkvi draft (safe to ignore)";

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    fn playlist(extra: Value) -> Playlist {
        let mut base = json!({
            "id": "sp1", "name": "Loved", "comment": "c", "public": false,
            "updatedAt": "T0", "songCount": 0,
            "rules": { "all": [ { "is": { "loved": true } } ], "limit": 50 },
        });
        for (k, v) in extra.as_object().expect("object") {
            base[k] = v.clone();
        }
        serde_json::from_value(base).expect("a playlist")
    }

    #[test]
    fn an_evaluation_is_not_an_edit() {
        let baseline = RulesBaseline::from(&playlist(json!({})));
        let evaluated = playlist(json!({
            "updatedAt": "T1", "evaluatedAt": "T1", "songCount": 12, "duration": 480.0,
        }));
        assert!(!baseline.differs_from(&evaluated));
    }

    #[test]
    fn every_field_a_save_overwrites_is_an_edit() {
        let baseline = RulesBaseline::from(&playlist(json!({})));
        for changed in [
            json!({ "name": "Renamed" }),
            json!({ "comment": "other" }),
            // Navidrome leaves `updatedAt` alone for this one.
            json!({ "public": true }),
            json!({ "rules": { "all": [ { "is": { "loved": false } } ], "limit": 50 } }),
            json!({ "rules": null }),
        ] {
            assert!(
                baseline.differs_from(&playlist(changed.clone())),
                "{changed}"
            );
        }
    }

    #[test]
    fn key_order_is_not_an_edit() {
        let baseline = RulesBaseline::from(&playlist(json!({})));
        let text = r#"{ "limit": 50, "all": [ { "is": { "loved": true } } ] }"#;
        let rules: Value = serde_json::from_str(text).expect("json");
        assert!(!baseline.differs_from(&playlist(json!({ "rules": rules }))));
    }

    #[test]
    fn the_list_row_and_the_record_agree() {
        let record = playlist(json!({}));
        let row = PlaylistUIViewData::from(&record);
        assert_eq!(RulesBaseline::from(&row), RulesBaseline::from(&record));
    }
}
