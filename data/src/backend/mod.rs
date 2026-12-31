//! TEA-aligned backend services — orchestration and domain state
//!
//! `AppService` is the top-level orchestrator composing `PlaybackController` and
//! per-domain services (Albums, Artists, Songs, Genres, Playlists, Queue, Settings, Auth).
//! Each service owns its API client and provides view-ready data.

pub mod albums;
pub mod app_service;
pub mod artists;
pub mod auth;
pub mod genres;
pub mod history;
pub mod instant_mix;
pub mod lazy_authed_service;
pub mod library_orchestrator;
pub mod listened_stats;
pub mod listens;
pub mod play_record;
pub mod playback_controller;
pub mod playlists;
pub mod queue;
pub mod queue_orchestrator;
pub mod settings;
pub mod songs;
pub mod year_in_music;

pub use library_orchestrator::LibraryOrchestrator;
pub use queue_orchestrator::QueueOrchestrator;

/// Trait for entities whose starred status can be updated.
/// Abstracts over field name differences (`starred` vs `is_starred`).
pub trait Starable {
    fn entity_id(&self) -> &str;
    fn set_starred(&mut self, starred: bool);
    /// Display name for debug logging (e.g. "title - artist" or "name")
    fn display_label(&self) -> String;
}

/// Trait for entities whose rating can be updated.
pub trait Ratable {
    fn entity_id(&self) -> &str;
    fn set_rating(&mut self, rating: Option<u32>);
    fn display_label(&self) -> String;
}

/// Update starred status for every matching entity in a slice: a queue can
/// hold the same song more than once, and each copy shows its heart.
/// Returns true if an entity was found and updated.
pub fn update_starred_in_list<T: Starable>(
    items: &mut [T],
    id: &str,
    starred: bool,
    entity_type: &str,
) -> bool {
    let mut found = false;
    for item in items.iter_mut().filter(|item| item.entity_id() == id) {
        item.set_starred(starred);
        tracing::debug!(
            "✅ Updated local {}: {} starred={}",
            entity_type,
            item.display_label(),
            starred
        );
        found = true;
    }
    found
}

/// Update rating for every matching entity in a slice (a song queued twice
/// shows its stars on both rows). Returns true if an entity was found and
/// updated.
pub fn update_rating_in_list<T: Ratable>(
    items: &mut [T],
    id: &str,
    rating: Option<u32>,
    entity_type: &str,
) -> bool {
    let mut found = false;
    for item in items.iter_mut().filter(|item| item.entity_id() == id) {
        item.set_rating(rating);
        tracing::debug!(
            "✅ Updated {}: {} rating={:?}",
            entity_type,
            item.display_label(),
            rating
        );
        found = true;
    }
    found
}

/// Trait for entities whose play count can be incremented.
pub trait PlayCountable {
    fn entity_id(&self) -> &str;
    fn play_count(&self) -> Option<u32>;
    fn set_play_count(&mut self, count: Option<u32>);
    fn display_label(&self) -> String;
}

/// Bump the play count of every matching entity in a slice by 1 (each copy
/// of a song queued twice is the same song). `None` becomes `Some(1)`.
/// Returns true if an entity was found.
pub fn increment_play_count_in_list<T: PlayCountable>(
    items: &mut [T],
    id: &str,
    entity_type: &str,
) -> bool {
    let mut found = false;
    for item in items.iter_mut().filter(|item| item.entity_id() == id) {
        let next = item.play_count().unwrap_or(0).saturating_add(1);
        item.set_play_count(Some(next));
        tracing::debug!(
            "✅ Bumped {}: {} play_count={}",
            entity_type,
            item.display_label(),
            next
        );
        found = true;
    }
    found
}

/// Flatten a participants map (role → artist list) into sorted display pairs.
/// Groups by role, appending sub-roles in parentheses like Feishin does.
/// Skips `albumartist` and `artist` roles (already shown as dedicated fields).
pub fn flatten_participants(
    participants: Option<&std::collections::HashMap<String, Vec<crate::types::album::Participant>>>,
) -> Vec<(String, String)> {
    let Some(map) = participants else {
        return Vec::new();
    };

    // Roles already displayed as dedicated fields — skip them
    const SKIP_ROLES: &[&str] = &["albumartist", "artist"];

    let mut pairs = Vec::new();
    for (role, artists) in map {
        if SKIP_ROLES.contains(&role.to_lowercase().as_str()) {
            continue;
        }
        // Group by sub-role
        let mut sub_groups: std::collections::BTreeMap<Option<String>, Vec<String>> =
            std::collections::BTreeMap::new();
        for artist in artists {
            sub_groups
                .entry(artist.sub_role.clone())
                .or_default()
                .push(artist.name.clone());
        }
        for (sub_role, names) in sub_groups {
            let label = match sub_role {
                Some(sr) if !sr.is_empty() => {
                    format!("{} ({})", titlecase_role(role), sr)
                }
                _ => titlecase_role(role),
            };
            let value = names.join(" • ");
            pairs.push((label, value));
        }
    }
    pairs.sort_by(|a, b| a.0.cmp(&b.0));
    pairs
}

/// Title-case a participant role name (e.g. "composer" → "Composer").
fn titlecase_role(s: &str) -> String {
    let mut chars = s.chars();
    match chars.next() {
        Some(c) => {
            let upper: String = c.to_uppercase().collect();
            format!("{upper}{}", chars.collect::<String>())
        }
        None => String::new(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A row in a list: the same song can sit in a queue twice.
    #[derive(Debug, Default)]
    struct Row {
        id: &'static str,
        starred: bool,
        rating: Option<u32>,
        plays: Option<u32>,
    }

    impl Starable for Row {
        fn entity_id(&self) -> &str {
            self.id
        }
        fn set_starred(&mut self, starred: bool) {
            self.starred = starred;
        }
        fn display_label(&self) -> String {
            self.id.to_owned()
        }
    }

    impl Ratable for Row {
        fn entity_id(&self) -> &str {
            self.id
        }
        fn set_rating(&mut self, rating: Option<u32>) {
            self.rating = rating;
        }
        fn display_label(&self) -> String {
            self.id.to_owned()
        }
    }

    impl PlayCountable for Row {
        fn entity_id(&self) -> &str {
            self.id
        }
        fn play_count(&self) -> Option<u32> {
            self.plays
        }
        fn set_play_count(&mut self, count: Option<u32>) {
            self.plays = count;
        }
        fn display_label(&self) -> String {
            self.id.to_owned()
        }
    }

    /// The song `a` queued twice, `b` between the copies.
    fn rows() -> Vec<Row> {
        ["a", "b", "a"]
            .into_iter()
            .map(|id| Row {
                id,
                ..Row::default()
            })
            .collect()
    }

    #[test]
    fn a_rating_reaches_every_copy_of_the_song() {
        let mut rows = rows();
        assert!(update_rating_in_list(&mut rows, "a", Some(4), "test"));
        let ratings: Vec<_> = rows.iter().map(|row| row.rating).collect();
        assert_eq!(ratings, [Some(4), None, Some(4)]);
    }

    #[test]
    fn a_star_reaches_every_copy_of_the_song() {
        let mut rows = rows();
        assert!(update_starred_in_list(&mut rows, "a", true, "test"));
        let starred: Vec<_> = rows.iter().map(|row| row.starred).collect();
        assert_eq!(starred, [true, false, true]);
    }

    #[test]
    fn a_play_reaches_every_copy_of_the_song() {
        let mut rows = rows();
        assert!(increment_play_count_in_list(&mut rows, "a", "test"));
        let plays: Vec<_> = rows.iter().map(|row| row.plays).collect();
        assert_eq!(plays, [Some(1), None, Some(1)]);
    }

    #[test]
    fn a_missing_song_changes_nothing() {
        let mut rows = rows();
        assert!(!update_rating_in_list(&mut rows, "c", Some(2), "test"));
        assert!(!update_starred_in_list(&mut rows, "c", true, "test"));
        assert!(!increment_play_count_in_list(&mut rows, "c", "test"));
        assert!(rows.iter().all(|row| row.rating.is_none() && !row.starred));
    }
}
