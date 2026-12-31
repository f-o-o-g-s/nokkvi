//! Loves and ratings of the artists and albums Stats lists and no other list
//! has loaded. The log names them by id alone, so the server is asked with the
//! first press of a key that changes one.

use std::collections::HashMap;

use nokkvi_data::types::ItemKind;

use crate::services::navidrome_sse::LibraryChange;

/// A key that loves or rates what the ring is on.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MarkPress {
    Love,
    Rate { up: bool },
}

/// Whether something is loved, and its stars.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Mark {
    pub starred: bool,
    pub rating: u32,
}

impl Mark {
    /// What it is after `press`.
    #[must_use]
    pub fn after(self, press: MarkPress) -> Self {
        match press {
            MarkPress::Love => Self {
                starred: !self.starred,
                ..self
            },
            MarkPress::Rate { up: true } => Self {
                rating: (self.rating + 1).min(5),
                ..self
            },
            MarkPress::Rate { up: false } => Self {
                rating: self.rating.saturating_sub(1),
                ..self
            },
        }
    }
}

type Marked = (ItemKind, String);

#[derive(Debug, Default)]
struct Known {
    mark: Mark,
    /// Changes of nokkvi's own the server hasn't confirmed: each comes back as
    /// a [`LibraryChange`] that says nothing new.
    unconfirmed: u32,
}

#[derive(Debug, Default)]
pub struct Marks {
    known: HashMap<Marked, Known>,
    /// What was pressed while the server was asked, in order.
    waiting: HashMap<Marked, Vec<MarkPress>>,
}

impl Marks {
    pub fn get(&self, kind: ItemKind, id: &str) -> Option<Mark> {
        (self.known.get(&(kind, id.to_owned()))).map(|known| known.mark)
    }

    /// Keep `press` until the answer is here. Whether the server has to be
    /// asked: it is, once, for all of them.
    pub fn waits(&mut self, kind: ItemKind, id: &str, press: MarkPress) -> bool {
        let presses = self.waiting.entry((kind, id.to_owned())).or_default();
        presses.push(press);
        presses.len() == 1
    }

    /// The server's answer, `None` where it had none; and what waited for it.
    pub fn answered(&mut self, kind: ItemKind, id: &str, mark: Option<Mark>) -> Vec<MarkPress> {
        let of = (kind, id.to_owned());
        let waited = self.waiting.remove(&of).unwrap_or_default();
        if let Some(mark) = mark {
            self.known.insert(
                of,
                Known {
                    mark,
                    unconfirmed: 0,
                },
            );
        }
        waited
    }

    /// The page is gone: what other clients do meanwhile goes unheard. What was
    /// pressed on it still waits for its answer.
    pub fn forget(&mut self) {
        self.known.clear();
    }

    /// Changed here, or put back after the server refused it.
    pub fn change(&mut self, kind: ItemKind, id: &str, change: impl FnOnce(&mut Mark)) {
        if let Some(known) = self.known.get_mut(&(kind, id.to_owned())) {
            change(&mut known.mark);
            known.unconfirmed += 1;
        }
    }

    /// The server says that something changed. What another client did is asked
    /// for again with the next press.
    pub fn hears(&mut self, change: &LibraryChange) {
        if change.is_wildcard {
            self.known.clear();
            return;
        }
        self.known.retain(|(kind, id), known| {
            let named = match kind {
                ItemKind::Artist => &change.artist_ids,
                ItemKind::Album => &change.album_ids,
                ItemKind::Song => &change.song_ids,
                ItemKind::Playlist => &change.playlist_ids,
            };
            if !named.contains(id) {
                return true;
            }
            let is_own = known.unconfirmed > 0;
            known.unconfirmed = known.unconfirmed.saturating_sub(1);
            is_own
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn another_clients_change_is_asked_for_again_and_nokkvis_own_is_not() {
        let mut marks = Marks::default();
        let (artist, id) = (ItemKind::Artist, "a1");
        let news = || LibraryChange::for_annotation(artist, id.to_owned());
        assert!(marks.waits(artist, id, MarkPress::Love));
        assert!(!marks.waits(artist, id, MarkPress::Rate { up: true }));
        let was = Mark {
            starred: false,
            rating: 2,
        };
        let presses = marks.answered(artist, id, Some(was));
        let now = presses.into_iter().fold(was, Mark::after);
        assert_eq!((now.starred, now.rating), (true, 3));

        marks.change(artist, id, |mark| mark.starred = true);
        marks.change(artist, id, |mark| mark.rating = 3);
        marks.hears(&news());
        marks.hears(&news());
        assert_eq!(marks.get(artist, id), Some(now), "its own two");
        assert_eq!(marks.get(ItemKind::Album, id), None);
        marks.hears(&LibraryChange::for_annotation(ItemKind::Album, id.into()));
        assert_eq!(marks.get(artist, id), Some(now), "an album of that id");
        marks.hears(&news());
        assert_eq!(marks.get(artist, id), None);
    }
}
