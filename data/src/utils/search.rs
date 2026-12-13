//! Client-Side Search Filtering Utilities
//!
//! Provides reusable search/filter functionality for different data types.
//! Uses trait-based approach for type-safe, extensible filtering.
//!
//! ## Performance contract
//!
//! Implementors expose `matches_query`, which receives the query already
//! lowercased. Cached implementors (the big library types) hold a precomputed
//! `searchable_lower` field built once at construction time and check
//! `cached.contains(query_lower)`. Small uncached types (e.g. radio stations)
//! may compute on the fly. The hot filter path lowercases the query exactly
//! once and then defers to `matches_query`.

use std::borrow::Cow;

/// Trait for types that can be filtered by a search query.
///
/// `query_lower` is the user's query, already lowercased. Implementors that
/// hold a precomputed `searchable_lower` field check
/// `self.searchable_lower.contains(query_lower)`. Small uncached types may
/// build a temporary lowercase string and check against it.
pub trait Searchable {
    fn matches_query(&self, query_lower: &str) -> bool;
}

/// Build a single space-joined, lowercased searchable string from a slice of
/// field references. Use at view-data construction time:
///
/// ```ignore
/// Self {
///     name: name.clone(),
///     artist: artist.clone(),
///     searchable_lower: build_searchable_lower(&[&name, &artist]),
///     // ...
/// }
/// ```
pub fn build_searchable_lower<S: AsRef<str>>(parts: &[S]) -> String {
    let estimated: usize = parts.iter().map(|p| p.as_ref().len() + 1).sum();
    let mut out = String::with_capacity(estimated);
    for (i, part) in parts.iter().enumerate() {
        if i > 0 {
            out.push(' ');
        }
        for c in part.as_ref().chars() {
            for lower in c.to_lowercase() {
                out.push(lower);
            }
        }
    }
    out
}

/// The rows a client-filtered list shows: every row, or the ones a search
/// matched, in list order, borrowed from the list itself.
///
/// A list that is filtered on the client (the Queue) builds this on every
/// view rebuild, which runs at the display's rate while a visualizer or timed
/// lyrics play, so a search costs one position per match and never a copy of
/// a row. The slot indices a view hands out are indices into these rows;
/// [`Self::get`] maps one back to its row.
#[derive(Debug, Clone)]
pub struct ShownRows<'a, T> {
    rows: &'a [T],
    /// The positions in `rows` of the rows a search matched, ascending;
    /// `None` while no search is active (every row shows).
    matched: Option<Cow<'a, [usize]>>,
}

impl<'a, T> ShownRows<'a, T> {
    /// Every row of `rows`, as with no search.
    #[must_use]
    pub const fn all(rows: &'a [T]) -> Self {
        Self {
            rows,
            matched: None,
        }
    }

    /// The rows of `rows` at `matched` (ascending positions an earlier
    /// [`shown_rows`] over the same rows gave, kept with
    /// [`Self::into_positions`]), or every row for `None`.
    #[must_use]
    pub fn at_positions(rows: &'a [T], matched: Option<&'a [usize]>) -> Self {
        Self {
            rows,
            matched: matched.map(Cow::Borrowed),
        }
    }

    /// How many rows show.
    #[must_use]
    pub fn len(&self) -> usize {
        self.matched.as_ref().map_or(self.rows.len(), |m| m.len())
    }

    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    /// Whether a search is active, so the rows shown are its matches.
    #[must_use]
    pub const fn is_filtered(&self) -> bool {
        self.matched.is_some()
    }

    /// The row shown at `index` (a slot index of the view).
    #[must_use]
    pub fn get(&self, index: usize) -> Option<&'a T> {
        match &self.matched {
            None => self.rows.get(index),
            Some(matched) => matched.get(index).and_then(|&at| self.rows.get(at)),
        }
    }

    /// The rows shown, in order.
    #[must_use]
    pub fn iter(&self) -> ShownIter<'_, 'a, T> {
        ShownIter {
            rows: self.rows,
            at: match &self.matched {
                None => ShownAt::All(self.rows.iter()),
                Some(matched) => ShownAt::Matched(matched.iter()),
            },
        }
    }

    /// The matched positions, owned, to rebuild the same rows later with
    /// [`Self::at_positions`] once a borrow of the list had to end; `None`
    /// while every row shows.
    #[must_use]
    pub fn into_positions(self) -> Option<Vec<usize>> {
        self.matched.map(Cow::into_owned)
    }
}

/// The iterator of [`ShownRows::iter`]: the rows shown, in order.
#[derive(Debug, Clone)]
pub struct ShownIter<'s, 'a, T> {
    rows: &'a [T],
    at: ShownAt<'s, 'a, T>,
}

#[derive(Debug, Clone)]
enum ShownAt<'s, 'a, T> {
    All(std::slice::Iter<'a, T>),
    Matched(std::slice::Iter<'s, usize>),
}

impl<'a, T> Iterator for ShownIter<'_, 'a, T> {
    type Item = &'a T;

    fn next(&mut self) -> Option<&'a T> {
        match &mut self.at {
            ShownAt::All(rows) => rows.next(),
            ShownAt::Matched(at) => {
                let rows = self.rows;
                at.find_map(|&at| rows.get(at))
            }
        }
    }

    fn size_hint(&self) -> (usize, Option<usize>) {
        match &self.at {
            ShownAt::All(rows) => rows.size_hint(),
            ShownAt::Matched(at) => (0, at.size_hint().1),
        }
    }
}

impl<'s, 'a, T> IntoIterator for &'s ShownRows<'a, T> {
    type Item = &'a T;
    type IntoIter = ShownIter<'s, 'a, T>;

    fn into_iter(self) -> Self::IntoIter {
        self.iter()
    }
}

/// The rows of `rows` a search for `query` shows: every row for an empty or
/// blank query, else the rows whose [`Searchable::matches_query`] holds for
/// the query lowercased once, in list order. The one match rule of every
/// client-filtered list ([`filter_items`] reads it too).
pub fn shown_rows<'a, T: Searchable>(rows: &'a [T], query: &str) -> ShownRows<'a, T> {
    if query.trim().is_empty() {
        return ShownRows::all(rows);
    }
    let query_lower = query.to_lowercase();
    let matched: Vec<usize> = rows
        .iter()
        .enumerate()
        .filter(|(_, row)| row.matches_query(&query_lower))
        .map(|(at, _)| at)
        .collect();
    ShownRows {
        rows,
        matched: Some(Cow::Owned(matched)),
    }
}

/// Filter a collection of items based on a search query, by [`shown_rows`]'
/// rule: `Cow::Borrowed` when the query is empty (zero-cost passthrough),
/// `Cow::Owned` with copies of the matching items otherwise. A list filtered
/// on every view rebuild takes [`shown_rows`] instead, which copies nothing.
pub fn filter_items<'a, T>(items: &'a [T], query: &str) -> Cow<'a, [T]>
where
    T: Searchable + Clone,
{
    let shown = shown_rows(items, query);
    if shown.is_filtered() {
        Cow::Owned(shown.iter().cloned().collect())
    } else {
        Cow::Borrowed(items)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[derive(Clone)]
    struct TestItem {
        description: String,
        searchable_lower: String,
    }

    impl TestItem {
        fn new(name: &str, description: &str) -> Self {
            Self {
                description: description.to_string(),
                searchable_lower: build_searchable_lower(&[name, description]),
            }
        }
    }

    impl Searchable for TestItem {
        fn matches_query(&self, query_lower: &str) -> bool {
            self.searchable_lower.contains(query_lower)
        }
    }

    #[test]
    fn build_lower_joins_and_lowercases() {
        let s = build_searchable_lower(&["The Beatles", "ROCK BAND"]);
        assert_eq!(s, "the beatles rock band");
    }

    #[test]
    fn build_lower_handles_unicode_case_folding() {
        let s = build_searchable_lower(&["BÉATLES"]);
        assert_eq!(s, "béatles");
    }

    /// A search shows the matching rows in list order, borrowed from the
    /// list (no copies); no search shows every row; a blank query is none.
    #[test]
    fn shown_rows_borrow_the_matches_in_order() {
        let items = vec![
            TestItem::new("The Beatles", "Rock"),
            TestItem::new("Miles Davis", "Jazz"),
            TestItem::new("The Rolling Stones", "Rock"),
        ];

        let shown = shown_rows(&items, "ROCK");
        assert!(shown.is_filtered());
        assert_eq!(shown.len(), 2);
        assert!(std::ptr::eq(shown.get(0).unwrap(), &items[0]));
        assert!(std::ptr::eq(shown.get(1).unwrap(), &items[2]));
        assert!(shown.get(2).is_none());
        let names: Vec<&str> = shown.iter().map(|i| i.description.as_str()).collect();
        assert_eq!(names, ["Rock", "Rock"]);

        let none = shown_rows(&items, "   ");
        assert!(!none.is_filtered());
        assert_eq!(none.len(), 3);
        assert!(std::ptr::eq(none.get(1).unwrap(), &items[1]));
        assert_eq!(none.iter().count(), 3);

        let empty = shown_rows(&items, "polka");
        assert!(empty.is_empty());
        assert_eq!(empty.iter().count(), 0);
    }

    /// Positions kept from one search rebuild the same rows later.
    #[test]
    fn kept_positions_rebuild_the_same_rows() {
        let items = vec![
            TestItem::new("a", "x"),
            TestItem::new("b", "y"),
            TestItem::new("c", "x"),
        ];
        let kept = shown_rows(&items, "x").into_positions();
        assert_eq!(kept.as_deref(), Some(&[0, 2][..]));
        let again = ShownRows::at_positions(&items, kept.as_deref());
        assert!(std::ptr::eq(again.get(1).unwrap(), &items[2]));
        assert_eq!(shown_rows(&items, "").into_positions(), None);
        assert_eq!(ShownRows::at_positions(&items, None).len(), 3);
    }

    #[test]
    fn test_filter_items_empty_query() {
        let items = vec![TestItem::new("Item 1", "Description 1")];
        let result = filter_items(&items, "");
        assert_eq!(result.len(), 1);
        assert!(matches!(result, Cow::Borrowed(_)));
    }

    #[test]
    fn test_filter_items_case_insensitive() {
        let items = vec![TestItem::new("Beatles", "Rock band")];
        let result = filter_items(&items, "BEATLES");
        assert_eq!(result.len(), 1);
    }

    #[test]
    fn test_filter_items_substring_match() {
        let items = vec![
            TestItem::new("The Beatles", "Rock"),
            TestItem::new("The Rolling Stones", "Rock"),
        ];
        let result = filter_items(&items, "beatles");
        assert_eq!(result.len(), 1);
    }

    #[test]
    fn test_filter_items_multiple_fields() {
        let items = vec![TestItem::new("Album 1", "Beatles")];
        let result = filter_items(&items, "beatles");
        assert_eq!(result.len(), 1);
    }

    /// 5,000-item filter correctness regression net (carried over from Phase 0).
    /// Locks down that the precomputed `searchable_lower` produces identical
    /// match results to the prior per-field lowercase loop.
    #[test]
    fn filter_alloc_count_smoke_5000_items() {
        let items: Vec<TestItem> = (0..5_000)
            .map(|i| {
                if i % 100 == 0 {
                    TestItem::new(&format!("Album {i}"), &format!("Beatles tribute {i}"))
                } else {
                    TestItem::new(&format!("Album {i}"), &format!("Filler description {i}"))
                }
            })
            .collect();

        let result = filter_items(&items, "BEATLES");
        assert_eq!(result.len(), 50);
        assert!(result.iter().all(|it| it.description.contains("Beatles")));

        let passthrough = filter_items(&items, "");
        assert_eq!(passthrough.len(), 5_000);
        assert!(matches!(passthrough, std::borrow::Cow::Borrowed(_)));

        let no_match = filter_items(&items, "Album 99999");
        assert_eq!(no_match.len(), 0);
    }
}
