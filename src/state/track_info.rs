//! What the pane layout's Track Info panel lists under the playing song's
//! name: the rows Get Info shows for it, fetched once per song.

/// The rows of the song the Track Info panel shows, and the fetch for them.
///
/// Level-set from the playback tick ([`Self::plan`]): a song the panel has
/// room to list is asked about once, its rows shown when they land, and
/// asked about again only when the server says the song changed (a rating,
/// a star, a scrobble's play count). A song that could not be read is left
/// alone for that play, so nothing is re-planned every tick.
#[derive(Debug, Default)]
pub(crate) struct TrackInfoState {
    /// The song the rows are for, or are being fetched for.
    song_id: Option<String>,
    /// `(label, value)` as Get Info lists them; empty until an answer lands.
    rows: Vec<(String, String)>,
    /// The song a fetch is in flight for.
    in_flight: Option<String>,
    /// Nothing more to ask about `song_id`: its rows landed, or its fetch
    /// failed.
    settled: bool,
}

impl TrackInfoState {
    /// The panel wants `song`'s rows (`None`: it shows no table, or nothing
    /// that has one plays). Returns the song to fetch, when there is one to
    /// fetch now. A change of song drops the old rows at once: they would
    /// read as the new song's under its name.
    pub(crate) fn plan(&mut self, song: Option<&str>) -> Option<String> {
        let song = song?;
        if self.song_id.as_deref() != Some(song) {
            self.song_id = Some(song.to_string());
            self.rows.clear();
            self.settled = false;
        }
        if self.settled || self.in_flight.as_deref() == Some(song) {
            return None;
        }
        self.in_flight = Some(song.to_string());
        Some(song.to_string())
    }

    /// The fetch for `song` ended, with its rows or without. An answer for
    /// a song the panel has since left is dropped.
    pub(crate) fn land(&mut self, song: &str, rows: Option<Vec<(String, String)>>) {
        if self.in_flight.as_deref() == Some(song) {
            self.in_flight = None;
        }
        if self.song_id.as_deref() != Some(song) {
            return;
        }
        self.settled = true;
        if let Some(rows) = rows {
            self.rows = rows;
        }
    }

    /// The server changed `songs` (or everything, `wildcard`): the shown
    /// song's rows are asked for again at the next tick. They stay on
    /// screen until the new ones land.
    pub(crate) fn server_changed(&mut self, songs: &[String], wildcard: bool) {
        if wildcard
            || self
                .song_id
                .as_ref()
                .is_some_and(|shown| songs.contains(shown))
        {
            self.settled = false;
        }
    }

    /// The rows to list for `song`: none while they are on their way, or
    /// when they are another song's.
    pub(crate) fn rows_for(&self, song: Option<&str>) -> &[(String, String)] {
        if song.is_some() && self.song_id.as_deref() == song {
            &self.rows
        } else {
            &[]
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rows(value: &str) -> Vec<(String, String)> {
        vec![("Year".to_string(), value.to_string())]
    }

    #[test]
    fn a_song_is_asked_about_once() {
        let mut state = TrackInfoState::default();
        assert_eq!(state.plan(Some("a")).as_deref(), Some("a"));
        // In flight: the next ticks ask nothing.
        assert_eq!(state.plan(Some("a")), None);
        state.land("a", Some(rows("1999")));
        assert_eq!(state.plan(Some("a")), None);
        assert_eq!(state.rows_for(Some("a")), rows("1999").as_slice());
    }

    #[test]
    fn a_new_song_drops_the_old_rows_at_once() {
        let mut state = TrackInfoState::default();
        let _ = state.plan(Some("a"));
        state.land("a", Some(rows("1999")));
        assert_eq!(state.plan(Some("b")).as_deref(), Some("b"));
        assert!(state.rows_for(Some("b")).is_empty());
        // And never shows them under another song's name.
        assert!(state.rows_for(Some("a")).is_empty());
    }

    #[test]
    fn a_late_answer_for_a_song_since_left_is_dropped() {
        let mut state = TrackInfoState::default();
        let _ = state.plan(Some("a"));
        let _ = state.plan(Some("b"));
        state.land("a", Some(rows("1999")));
        assert!(state.rows_for(Some("b")).is_empty());
        // b's own fetch is still the one in flight.
        assert_eq!(state.plan(Some("b")), None);
        state.land("b", Some(rows("2004")));
        assert_eq!(state.rows_for(Some("b")), rows("2004").as_slice());
    }

    #[test]
    fn a_failed_fetch_is_not_asked_again_for_that_play() {
        let mut state = TrackInfoState::default();
        let _ = state.plan(Some("a"));
        state.land("a", None);
        assert_eq!(state.plan(Some("a")), None);
        // The song after it is asked about as usual.
        assert_eq!(state.plan(Some("b")).as_deref(), Some("b"));
    }

    #[test]
    fn a_server_change_to_the_shown_song_asks_again_and_keeps_the_rows_meanwhile() {
        let mut state = TrackInfoState::default();
        let _ = state.plan(Some("a"));
        state.land("a", Some(rows("3 plays")));

        state.server_changed(&["other".to_string()], false);
        assert_eq!(state.plan(Some("a")), None);

        state.server_changed(&["a".to_string()], false);
        assert_eq!(state.plan(Some("a")).as_deref(), Some("a"));
        assert_eq!(state.rows_for(Some("a")), rows("3 plays").as_slice());
        state.land("a", Some(rows("4 plays")));
        assert_eq!(state.rows_for(Some("a")), rows("4 plays").as_slice());

        state.server_changed(&[], true);
        assert_eq!(state.plan(Some("a")).as_deref(), Some("a"));
    }

    #[test]
    fn a_panel_with_no_table_asks_nothing_and_keeps_what_it_has() {
        let mut state = TrackInfoState::default();
        assert_eq!(state.plan(None), None);
        let _ = state.plan(Some("a"));
        state.land("a", Some(rows("1999")));
        assert_eq!(state.plan(None), None);
        // Shown again on the same song: nothing to fetch.
        assert_eq!(state.plan(Some("a")), None);
        assert_eq!(state.rows_for(Some("a")), rows("1999").as_slice());
    }
}
