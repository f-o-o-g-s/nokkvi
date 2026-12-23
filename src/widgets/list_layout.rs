//! Geometry of the queue's list layouts (List and Albums): rows of differing
//! heights scrolled by the pixel, in place of the slot list's equal, stretched
//! slots.
//!
//! Item indices stay what they are everywhere else in the app (positions in
//! the rows the view shows). Only this module knows that an album header or a
//! disc divider sits between two of them: [`ListLayout`] places the rows and
//! [`ListViewport`] is a window scrolled over them. Pure arithmetic, no iced.

use std::{collections::HashMap, ops::Range, sync::Arc};

/// Heights of the four kinds of row, in logical pixels.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ListMetrics {
    /// A song on its own: the user's Row Height, never stretched.
    pub song: f32,
    /// A song under an album header.
    pub grouped_song: f32,
    /// An album header.
    pub header: f32,
    /// The "Disc 2" line inside an album.
    pub disc: f32,
    /// One screen pixel in these units: smaller than 1 on a scaled-up window.
    /// The scroll moves by whole ones.
    pub pixel: f32,
}

/// What the layout needs to know of one item.
#[derive(Debug, Clone, Copy)]
pub struct ListItem<'a> {
    /// Identity that survives a reorder (the queue's `entry_id`).
    pub key: u64,
    pub album_id: &'a str,
    pub disc: Option<u32>,
    pub seconds: u32,
}

/// One row of the list.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ListRow {
    /// Header of `groups()[_]`.
    Header(usize),
    /// First row of disc `disc`; `item` is the song right under it.
    Disc { disc: u32, item: usize },
    /// The song at this item index.
    Song(usize),
}

/// A run of neighbouring songs from one album.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ListGroup {
    pub items: Range<usize>,
    /// Running time of its songs together.
    pub seconds: u64,
    pub header_row: usize,
    end_row: usize,
}

/// Where every row sits. Rebuilt when the rows, the heights or the mode
/// change, shared by reference otherwise.
#[derive(Debug, Clone, PartialEq)]
pub struct ListLayout {
    metrics: ListMetrics,
    grouped: bool,
    rows: Vec<ListRow>,
    /// Top of each row, then the bottom of the last. `f64` so a very long
    /// queue keeps sub-pixel precision at its end.
    tops: Vec<f64>,
    item_rows: Vec<usize>,
    item_groups: Vec<Option<usize>>,
    keys: Vec<u64>,
    groups: Vec<ListGroup>,
}

impl ListLayout {
    /// Place `items`. With `grouped`, two or more neighbours sharing an album
    /// go under a header (and under disc lines when they span discs); the
    /// order is never changed, so an album queued in two places gets two
    /// headers. A song with no album id never groups.
    pub fn new(items: &[ListItem<'_>], metrics: ListMetrics, grouped: bool) -> Self {
        let mut layout = Self {
            metrics,
            grouped,
            rows: Vec::with_capacity(items.len()),
            tops: Vec::with_capacity(items.len() + 1),
            item_rows: Vec::with_capacity(items.len()),
            item_groups: Vec::with_capacity(items.len()),
            keys: items.iter().map(|item| item.key).collect(),
            groups: Vec::new(),
        };
        let mut bottom = 0.0;
        let mut start = 0;
        while start < items.len() {
            let album = items[start].album_id;
            let run = if grouped && !album.is_empty() {
                items[start..]
                    .iter()
                    .take_while(|item| item.album_id == album)
                    .count()
            } else {
                1
            };
            let end = start + run;
            if run == 1 {
                layout.push_song(start, None, metrics.song, &mut bottom);
                start = end;
                continue;
            }
            let group = layout.groups.len();
            let header_row = layout.rows.len();
            layout.push_row(ListRow::Header(group), metrics.header, &mut bottom);
            let run_items = &items[start..end];
            let several_discs = run_items.iter().any(|item| item.disc != run_items[0].disc);
            let mut disc = None;
            for (item, song) in (start..end).zip(run_items) {
                if several_discs && song.disc != disc {
                    disc = song.disc;
                    if let Some(disc) = disc {
                        layout.push_row(ListRow::Disc { disc, item }, metrics.disc, &mut bottom);
                    }
                }
                layout.push_song(item, Some(group), metrics.grouped_song, &mut bottom);
            }
            layout.groups.push(ListGroup {
                items: start..end,
                seconds: run_items.iter().map(|item| u64::from(item.seconds)).sum(),
                header_row,
                end_row: layout.rows.len(),
            });
            start = end;
        }
        layout.tops.push(bottom);
        layout
    }

    fn push_row(&mut self, row: ListRow, height: f32, bottom: &mut f64) {
        self.rows.push(row);
        self.tops.push(*bottom);
        *bottom += f64::from(height);
    }

    fn push_song(&mut self, item: usize, group: Option<usize>, height: f32, bottom: &mut f64) {
        self.item_rows.push(self.rows.len());
        self.item_groups.push(group);
        self.push_row(ListRow::Song(item), height, bottom);
    }

    pub fn metrics(&self) -> ListMetrics {
        self.metrics
    }

    pub fn grouped(&self) -> bool {
        self.grouped
    }

    pub fn rows(&self) -> &[ListRow] {
        &self.rows
    }

    pub fn groups(&self) -> &[ListGroup] {
        &self.groups
    }

    pub fn item_count(&self) -> usize {
        self.keys.len()
    }

    /// The group an item sits in, `None` for a song on its own.
    pub fn group_of(&self, item: usize) -> Option<usize> {
        self.item_groups.get(item).copied().flatten()
    }

    pub fn total_height(&self) -> f64 {
        self.tops.last().copied().unwrap_or(0.0)
    }

    pub fn row_height(&self, row: usize) -> f32 {
        (self.tops[row + 1] - self.tops[row]) as f32
    }

    /// The first item at or under `row`: its own song, or the one a header or
    /// disc line leads. The item count past the last row.
    pub fn item_at_row(&self, row: usize) -> usize {
        match self.rows.get(row) {
            Some(ListRow::Header(group)) => self.groups[*group].items.start,
            Some(ListRow::Disc { item, .. } | ListRow::Song(item)) => *item,
            None => self.item_count(),
        }
    }

    /// Index of the row covering `y`, clamped to the rows there are.
    fn row_at(&self, y: f64) -> usize {
        self.tops
            .partition_point(|top| *top <= y)
            .saturating_sub(1)
            .min(self.rows.len().saturating_sub(1))
    }

    /// The stretch to show so that `item` reads in place: its row, with the
    /// header or disc line right above it, or room for the header that sticks
    /// to the top while the album is scrolled.
    fn span_of(&self, item: usize) -> Option<(f64, f64)> {
        let row = *self.item_rows.get(item)?;
        let bottom = self.tops[row + 1];
        let Some(group) = self.group_of(item) else {
            return Some((self.tops[row], bottom));
        };
        let mut first = row;
        if first > 0 && matches!(self.rows[first - 1], ListRow::Disc { .. }) {
            first -= 1;
        }
        if first > 0 && self.rows[first - 1] == ListRow::Header(group) {
            return Some((self.tops[first - 1], bottom));
        }
        Some((self.tops[first] - f64::from(self.metrics.header), bottom))
    }
}

/// The album header held at the top while its songs scroll under it.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct StickyHeader {
    pub group: usize,
    /// Zero, or negative while the next album pushes it out.
    pub y: f32,
}

/// How many rows a followed song keeps in view below it.
const ROWS_BELOW: usize = 2;

/// A pixel-scrolled window over a [`ListLayout`].
#[derive(Debug, Clone)]
pub struct ListViewport {
    layout: Arc<ListLayout>,
    scroll: f64,
    /// The part of a pixel the last scroll rounded away.
    leftover: f64,
    height: f32,
}

impl ListViewport {
    pub fn new(layout: Arc<ListLayout>, height: f32) -> Self {
        Self {
            layout,
            scroll: 0.0,
            leftover: 0.0,
            height: height.max(0.0),
        }
    }

    pub fn layout(&self) -> &Arc<ListLayout> {
        &self.layout
    }

    pub fn height(&self) -> f32 {
        self.height
    }

    pub fn scroll(&self) -> f64 {
        self.scroll
    }

    pub fn max_scroll(&self) -> f64 {
        (self.layout.total_height() - f64::from(self.height)).max(0.0)
    }

    /// Whether the list is scrolled to its end. The scrollbar's end is the
    /// exact one rounded to a whole pixel, which can be the one before it.
    fn at_end(&self) -> bool {
        let pixel = f64::from(self.layout.metrics.pixel);
        self.scroll > 0.0 && self.scroll > self.max_scroll() - pixel
    }

    /// Whole screen pixels only: text drawn at a fraction of one turns soft.
    fn set_scroll(&mut self, scroll: f64) -> bool {
        let before = self.scroll;
        let pixel = f64::from(self.layout.metrics.pixel);
        let end = (self.max_scroll() / pixel).ceil();
        self.scroll = (scroll / pixel).round().clamp(0.0, end) * pixel;
        self.scroll != before
    }

    /// Scroll by `pixels` (down is positive). Whether anything moved.
    ///
    /// The part of a pixel left over counts toward the next move: a slow
    /// touchpad sends steps under half a pixel, which would each round to none.
    pub fn scroll_by(&mut self, pixels: f32) -> bool {
        let wanted = self.scroll + self.leftover + f64::from(pixels);
        let moved = self.set_scroll(wanted);
        let leftover = wanted - self.scroll;
        // More than half a pixel is the end of the list, not rounding.
        let rounding = f64::from(self.layout.metrics.pixel) / 2.0;
        self.leftover = if leftover.abs() <= rounding {
            leftover
        } else {
            0.0
        };
        moved
    }

    /// Take a new height. A list scrolled to its end stays there.
    pub fn set_height(&mut self, height: f32) {
        let height = height.max(0.0);
        if height == self.height {
            return;
        }
        let at_end = self.at_end();
        self.height = height;
        self.set_scroll(if at_end {
            self.max_scroll()
        } else {
            self.scroll
        });
    }

    /// Scroll as little as possible so `item` shows whole.
    pub fn reveal(&mut self, item: usize) -> bool {
        let Some((top, bottom)) = self.layout.span_of(item) else {
            return false;
        };
        let height = f64::from(self.height);
        if top < self.scroll || bottom - top >= height {
            // A window too short for both shows the song rather than its
            // header, from the song's top.
            let song_top = self.layout.tops[self.layout.item_rows[item]];
            self.set_scroll(top.max(bottom - height).min(song_top))
        } else if bottom > self.scroll + height {
            self.set_scroll(bottom - height)
        } else {
            false
        }
    }

    /// Bring in a song jumped to (the playing one). One that shows with the
    /// next couple of rows below it stays put, or gives up the pixels a held
    /// header hides; any other goes to the middle, so what comes next shows.
    pub fn follow(&mut self, item: usize) -> bool {
        let Some(&row) = self.layout.item_rows.get(item) else {
            return false;
        };
        let (top, bottom) = (self.layout.tops[row], self.layout.tops[row + 1]);
        let next = self.layout.tops[(row + 1 + ROWS_BELOW).min(self.layout.rows.len())];
        if bottom <= self.scroll || next > self.scroll + f64::from(self.height) {
            return self.center_on(item);
        }
        let clear = top - self.held_over(item);
        clear < self.scroll && self.set_scroll(clear)
    }

    /// Bring in the album of `item`, whose header was clicked, when none of its
    /// songs shows whole: the least scrolling that shows its header with as
    /// many of them under it as fit.
    pub fn reveal_group(&mut self, item: usize) -> bool {
        let Some(group) = self.layout.group_of(item) else {
            return false;
        };
        let group = &self.layout.groups[group];
        let held = self.held_over(item) as f32;
        let whole = |song: usize| {
            let row = self.layout.item_rows[song];
            let top = self.row_y(row);
            top >= held && top + self.layout.row_height(row) <= self.height
        };
        if group.items.clone().any(whole) {
            return false;
        }
        let top = self.layout.tops[group.header_row];
        let end = self.layout.tops[group.end_row] - f64::from(self.height);
        self.set_scroll(top.min(end.max(self.scroll)))
    }

    /// The room a held header takes above `item`.
    fn held_over(&self, item: usize) -> f64 {
        match self.layout.group_of(item) {
            Some(_) if self.holds_headers() => f64::from(self.layout.metrics.header),
            Some(_) | None => 0.0,
        }
    }

    /// A window with no room for a song under a held header holds none.
    fn holds_headers(&self) -> bool {
        self.height >= self.layout.metrics.header + self.layout.metrics.grouped_song
    }

    /// Put `item` in the middle, or right under the header held over it where
    /// the middle of a short window is behind that.
    pub fn center_on(&mut self, item: usize) -> bool {
        let Some(&row) = self.layout.item_rows.get(item) else {
            return false;
        };
        let top = self.layout.tops[row];
        let middle = (top + self.layout.tops[row + 1]) / 2.0;
        self.set_scroll((middle - f64::from(self.height) / 2.0).min(top - self.held_over(item)))
    }

    /// Scrolled share, `0.0` at the top to `1.0` at the end.
    pub fn fraction(&self) -> f32 {
        let max = self.max_scroll();
        if max > 0.0 {
            (self.scroll / max).min(1.0) as f32
        } else {
            0.0
        }
    }

    /// Share of the list on screen, `1.0` when it all fits.
    pub fn visible_ratio(&self) -> f32 {
        let total = self.layout.total_height();
        if total > 0.0 {
            (f64::from(self.height) / total).min(1.0) as f32
        } else {
            1.0
        }
    }

    pub fn seek(&mut self, fraction: f32) -> bool {
        self.set_scroll(f64::from(fraction.clamp(0.0, 1.0)) * self.max_scroll())
    }

    /// Rows at least partly on screen.
    pub fn visible_rows(&self) -> Range<usize> {
        if self.layout.rows.is_empty() || self.height <= 0.0 {
            return 0..0;
        }
        let end = self.scroll + f64::from(self.height);
        let last = self.layout.tops.partition_point(|top| *top < end);
        self.layout.row_at(self.scroll)..last.min(self.layout.rows.len())
    }

    /// Items at least partly on screen, a header counting as its first song.
    pub fn visible_items(&self) -> Range<usize> {
        let rows = self.visible_rows();
        if rows.is_empty() {
            return 0..0;
        }
        let last = self.layout.item_at_row(rows.end - 1);
        self.layout.item_at_row(rows.start)..last + 1
    }

    /// Whether any of `item`'s own row can be seen: clear of the header held
    /// at the top, and not only announced by its header at the bottom edge.
    pub fn shows_song(&self, item: usize) -> bool {
        let Some(&row) = self.layout.item_rows.get(item) else {
            return false;
        };
        let held = self
            .sticky_header()
            .map_or(0.0, |held| held.y + self.layout.metrics.header);
        let top = self.row_y(row);
        // A row that ends right at an edge can reach past it by a rounding
        // remainder, which is nothing to see.
        let least = self.layout.metrics.pixel / 2.0;
        top < self.height - least && top + self.layout.row_height(row) > held + least
    }

    /// Where a row's top sits in the window.
    pub fn row_y(&self, row: usize) -> f32 {
        (self.layout.tops[row] - self.scroll) as f32
    }

    pub fn sticky_header(&self) -> Option<StickyHeader> {
        if !self.holds_headers() {
            return None;
        }
        let row = self.visible_rows().start;
        let group = match self.layout.rows.get(row)? {
            ListRow::Header(group) => *group,
            ListRow::Disc { item, .. } | ListRow::Song(item) => self.layout.group_of(*item)?,
        };
        let bounds = &self.layout.groups[group];
        if self.layout.tops[bounds.header_row] >= self.scroll {
            return None;
        }
        let room = self.row_y(bounds.end_row) - self.layout.metrics.header;
        Some(StickyHeader {
            group,
            y: room.min(0.0),
        })
    }

    /// Take a new layout, holding the picture still where it can be.
    ///
    /// After a change of the songs, the rows on screen that survived mostly
    /// moved together (songs added or removed above them), so the scroll
    /// follows the shift most of them share, unless one kept its place: the
    /// change is then inside the window, and a block dropped there would push
    /// the view past itself. With no such majority (a shuffle,
    /// another queue) it stays where it was, as it does at the very top, where
    /// a song added first should be seen. After a change of heights or
    /// grouping, the first song on screen keeps its place. The same songs in
    /// another order leave a list scrolled to its end there, where a block
    /// dropped at the end is.
    pub fn set_layout(&mut self, layout: Arc<ListLayout>) {
        let reshaped =
            layout.metrics != self.layout.metrics || layout.grouped != self.layout.grouped;
        if !reshaped && self.at_end() && layout.item_count() == self.layout.item_count() {
            self.layout = layout;
            self.set_scroll(self.max_scroll());
            return;
        }
        let shift = if self.scroll <= 0.0 {
            None
        } else {
            self.shift_to(&layout, reshaped)
        };
        self.layout = layout;
        self.set_scroll(self.scroll + shift.unwrap_or(0.0));
    }

    fn shift_to(&self, next: &ListLayout, reshaped: bool) -> Option<f64> {
        let shown = self.visible_items();
        let old_tops: HashMap<u64, f64> = shown
            .map(|item| {
                (
                    self.layout.keys[item],
                    self.layout.tops[self.layout.item_rows[item]],
                )
            })
            .collect();
        let shifts: Vec<f64> = next
            .keys
            .iter()
            .zip(&next.item_rows)
            .filter_map(|(key, &row)| old_tops.get(key).map(|top| next.tops[row] - top))
            .collect();
        if reshaped {
            return shifts.first().copied();
        }
        if shifts.iter().any(|shift| shift.abs() < 0.5) {
            return None;
        }
        let common = shifts
            .iter()
            .map(|shift| {
                let agree = shifts.iter().filter(|o| (*o - shift).abs() < 0.5).count();
                (agree, *shift)
            })
            .max_by_key(|(agree, _)| *agree)?;
        (common.0 * 2 >= old_tops.len()).then_some(common.1)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const METRICS: ListMetrics = ListMetrics {
        song: 50.0,
        grouped_song: 40.0,
        header: 60.0,
        disc: 20.0,
        pixel: 1.0,
    };

    fn items<'a>(spec: &[(u64, &'a str, Option<u32>)]) -> Vec<ListItem<'a>> {
        spec.iter()
            .map(|&(key, album_id, disc)| ListItem {
                key,
                album_id,
                disc,
                seconds: 60,
            })
            .collect()
    }

    fn singles(keys: impl IntoIterator<Item = u64>) -> Arc<ListLayout> {
        let spec: Vec<_> = keys.into_iter().map(|key| (key, "", None)).collect();
        Arc::new(ListLayout::new(&items(&spec), METRICS, true))
    }

    /// The scrollbar's end is a rounded pixel short of the exact one.
    #[test]
    fn a_list_sought_to_its_end_stays_there_at_a_fractional_height() {
        let mut view = ListViewport::new(singles(0..50), 200.6);
        view.seek(1.0);
        view.set_height(150.6);
        assert!(
            view.scroll() >= view.max_scroll() - 1.0,
            "{} of {}",
            view.scroll(),
            view.max_scroll()
        );
    }

    /// Songs dragged from above the window to the end of a list scrolled there
    /// are in sight where they were dropped.
    #[test]
    fn a_block_moved_to_the_end_shows_there() {
        let list = |keys: &[u64]| {
            let spec: Vec<_> = keys.iter().map(|&key| (key, "a", None)).collect();
            Arc::new(ListLayout::new(&items(&spec), METRICS, false))
        };
        let keys: Vec<u64> = (0..30).collect();
        let mut view = ListViewport::new(list(&keys), 300.0);
        view.scroll_by(5000.0);
        let end = view.scroll();
        let moved: Vec<u64> = (0..2).chain(7..30).chain(2..7).collect();
        view.set_layout(list(&moved));
        assert_eq!(view.scroll(), end);
        assert!((25..30).all(|song| view.shows_song(song)));

        // Songs added there or taken from above leave the picture still.
        let more: Vec<u64> = moved.iter().copied().chain(30..40).collect();
        view.set_layout(list(&more));
        assert_eq!(view.scroll(), end);
    }

    /// A slow touchpad sends a fraction of a pixel at a time.
    #[test]
    fn small_scrolls_add_up() {
        let mut view = ListViewport::new(singles(0..50), 200.0);
        for _ in 0..40 {
            view.scroll_by(0.25);
        }
        assert_eq!(view.scroll(), 10.0);
        for _ in 0..40 {
            view.scroll_by(-0.25);
        }
        assert_eq!(view.scroll(), 0.0);
        // The end of the list keeps nothing for later.
        view.scroll_by(-500.0);
        view.scroll_by(3.0);
        assert_eq!(view.scroll(), 3.0);
    }

    #[test]
    fn a_resize_keeps_the_end_in_view_and_the_top_at_the_top() {
        let mut view = ListViewport::new(singles(0..50), 200.0);
        view.set_height(150.0);
        assert_eq!(view.scroll(), 0.0);
        view.seek(1.0);
        view.set_height(120.0);
        assert_eq!(view.scroll(), view.max_scroll());
        // A list that fits whole is at its top, not its end.
        let mut short = ListViewport::new(singles(0..2), 200.0);
        short.set_height(60.0);
        assert_eq!(short.scroll(), 0.0);
    }

    /// At a window scale of 87.5% the scroll still lands on screen pixels.
    #[test]
    fn a_scaled_window_scrolls_by_its_own_pixels() {
        let spec: Vec<_> = (0..50).map(|key| (key, "", None)).collect();
        let metrics = ListMetrics {
            pixel: 8.0 / 7.0,
            ..METRICS
        };
        let layout = Arc::new(ListLayout::new(&items(&spec), metrics, true));
        let mut view = ListViewport::new(layout, 200.0);
        for step in [90.0, 13.0, 0.4, 0.4] {
            view.scroll_by(step);
            let pixels = view.scroll() / f64::from(metrics.pixel);
            assert!((pixels - pixels.round()).abs() < 1e-6, "{pixels}");
        }
        assert!((view.scroll() - 103.8).abs() <= f64::from(metrics.pixel) / 2.0);
    }

    /// The playing song half under the held header moves the list by what is
    /// hidden; one that shows with the next two rows leaves it alone; one at
    /// the bottom goes to the middle, with what comes next in view.
    /// Album "a" (header 0..60, songs to 260), a lone song, album "b".
    #[test]
    fn a_clicked_header_brings_in_songs_out_of_sight() {
        let mut view = ListViewport::new(albums(), 150.0);
        // Its last song shows whole under the held header: nothing moves.
        view.scroll_by(150.0);
        assert!(!view.reveal_group(0));
        // Pushed half out, with every song above the window: back to its top.
        view.scroll_by(80.0);
        assert_eq!(view.sticky_header().map(|s| s.y), Some(-30.0));
        assert!(view.reveal_group(0));
        assert_eq!(view.scroll(), 0.0);

        // Peeking in at the bottom: as much of it as fits, from its header.
        let header = view.layout().tops[7] as f32;
        view.scroll_by(header - 140.0);
        assert!(view.reveal_group(6));
        assert_eq!(view.row_y(7), 0.0);
        // A window with room for all of it moves only that far.
        let mut view = ListViewport::new(albums(), 300.0);
        view.scroll_by(header - 290.0);
        assert!(view.reveal_group(6));
        let end = view.layout().tops[view.layout().rows().len()];
        assert_eq!(view.scroll(), end - 300.0);

        assert!(!view.reveal_group(5), "a lone song has no header");
    }

    #[test]
    fn follow_keeps_what_comes_next_in_view() {
        let mut view = ListViewport::new(albums(), 200.0);
        // One pixel past the first header: its first song is one pixel short.
        view.scroll_by(1.0);
        assert!(view.follow(0));
        assert_eq!(view.scroll(), 0.0);
        // The second ends at 140, the two after it at 220: past 200.
        assert!(view.follow(1));
        assert!(view.row_y(view.layout().item_rows[3]) + METRICS.grouped_song <= 200.0);
        let settled = view.scroll();
        assert!(!view.follow(1));
        assert_eq!(view.scroll(), settled);
        // The list's last song has nothing after it to show.
        view.seek(1.0);
        assert!(!view.follow(view.layout().item_rows.len() - 1));
    }

    #[test]
    fn a_window_with_no_room_under_a_header_holds_none() {
        let mut view = ListViewport::new(albums(), 200.0);
        view.scroll_by(70.0);
        assert!(view.sticky_header().is_some());
        view.set_height(METRICS.header + METRICS.grouped_song - 1.0);
        assert!(view.sticky_header().is_none());
    }

    /// Two albums of five around one lone song.
    fn albums() -> Arc<ListLayout> {
        let mut spec: Vec<_> = (0..5).map(|k| (k, "a", None)).collect();
        spec.push((5, "lone", None));
        spec.extend((6..11).map(|k| (k, "b", None)));
        Arc::new(ListLayout::new(&items(&spec), METRICS, true))
    }

    #[test]
    fn neighbours_from_one_album_share_a_header_and_a_lone_song_has_none() {
        let layout = albums();
        assert_eq!(layout.rows()[0], ListRow::Header(0));
        assert_eq!(layout.rows()[1], ListRow::Song(0));
        assert_eq!(layout.rows()[6], ListRow::Song(5));
        assert_eq!(layout.rows()[7], ListRow::Header(1));
        assert_eq!(layout.group_of(5), None);
        assert_eq!(layout.groups()[1].items, 6..11);
        assert_eq!(layout.groups()[1].seconds, 300);
        assert_eq!(layout.total_height(), 60.0 * 2.0 + 40.0 * 10.0 + 50.0);
    }

    #[test]
    fn an_album_queued_twice_apart_keeps_its_order_and_gets_two_headers() {
        let spec = [
            (1, "a", None),
            (2, "a", None),
            (3, "b", None),
            (4, "a", None),
            (5, "a", None),
        ];
        let layout = ListLayout::new(&items(&spec), METRICS, true);
        assert_eq!(layout.groups().len(), 2);
        let songs: Vec<_> = (0..layout.rows().len())
            .filter_map(|row| match layout.rows()[row] {
                ListRow::Song(item) => Some(item),
                _ => None,
            })
            .collect();
        assert_eq!(songs, [0, 1, 2, 3, 4]);
    }

    #[test]
    fn ungrouped_and_albumless_songs_are_all_plain_rows() {
        let spec = [(1, "a", None), (2, "a", None)];
        let list = ListLayout::new(&items(&spec), METRICS, false);
        assert_eq!(list.rows(), [ListRow::Song(0), ListRow::Song(1)]);
        assert!(singles(0..4).groups().is_empty());
    }

    #[test]
    fn disc_lines_show_only_when_the_run_spans_discs() {
        let one = [(1, "a", Some(1)), (2, "a", Some(1))];
        let two = [(1, "a", Some(1)), (2, "a", Some(2)), (3, "a", Some(2))];
        let discs = |spec: &[(u64, &str, Option<u32>)]| {
            ListLayout::new(&items(spec), METRICS, true)
                .rows()
                .iter()
                .filter(|row| matches!(row, ListRow::Disc { .. }))
                .copied()
                .collect::<Vec<_>>()
        };
        assert!(discs(&one).is_empty());
        assert_eq!(
            discs(&two),
            [
                ListRow::Disc { disc: 1, item: 0 },
                ListRow::Disc { disc: 2, item: 1 }
            ]
        );
    }

    #[test]
    fn headers_and_disc_lines_stand_for_the_song_under_them() {
        let spec = [(1, "x", None), (2, "a", Some(1)), (3, "a", Some(2))];
        let layout = ListLayout::new(&items(&spec), METRICS, true);
        let mapped: Vec<_> = (0..=layout.rows().len())
            .map(|row| layout.item_at_row(row))
            .collect();
        // lone, header, disc 1, song, disc 2, song, past the end
        assert_eq!(mapped, [0, 1, 1, 1, 2, 2, 3]);
    }

    #[test]
    fn scrolling_stops_at_both_ends() {
        let mut view = ListViewport::new(singles(0..10), 120.0);
        assert!(!view.scroll_by(-30.0));
        assert!(view.scroll_by(10_000.0));
        assert_eq!(view.scroll(), 380.0);
        assert_eq!(view.fraction(), 1.0);
        assert_eq!(view.visible_rows(), 7..10);
        assert!(!view.scroll_by(1.0));
    }

    #[test]
    fn a_list_shorter_than_the_window_never_scrolls() {
        let mut view = ListViewport::new(singles(0..2), 500.0);
        assert!(!view.scroll_by(50.0));
        assert!(!view.seek(1.0));
        assert_eq!((view.fraction(), view.visible_ratio()), (0.0, 1.0));
        assert_eq!(view.visible_items(), 0..2);
    }

    #[test]
    fn an_empty_list_and_a_zero_height_window_show_nothing() {
        let mut empty = ListViewport::new(singles([]), 100.0);
        assert_eq!(empty.visible_items(), 0..0);
        assert!(empty.sticky_header().is_none());
        assert!(!empty.reveal(0) && !empty.center_on(0) && !empty.scroll_by(5.0));
        let flat = ListViewport::new(singles(0..5), 0.0);
        assert_eq!(flat.visible_rows(), 0..0);
        assert_eq!(flat.visible_items(), 0..0);
    }

    #[test]
    fn a_row_on_the_edge_is_not_counted_as_visible() {
        let mut view = ListViewport::new(singles(0..10), 100.0);
        view.scroll_by(50.0);
        assert_eq!(view.visible_rows(), 1..3);
        view.scroll_by(1.0);
        assert_eq!(view.visible_rows(), 1..4);
    }

    #[test]
    fn reveal_moves_only_as_far_as_it_must() {
        let mut view = ListViewport::new(singles(0..20), 200.0);
        assert!(!view.reveal(3));
        assert!(view.reveal(4));
        assert_eq!(view.scroll(), 50.0);
        assert!(view.reveal(0));
        assert_eq!(view.scroll(), 0.0);
    }

    #[test]
    fn revealing_an_albums_first_song_brings_its_header() {
        let mut view = ListViewport::new(albums(), 150.0);
        view.seek(1.0);
        view.reveal(6);
        assert_eq!(view.row_y(7), 0.0);
        assert!(view.sticky_header().is_none());
    }

    #[test]
    fn revealing_upwards_leaves_the_song_clear_of_the_sticky_header() {
        let mut view = ListViewport::new(albums(), 150.0);
        view.seek(1.0);
        view.reveal(8);
        let sticky = view.sticky_header().expect("the album is mid-scroll");
        assert_eq!(sticky, StickyHeader { group: 1, y: 0.0 });
        assert_eq!(view.row_y(view.layout().item_rows[8]), METRICS.header);
    }

    #[test]
    fn a_window_shorter_than_header_and_song_still_shows_the_song() {
        let mut view = ListViewport::new(albums(), 45.0);
        for item in 0..11 {
            view.reveal(item);
            let y = view.row_y(view.layout().item_rows[item]);
            assert!((-0.5..=5.5).contains(&y), "song {item} at {y}");
        }
    }

    #[test]
    fn the_next_row_pushes_the_sticky_header_out() {
        let mut view = ListViewport::new(albums(), 150.0);
        view.scroll_by(10.0);
        assert_eq!(view.sticky_header().map(|s| s.y), Some(0.0));
        // Album "a" ends at 260: 30 px of it left for a 60 px header.
        view.scroll_by(220.0);
        assert_eq!(view.sticky_header().map(|s| s.y), Some(-30.0));
        view.scroll_by(30.0);
        assert!(view.sticky_header().is_none(), "a lone song has no header");
    }

    #[test]
    fn centring_puts_the_row_in_the_middle() {
        let mut view = ListViewport::new(singles(0..20), 200.0);
        view.center_on(10);
        assert_eq!(view.row_y(10) + 25.0, 100.0);
    }

    #[test]
    fn rows_added_or_removed_above_leave_the_picture_still() {
        let mut view = ListViewport::new(singles(10..40), 200.0);
        view.scroll_by(500.0);
        view.set_layout(singles(7..40));
        assert_eq!(view.scroll(), 650.0);
        view.set_layout(singles(12..40));
        assert_eq!(view.scroll(), 400.0);
    }

    #[test]
    fn moving_one_song_off_screen_does_not_drag_the_view_along() {
        let mut view = ListViewport::new(singles(0..40), 200.0);
        view.scroll_by(500.0);
        // Song 11 (on screen) goes to the end.
        let order = (0..11).chain(12..40).chain([11]);
        view.set_layout(singles(order));
        // Song 10 above it stayed, so the view does too.
        assert_eq!(view.scroll(), 500.0);
    }

    /// Twelve songs dropped two rows down show where they were dropped,
    /// though most of the rows on screen moved.
    #[test]
    fn a_block_dropped_in_the_window_stays_in_it() {
        let mut view = ListViewport::new(singles(0..40), 500.0);
        view.scroll_by(500.0);
        view.set_layout(singles((0..12).chain(100..112).chain(12..40)));
        assert_eq!(view.scroll(), 500.0);
        assert!(view.shows_song(12));
    }

    /// In a window too short to centre a song clear of its held header, the
    /// song goes right under the header.
    #[test]
    fn centring_keeps_clear_of_the_held_header() {
        let spec: Vec<_> = (0..20).map(|key| (key, "a", None)).collect();
        let album = ListLayout::new(&items(&spec), METRICS, true);
        let mut view = ListViewport::new(Arc::new(album), 110.0);
        view.center_on(10);
        assert!(view.sticky_header().is_some());
        let row = view.layout().item_rows[10];
        assert_eq!(view.row_y(row), METRICS.header);
    }

    #[test]
    fn another_queue_keeps_the_scroll_within_its_end() {
        let mut view = ListViewport::new(singles(0..40), 200.0);
        view.seek(1.0);
        view.set_layout(singles(100..106));
        assert_eq!(view.scroll(), 100.0);
    }

    #[test]
    fn at_the_top_a_song_added_first_is_seen() {
        let mut view = ListViewport::new(singles(1..40), 200.0);
        view.set_layout(singles(0..40));
        assert_eq!(view.scroll(), 0.0);
    }

    #[test]
    fn new_row_heights_keep_the_first_song_on_screen_in_place() {
        let spec: Vec<_> = (0..40).map(|k| (k, "", None)).collect();
        let mut view = ListViewport::new(singles(0..40), 200.0);
        view.scroll_by(500.0);
        let tall = ListMetrics {
            song: 90.0,
            ..METRICS
        };
        view.set_layout(Arc::new(ListLayout::new(&items(&spec), tall, true)));
        assert_eq!(view.row_y(10), 0.0);
    }
}
