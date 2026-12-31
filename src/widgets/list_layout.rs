//! Geometry of a view shown as a list: rows of differing heights scrolled by
//! the pixel, in place of the slot list's equal, stretched slots.
//!
//! Item indices stay what they are everywhere else in the app (positions in
//! the rows the view shows, an open parent's own rows included). Only this
//! module knows that an album header or a disc divider sits between two of
//! them: [`ListLayout`] places the rows and [`ListViewport`] is a window
//! scrolled over them. Pure arithmetic, no iced.
//!
//! Rows that belong together are a [`ListGroup`] under a header, which stays at
//! the window's top while they scroll beneath it. The header is a row of its
//! own over neighbours from one album, or it is an item: the open parent whose
//! songs or albums follow it.

use std::{collections::HashMap, ops::Range, sync::Arc};

/// How a view draws its rows as a list.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct ListShape {
    pub metrics: ListMetrics,
    /// Neighbours from one album go under a header.
    pub albums: bool,
}

/// Heights of the kinds of row, in logical pixels, and how songs are drawn.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ListMetrics {
    /// A row of the view on its own, a song or a closed parent: never
    /// stretched.
    pub song: f32,
    /// A song under an album header, and any row of an open parent.
    pub grouped_song: f32,
    /// An album header, and an open parent where rows are one line.
    pub header: f32,
    /// The "Disc 2" line inside an album.
    pub disc: f32,
    /// One screen pixel in these units: smaller than 1 on a scaled-up window.
    /// The scroll moves by whole ones.
    pub pixel: f32,
    /// The row height whose letters every song is drawn in: a smaller row
    /// keeps the type, so the list reads as one.
    pub letters: f32,
    /// Songs are one line each (List Row Height's One Line), under a header
    /// or not.
    pub one_line: bool,
}

impl ListMetrics {
    /// The height of a row of this kind, a parent's while it is closed.
    fn height_of(&self, kind: RowKind) -> f32 {
        match kind {
            RowKind::Row | RowKind::Day => self.song,
            RowKind::Nested | RowKind::Section => self.grouped_song,
        }
    }

    /// The height of a parent while its rows show under it: a one-line row
    /// grows into a header, a two-line one is as tall as that already.
    pub fn open(&self) -> f32 {
        if self.one_line {
            self.header
        } else {
            self.song
        }
    }
}

/// What an item is to its neighbours.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum RowKind {
    /// A row of the view itself. The other kinds that follow an open one are
    /// its own rows, up to the next `Row`.
    #[default]
    Row,
    /// A row of the open parent above: its song, its album.
    Nested,
    /// A heading among an open parent's rows ("Appears On").
    Section,
    /// A heading over the view's own rows, up to the next `Day`: History's
    /// days. Any number of them can have their rows showing, which stay as
    /// tall as they are on their own; one folded away has none.
    Day,
}

/// What the layout needs to know of one item.
#[derive(Debug, Clone, Copy, Default)]
pub struct ListItem<'a> {
    /// A row of the view opened by the user. Its own rows follow it, unless it
    /// has none: an artist without an album, an empty playlist.
    pub open: bool,
    /// Identity that survives a reorder (the queue's `entry_id`), told apart
    /// from every other row's: the picture is held still by it.
    pub key: u64,
    pub kind: RowKind,
    pub album_id: &'a str,
    pub disc: Option<u32>,
    pub seconds: u32,
    pub plays: u32,
    /// How many songs and albums the row says it holds.
    pub songs: u32,
    pub albums: u32,
    /// How tall it is, where that is not what its kind says (Stats' charts and
    /// tiles). Only for a row that stands alone: no album group, no open parent.
    pub height: Option<f32>,
}

/// One row of the list.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ListRow {
    /// Header of `groups()[_]`.
    Header(usize),
    /// First row of disc `disc`; `item` is the song right under it.
    Disc { disc: u32, item: usize },
    /// The item at this index: a song, a parent open or closed, a row of the
    /// open one.
    Song(usize),
    /// The item at this index, which the server has and the app does not yet
    /// ([`ListLayout::with_missing`]).
    Missing(usize),
}

/// A run of neighbouring songs from one album, or an open parent's own rows.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ListGroup {
    /// The open parent, or the day, whose row is the header. `None` over an
    /// album's songs, where the header is no item.
    pub lead: Option<usize>,
    /// Its items are an open parent's own rows, which the view's rows don't
    /// count. A day's plays are rows of the view.
    nested: bool,
    /// The rows under the header, an open parent not among them.
    pub items: Range<usize>,
    /// Running time of its songs together.
    pub seconds: u64,
    pub header_row: usize,
    end_row: usize,
}

impl ListGroup {
    /// The item its header answers for under the pointer: the open parent, or
    /// the first of the songs it announces.
    pub fn head_item(&self) -> usize {
        self.lead.unwrap_or(self.items.start)
    }

    /// The items a drag on its header picks up: an open parent alone, or the
    /// whole album.
    pub fn picked(&self) -> Range<usize> {
        self.lead
            .map_or_else(|| self.items.clone(), |lead| lead..lead + 1)
    }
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
    /// The loaded items': the missing ones after them have none.
    keys: Vec<u64>,
    missing: usize,
    /// Items with a height of their own ([`ListItem::height`]).
    own_heights: Vec<usize>,
    groups: Vec<ListGroup>,
    longest: u32,
    most_plays: u32,
    most_songs: u32,
    most_albums: u32,
}

impl ListLayout {
    /// Place `items`. With `grouped`, two or more neighbours sharing an album
    /// go under a header; the order is never changed, so an album queued in two
    /// places gets two headers. A song with no album id never groups. An open
    /// parent leads its own rows either way ([`RowKind`]). Songs that span
    /// discs get a line over each, under a header or an open album.
    pub fn new(items: &[ListItem<'_>], metrics: ListMetrics, grouped: bool) -> Self {
        let most = |of: fn(&ListItem<'_>) -> u32| items.iter().map(of).max().unwrap_or(0);
        let mut layout = Self {
            metrics,
            grouped,
            rows: Vec::with_capacity(items.len()),
            tops: Vec::with_capacity(items.len() + 1),
            item_rows: Vec::with_capacity(items.len()),
            item_groups: Vec::with_capacity(items.len()),
            keys: items.iter().map(|item| item.key).collect(),
            missing: 0,
            own_heights: Vec::new(),
            groups: Vec::new(),
            longest: most(|item| item.seconds),
            most_plays: most(|item| item.plays),
            most_songs: most(|item| item.songs),
            most_albums: most(|item| item.albums),
        };
        let mut bottom = 0.0;
        let mut start = 0;
        while start < items.len() {
            if items[start].kind == RowKind::Day {
                let rows = items[start + 1..]
                    .iter()
                    .take_while(|item| item.kind != RowKind::Day)
                    .count();
                let end = start + 1 + rows;
                layout.push_day(start, &items[start + 1..end], &mut bottom);
                start = end;
                continue;
            }
            let own_rows = items[start + 1..]
                .iter()
                .take_while(|item| matches!(item.kind, RowKind::Nested | RowKind::Section))
                .count();
            if (items[start].open || own_rows > 0) && items[start].kind == RowKind::Row {
                let end = start + 1 + own_rows;
                layout.push_open(start, &items[start + 1..end], &mut bottom);
                start = end;
                continue;
            }
            let album = items[start].album_id;
            let run = if grouped && !album.is_empty() {
                items[start..]
                    .iter()
                    .take_while(|item| item.album_id == album && item.kind == RowKind::Row)
                    .count()
                    .max(1)
            } else {
                1
            };
            let end = start + run;
            if run == 1 {
                let own = items[start].height;
                if own.is_some() {
                    layout.own_heights.push(start);
                }
                let height = own.unwrap_or_else(|| metrics.height_of(items[start].kind));
                layout.push_song(start, None, height, &mut bottom);
                start = end;
                continue;
            }
            let group = layout.groups.len();
            let header_row = layout.rows.len();
            layout.push_row(ListRow::Header(group), metrics.header, &mut bottom);
            let run_items = &items[start..end];
            layout.push_group(start, run_items, group, &mut bottom);
            layout.groups.push(ListGroup {
                lead: None,
                nested: false,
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

    /// The same list with `missing` more rows at its end: those the server has
    /// after the loaded ones, so the list is as long from the first page on as
    /// it will be with all of them. They have a place and take the cursor.
    pub fn with_missing(mut self, missing: usize) -> Self {
        let height = self.missing_height();
        let mut bottom = self.tops.pop().unwrap_or(0.0);
        self.rows.reserve(missing);
        self.tops.reserve(missing + 1);
        for item in self.keys.len()..self.keys.len() + missing {
            self.item_rows.push(self.rows.len());
            self.item_groups.push(None);
            self.push_row(ListRow::Missing(item), height, &mut bottom);
        }
        self.tops.push(bottom);
        self.missing = missing;
        self
    }

    /// A missing row is as tall as the rows of its kind. Under album headers
    /// that is the loaded songs' average, their headers and disc lines shared
    /// out, for nobody knows yet where the next header goes.
    fn missing_height(&self) -> f32 {
        if !self.grouped || self.keys.is_empty() {
            return self.metrics.song;
        }
        let pixel = f64::from(self.metrics.pixel);
        let average = self.total_height() / self.keys.len() as f64;
        ((average / pixel).round() * pixel) as f32
    }

    /// Whether `item` has a height of its own: what can be pointed at is
    /// inside it, so the row as a whole doesn't light up.
    pub fn has_own_height(&self, item: usize) -> bool {
        self.own_heights.contains(&item)
    }

    /// Rows at the end that are not loaded ([`Self::with_missing`]).
    pub fn missing(&self) -> usize {
        self.missing
    }

    /// The open parent `lead` and its own rows, `rows`, right under it.
    fn push_open(&mut self, lead: usize, rows: &[ListItem<'_>], bottom: &mut f64) {
        let group = self.groups.len();
        let header_row = self.rows.len();
        self.push_song(lead, None, self.metrics.open(), bottom);
        self.push_group(lead + 1, rows, group, bottom);
        self.groups.push(ListGroup {
            lead: Some(lead),
            nested: true,
            items: lead + 1..lead + 1 + rows.len(),
            seconds: rows.iter().map(|row| u64::from(row.seconds)).sum(),
            header_row,
            end_row: self.rows.len(),
        });
    }

    /// The day `lead` and its `rows` right under it.
    fn push_day(&mut self, lead: usize, rows: &[ListItem<'_>], bottom: &mut f64) {
        let group = self.groups.len();
        let header_row = self.rows.len();
        let height = self.metrics.song;
        self.push_song(lead, None, height, bottom);
        for item in lead + 1..lead + 1 + rows.len() {
            self.push_song(item, Some(group), height, bottom);
        }
        self.groups.push(ListGroup {
            lead: Some(lead),
            nested: false,
            items: lead + 1..lead + 1 + rows.len(),
            seconds: rows.iter().map(|row| u64::from(row.seconds)).sum(),
            header_row,
            end_row: self.rows.len(),
        });
    }

    /// The rows of `group`, the first of them item `first`.
    fn push_group(&mut self, first: usize, rows: &[ListItem<'_>], group: usize, bottom: &mut f64) {
        let several_discs = rows.iter().any(|row| row.disc != rows[0].disc);
        let mut disc = None;
        for (item, row) in (first..).zip(rows) {
            if several_discs && row.disc != disc {
                disc = row.disc;
                if let Some(disc) = disc {
                    self.push_row(ListRow::Disc { disc, item }, self.metrics.disc, bottom);
                }
            }
            self.push_song(item, Some(group), self.metrics.grouped_song, bottom);
        }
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

    /// The missing ones among them.
    pub fn item_count(&self) -> usize {
        self.keys.len() + self.missing
    }

    /// How far from a pointer over the rows a drag's drop line can be: it marks
    /// the gap nearest the pointer, half the tallest row away at most. (Over
    /// the held header it is at that header's top, and past the list's edge it
    /// stays at the edge.)
    pub fn drop_reach(&self) -> f32 {
        let tallest = self
            .groups
            .iter()
            .map(|group| self.header_height(group))
            .fold(self.metrics.song, f32::max);
        tallest / 2.0
    }

    /// Seconds of the longest song: what a time column has to have room for.
    pub fn longest(&self) -> u32 {
        self.longest
    }

    /// Plays of the most played song: the same for a plays column.
    pub fn most_plays(&self) -> u32 {
        self.most_plays
    }

    /// Songs in the row that holds the most: what a song count column has to
    /// have room for.
    pub fn most_songs(&self) -> u32 {
        self.most_songs
    }

    /// Albums in the row that holds the most: the same for an album count.
    pub fn most_albums(&self) -> u32 {
        self.most_albums
    }

    /// The group an item sits in, `None` for a song on its own and for a
    /// parent, open or closed.
    pub fn group_of(&self, item: usize) -> Option<usize> {
        self.item_groups.get(item).copied().flatten()
    }

    /// The group whose header is `row`.
    fn group_headed_by(&self, row: usize) -> Option<usize> {
        self.groups
            .binary_search_by_key(&row, |group| group.header_row)
            .ok()
    }

    fn header_height(&self, group: &ListGroup) -> f32 {
        self.row_height(group.header_row)
    }

    /// Where the row `item` is, or is part of, sits among the view's own rows,
    /// an open parent's not counted: its place in the loaded library. For the
    /// Queue and History, which have no parents, the same number.
    pub fn own_row(&self, item: usize) -> usize {
        let above: usize = self
            .groups
            .iter()
            .filter(|group| group.nested && group.lead.is_some_and(|lead| lead < item))
            .map(|group| group.items.end.min(item + 1) - group.items.start)
            .sum();
        item - above
    }

    /// The row whose own number is `place`: [`Self::own_row`] the other way.
    pub fn item_at_own_row(&self, place: usize) -> usize {
        let opens =
            |group: &&ListGroup| group.nested && group.lead.is_some_and(|lead| lead < place);
        let below: usize = self
            .groups
            .iter()
            .filter(opens)
            .map(|group| group.items.len())
            .sum();
        place + below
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
            Some(ListRow::Disc { item, .. } | ListRow::Song(item) | ListRow::Missing(item)) => {
                *item
            }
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
        let group = &self.groups[group];
        if first > 0 && first - 1 == group.header_row {
            return Some((self.tops[first - 1], bottom));
        }
        Some((
            self.tops[first] - f64::from(self.header_height(group)),
            bottom,
        ))
    }
}

/// The header held at the top while its rows scroll under it: an album's, or
/// the open parent.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct StickyHeader {
    pub group: usize,
    /// Zero, or negative while the next album pushes it out.
    pub y: f32,
}

/// Rows of a parent that must show once it is opened.
const ROWS_OPENED: usize = 3;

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

    /// Bring in the rows of `parent`, just opened, moving as little as that
    /// takes: nothing while [`ROWS_OPENED`] of them show, or all it has; else
    /// just enough for those, the parent never pushed out over the top. One
    /// the user scrolled away from stays away.
    pub fn reveal_opened(&mut self, parent: usize) -> bool {
        let layout = &self.layout;
        let opened = layout
            .groups
            .iter()
            .find(|group| group.lead == Some(parent));
        let (Some(group), true) = (opened, self.shows_song(parent)) else {
            return false;
        };
        let last = group.items.end.min(group.items.start + ROWS_OPENED) - 1;
        let end = layout.tops[layout.item_rows[last] + 1] - f64::from(self.height);
        let top = layout.tops[group.header_row];
        end > self.scroll && self.set_scroll(end.min(top))
    }

    /// Where in the window `item`'s row starts, as the user sees it: at the
    /// top for an open parent held there. `None` while it is out of sight.
    pub fn shown_at(&self, item: usize) -> Option<f32> {
        self.shows_song(item)
            .then(|| self.row_y(self.layout.item_rows[item]).max(0.0))
    }

    /// Scroll `item` to `y` in the window, or as near as shows it whole.
    pub fn hold_at(&mut self, item: usize, y: f32) {
        if let Some(&row) = self.layout.item_rows.get(item) {
            self.set_scroll(self.layout.tops[row] - f64::from(y));
            self.reveal(item);
        }
    }

    /// Scroll back to where the list was, `item` in sight whatever has become
    /// of that place.
    pub fn go_back(&mut self, scroll: f64, item: usize) {
        self.set_scroll(scroll);
        self.reveal(item);
    }

    /// Put `item` at the window's top, or as near to it as the list's end lets it.
    pub fn lead_with(&mut self, item: usize) {
        if let Some(&row) = self.layout.item_rows.get(item) {
            self.set_scroll(self.layout.tops[row]);
        }
    }

    /// The room a held header takes above `item`.
    fn held_over(&self, item: usize) -> f64 {
        match self.layout.group_of(item) {
            Some(group) if self.holds_header(group) => {
                f64::from(self.layout.header_height(&self.layout.groups[group]))
            }
            Some(_) | None => 0.0,
        }
    }

    /// A window with no room for a row under a held header holds none, and
    /// neither does an open parent with nothing in it.
    fn holds_header(&self, group: usize) -> bool {
        let group = &self.layout.groups[group];
        if group.items.is_empty() {
            return false;
        }
        let first = self.layout.item_rows[group.items.start];
        self.height >= self.layout.header_height(group) + self.layout.row_height(first)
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
        // A row that ends right at an edge can reach past it by a rounding
        // remainder, which is nothing to see.
        let least = self.layout.metrics.pixel / 2.0;
        let mut held = 0.0;
        if let Some(sticky) = self.sticky_header() {
            let group = &self.layout.groups[sticky.group];
            held = sticky.y + self.layout.header_height(group);
            // The open parent shows as the copy of itself held there.
            if group.lead == Some(item) {
                return held > least;
            }
        }
        let top = self.row_y(row);
        top < self.height - least && top + self.layout.row_height(row) > held + least
    }

    /// Where a row's top sits in the window.
    pub fn row_y(&self, row: usize) -> f32 {
        (self.layout.tops[row] - self.scroll) as f32
    }

    pub fn sticky_header(&self) -> Option<StickyHeader> {
        let row = self.visible_rows().start;
        let group = match self.layout.rows.get(row)? {
            ListRow::Header(group) => *group,
            ListRow::Disc { item, .. } | ListRow::Song(item) | ListRow::Missing(item) => self
                .layout
                .group_of(*item)
                .or_else(|| self.layout.group_headed_by(row))?,
        };
        if !self.holds_header(group) {
            return None;
        }
        let bounds = &self.layout.groups[group];
        if self.layout.tops[bounds.header_row] >= self.scroll {
            return None;
        }
        let room = self.row_y(bounds.end_row) - self.layout.header_height(bounds);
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
    /// grouping, the first song on screen keeps its place. Where only missing
    /// rows show, the first of them does, by its number.
    pub fn set_layout(&mut self, layout: Arc<ListLayout>) {
        let reshaped =
            layout.metrics != self.layout.metrics || layout.grouped != self.layout.grouped;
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
        let old_top = |item: usize| self.layout.tops[self.layout.item_rows[item]];
        let first = shown.start;
        let old_tops: HashMap<u64, f64> = shown
            .filter_map(|item| Some((*self.layout.keys.get(item)?, old_top(item))))
            .collect();
        // Nothing but missing rows on show: they have no key, only their
        // number, and the rows that come land under the same ones.
        if old_tops.is_empty() {
            if first >= self.layout.item_count() {
                return None;
            }
            let same = next.item_at_own_row(self.layout.own_row(first));
            let row = *next.item_rows.get(same)?;
            return Some(next.tops[row] - old_top(first));
        }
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
        letters: 50.0,
        one_line: false,
    };

    /// One-line rows, where an open parent grows into a header.
    const ONE_LINE: ListMetrics = ListMetrics {
        song: 30.0,
        grouped_song: 30.0,
        header: 70.0,
        one_line: true,
        ..METRICS
    };

    fn items<'a>(spec: &[(u64, &'a str, Option<u32>)]) -> Vec<ListItem<'a>> {
        spec.iter()
            .map(|&(key, album_id, disc)| ListItem {
                key,
                album_id,
                disc,
                seconds: 60,
                ..ListItem::default()
            })
            .collect()
    }

    /// `parents` rows, the one at `open` with `children` rows of its own: a
    /// section heading, then its nested rows.
    fn tree(parents: usize, open: usize, children: usize) -> Arc<ListLayout> {
        let mut rows = Vec::new();
        for parent in 0..parents {
            let row = |key, kind| ListItem {
                key,
                kind,
                seconds: 60,
                ..ListItem::default()
            };
            rows.push(row(parent as u64, RowKind::Row));
            if parent == open && children > 0 {
                rows.push(row(1000, RowKind::Section));
                rows.extend((1..children as u64).map(|n| row(1000 + n, RowKind::Nested)));
            }
        }
        Arc::new(ListLayout::new(&rows, ONE_LINE, false))
    }

    /// The view draws the open row as a header whether or not it holds
    /// anything, so it has a header's height; the wheel, the cursor and the
    /// held header meet a group of no rows.
    #[test]
    fn a_parent_with_nothing_in_it_opens_all_the_same() {
        let rows: Vec<_> = (0..40)
            .map(|key| ListItem {
                key,
                open: key == 2,
                ..ListItem::default()
            })
            .collect();
        let layout = Arc::new(ListLayout::new(&rows, ONE_LINE, false));
        let group = &layout.groups()[0];
        assert_eq!((group.lead, group.items.clone()), (Some(2), 3..3));
        let heights: Vec<_> = (0..5).map(|row| layout.row_height(row)).collect();
        assert_eq!(heights, [30.0, 30.0, 70.0, 30.0, 30.0]);
        let own: Vec<_> = (0..5).map(|item| layout.own_row(item)).collect();
        assert_eq!(own, [0, 1, 2, 3, 4]);
        let mut view = ListViewport::new(layout, 100.0);
        assert!(view.reveal_opened(2));
        assert_eq!(view.shown_at(2), Some(30.0), "all of it, and no more");
        for scroll in 0..200 {
            view.set_scroll(f64::from(scroll));
            assert_eq!(view.sticky_header(), None, "nothing to hold it over");
        }
        // The last row of a list, with no row after it either.
        let last = ListItem {
            open: true,
            ..ListItem::default()
        };
        let mut view = ListViewport::new(Arc::new(ListLayout::new(&[last], ONE_LINE, false)), 50.0);
        assert!(!view.reveal_opened(0), "it starts at the top already");
        assert_eq!(view.sticky_header(), None);
    }

    #[test]
    fn a_row_that_names_its_height_has_it() {
        let rows = [None, Some(240.0), None].map(|height| ListItem {
            height,
            ..ListItem::default()
        });
        let layout = ListLayout::new(&rows, ONE_LINE, false);
        let heights: Vec<_> = (0..3).map(|row| layout.row_height(row)).collect();
        assert_eq!(heights, [30.0, 240.0, 30.0]);
    }

    /// An open parent is a row like the others, taller, with its own rows in a
    /// group under it; closed ones and the rows after it are on their own.
    #[test]
    fn an_open_parent_leads_its_own_rows() {
        let layout = tree(5, 2, 4);
        assert_eq!(layout.item_count(), 9);
        assert_eq!(layout.rows().len(), 9, "no row that is not an item");
        let group = &layout.groups()[0];
        assert_eq!((group.lead, group.items.clone()), (Some(2), 3..7));
        assert_eq!((group.head_item(), group.picked()), (2, 2..3));
        assert_eq!(group.seconds, 240);
        assert_eq!(
            layout.group_of(2),
            None,
            "the parent is not one of its rows"
        );
        assert_eq!(layout.group_of(3), Some(0));
        assert_eq!(layout.group_of(7), None);
        let heights: Vec<_> = (0..9).map(|row| layout.row_height(row)).collect();
        assert_eq!(
            heights,
            [30.0, 30.0, 70.0, 30.0, 30.0, 30.0, 30.0, 30.0, 30.0]
        );
        // The place in the library: a row of its own counts as its parent.
        let own: Vec<_> = (0..9).map(|item| layout.own_row(item)).collect();
        assert_eq!(own, [0, 1, 2, 2, 2, 2, 2, 3, 4]);
        // Closed, or still waiting for its rows: a row like any other.
        assert!(tree(5, 2, 0).groups().is_empty());
        assert!(!layout.grouped(), "opening a row is no change of layout");
        assert_eq!(METRICS.open(), METRICS.song, "a tall row keeps its height");
    }

    /// An open album of several discs has a line over each disc, as under an
    /// album header; the lines are no items. The widest counts are on record
    /// for the columns that show them.
    #[test]
    fn an_open_album_has_its_disc_lines() {
        let song = |key, disc| ListItem {
            key,
            kind: RowKind::Nested,
            disc: Some(disc),
            ..ListItem::default()
        };
        let album = |key, songs, albums| ListItem {
            key,
            songs,
            albums,
            ..ListItem::default()
        };
        let rows = [
            album(1, 4, 0),
            song(11, 1),
            song(12, 1),
            song(13, 2),
            album(2, 12, 7),
        ];
        let layout = ListLayout::new(&rows, ONE_LINE, false);
        assert_eq!(
            layout.rows(),
            [
                ListRow::Song(0),
                ListRow::Disc { disc: 1, item: 1 },
                ListRow::Song(1),
                ListRow::Song(2),
                ListRow::Disc { disc: 2, item: 3 },
                ListRow::Song(3),
                ListRow::Song(4),
            ]
        );
        assert_eq!(layout.groups()[0].items, 1..4);
        assert_eq!(layout.own_row(4), 1);
        assert_eq!((layout.most_songs(), layout.most_albums()), (12, 7));
        // All of one disc, or of none: nothing to tell apart.
        let one = ListLayout::new(&rows[..3], ONE_LINE, false);
        assert_eq!(one.rows().len(), 3);
    }

    /// The open parent stays at the top while its rows scroll, is the row that
    /// shows there, and is pushed out by the parent after it.
    #[test]
    fn an_open_parent_is_held_over_its_rows() {
        let mut view = ListViewport::new(tree(20, 2, 20), 200.0);
        assert!(view.sticky_header().is_none());
        // Its top is at 60. A pixel past it, it is held.
        view.scroll_by(61.0);
        assert_eq!(
            view.sticky_header(),
            Some(StickyHeader { group: 0, y: 0.0 })
        );
        assert!(view.shows_song(2) && !view.shows_song(1));
        // The heading (130..160) is behind it now, the row after it is not.
        view.scroll_by(29.0);
        assert!(!view.shows_song(3) && view.shows_song(4));
        assert!(view.shows_song(2), "held, though its own row is gone");
        // The parent after it pushes it out: its rows end at 130 + 600.
        view.seek(0.0);
        view.scroll_by(730.0 - 30.0);
        let held = view.sticky_header().expect("held");
        assert_eq!(held.y, -40.0);
        assert!(view.shows_song(2));
        view.scroll_by(30.0);
        assert!(view.sticky_header().is_none());
        assert!(!view.shows_song(2) && view.shows_song(23));
        // A window with no room for it and a row holds none.
        view.scroll_by(-300.0);
        assert!(view.sticky_header().is_some());
        view.set_height(ONE_LINE.header + ONE_LINE.grouped_song - 1.0);
        assert!(view.sticky_header().is_none());
    }

    /// Stepping up to a row half behind the held parent brings it out, and the
    /// first one brings the parent's own row back with it.
    #[test]
    fn a_row_steps_out_from_behind_the_held_parent() {
        let mut view = ListViewport::new(tree(9, 2, 20), 200.0);
        view.scroll_by(310.0);
        let behind = (3..23)
            .rfind(|item| !view.shows_song(*item) && view.row_y(*item) < 70.0)
            .expect("a row behind it");
        assert!(view.reveal(behind));
        assert_eq!(
            view.row_y(behind),
            ONE_LINE.header,
            "right under the parent"
        );
        assert!(view.reveal(3));
        assert_eq!(view.row_y(2), 0.0, "the parent's own row is back");
        assert!(view.sticky_header().is_none());
    }

    /// `days[n]` plays under each day, each play of an album of its own disc,
    /// which would split a run into discs anywhere else.
    fn day_rows(days: &[usize]) -> Vec<ListItem<'static>> {
        let mut rows = Vec::new();
        for (day, plays) in days.iter().enumerate() {
            rows.push(ListItem {
                key: 1000 + day as u64,
                kind: RowKind::Day,
                ..ListItem::default()
            });
            let first = rows.len();
            rows.extend((0..*plays).map(|n| ListItem {
                key: (first + n) as u64,
                album_id: "one album",
                disc: Some(n as u32),
                seconds: 60,
                ..ListItem::default()
            }));
        }
        rows
    }

    /// The last play of a day used to become the parent of the next day's
    /// heading. Every day leads its own plays, which stay as tall as lone rows
    /// in both row heights, with no album headers and no disc lines.
    #[test]
    fn every_day_leads_its_own_plays() {
        for metrics in [ONE_LINE, METRICS] {
            for grouped in [false, true] {
                let layout = ListLayout::new(&day_rows(&[2, 0, 3]), metrics, grouped);
                assert_eq!(layout.rows().len(), 8, "no row that is not an item");
                let groups: Vec<_> = (layout.groups().iter())
                    .map(|group| (group.lead, group.items.clone(), group.seconds))
                    .collect();
                assert_eq!(
                    groups,
                    [
                        (Some(0), 1..3, 120),
                        (Some(3), 4..4, 0),
                        (Some(4), 5..8, 180)
                    ]
                );
                for row in 0..8 {
                    assert_eq!(layout.row_height(row), metrics.song, "row {row}");
                }
                assert_eq!(layout.group_of(2), Some(0));
                assert_eq!(layout.group_of(4), None, "a day is no play");
                // The covers to fetch are asked for by these numbers.
                for item in 0..8 {
                    assert_eq!(layout.own_row(item), item);
                    assert_eq!(layout.item_at_own_row(item), item);
                }
            }
        }
    }

    /// The day on top stays there while its plays pass, and the next pushes
    /// it out; a folded one is never held.
    #[test]
    fn a_day_is_held_over_its_plays() {
        let layout = Arc::new(ListLayout::new(&day_rows(&[4, 0, 9]), ONE_LINE, false));
        let mut view = ListViewport::new(layout, 100.0);
        let held = |view: &ListViewport| view.sticky_header().map(|held| (held.group, held.y));
        view.set_scroll(60.0);
        assert_eq!(held(&view), Some((0, 0.0)));
        view.set_scroll(135.0);
        assert_eq!(held(&view), Some((0, -15.0)), "pushed out by the next day");
        view.set_scroll(152.0);
        assert_eq!(held(&view), None, "a folded day");
        view.set_scroll(200.0);
        assert_eq!(held(&view), Some((2, 0.0)));
        assert!(view.reveal(6), "its first play, clear of the held day");
        assert_eq!(view.row_y(6), 0.0, "the day itself, in its place");
    }

    /// Rows with no parent above them (rows that broke off mid-change) still
    /// get a place each.
    #[test]
    fn rows_without_a_parent_are_rows_of_their_own() {
        let row = |key, kind| ListItem {
            key,
            kind,
            ..ListItem::default()
        };
        let rows = [
            row(1, RowKind::Nested),
            row(2, RowKind::Section),
            row(3, RowKind::Row),
        ];
        for grouped in [false, true] {
            let layout = ListLayout::new(&rows, METRICS, grouped);
            assert_eq!(layout.rows().len(), 3);
            assert!(layout.groups().is_empty());
            assert_eq!(layout.total_height(), 40.0 + 40.0 + 50.0);
        }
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

    /// The playing song half under the held header moves the list by what is
    /// hidden; one that shows with the next two rows leaves it alone; one at
    /// the bottom goes to the middle, with what comes next in view.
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

    /// Neighbours in pairs from one album, `count` songs.
    fn pairs(count: u64) -> Vec<(u64, &'static str, Option<u32>)> {
        const ALBUMS: [&str; 4] = ["a", "b", "c", "d"];
        (0..count)
            .map(|i| (i, ALBUMS[(i / 2 % 4) as usize], None))
            .collect()
    }

    #[test]
    fn missing_rows_make_the_list_as_long_as_the_server_says() {
        let loaded = items(&[(1, "", None), (2, "", None)]);
        let layout = ListLayout::new(&loaded, METRICS, false).with_missing(98);
        assert_eq!(layout.item_count(), 100);
        assert_eq!(layout.missing(), 98);
        assert_eq!(layout.total_height(), 5000.0);
        assert_eq!(layout.rows()[1], ListRow::Song(1));
        assert_eq!(layout.rows()[2], ListRow::Missing(2));
        assert_eq!(layout.item_at_row(99), 99);
        assert_eq!(layout.own_row(99), 99);
        assert_eq!(layout.longest(), 60);

        let mut view = ListViewport::new(Arc::new(layout), 200.0);
        view.seek(1.0);
        assert_eq!(view.visible_items(), 96..100);
        assert!(view.shows_song(99) && !view.shows_song(1));
        assert!(view.reveal(50) && view.shows_song(50));
        assert_eq!(view.sticky_header(), None);
    }

    #[test]
    fn a_missing_row_under_headers_is_as_tall_as_a_loaded_song_with_its_share() {
        // Two songs and their header: 60 + 40 + 40 is 70 a song.
        let loaded = items(&pairs(8));
        let layout = ListLayout::new(&loaded, METRICS, true).with_missing(2);
        assert_eq!(layout.total_height(), 10.0 * 70.0);
        let none: [ListItem<'_>; 0] = [];
        let empty = ListLayout::new(&none, METRICS, true).with_missing(3);
        assert_eq!(empty.total_height(), 150.0);
    }

    /// Loaded rows on show hold by what they are, missing ones by their number,
    /// also where the rows that land are of other heights.
    #[test]
    fn a_page_that_lands_moves_nothing_on_show() {
        let layout = |loaded: u64, total: usize| {
            let rows = items(&pairs(loaded));
            let built = ListLayout::new(&rows, METRICS, true);
            Arc::new(built.with_missing(total - loaded as usize))
        };
        // Singles after the first eight: a page of other heights.
        let mut uneven = pairs(8);
        uneven.extend((8..60).map(|i| (i, "", None)));
        let uneven = Arc::new(ListLayout::new(&items(&uneven), METRICS, true).with_missing(40));

        for (next, name) in [(layout(60, 100), "alike"), (uneven, "uneven")] {
            for at in [0.0, 130.0, 560.0, 2000.0, 3500.0, 6800.0] {
                let mut view = ListViewport::new(layout(8, 100), 400.0);
                view.scroll_by(at);
                let first = view.visible_items().start;
                let before = view.row_y(view.layout.item_rows[first]);
                view.set_layout(Arc::clone(&next));
                let after = view.row_y(view.layout.item_rows[first]);
                // A list that turns out shorter can only end sooner.
                let at_the_end = view.scroll() >= view.max_scroll() && after > before;
                assert!(
                    (before - after).abs() <= 1.0 || at_the_end,
                    "{name} at {at}: row {first} went from {before} to {after}"
                );
            }
        }
    }

    /// A parent that closes above the missing rows on show takes rows out over
    /// them: they stay, by their number in the library.
    #[test]
    fn missing_rows_stay_when_a_parent_above_them_closes() {
        let open = Arc::new((*tree(20, 5, 6)).clone().with_missing(200));
        let closed = Arc::new((*tree(20, usize::MAX, 0)).clone().with_missing(200));
        for place in 0..220 {
            assert_eq!(open.own_row(open.item_at_own_row(place)), place);
        }
        let mut view = ListViewport::new(open, 400.0);
        view.scroll_by(5000.0);
        let first = view.visible_items().start;
        let place = view.layout.own_row(first);
        let before = view.row_y(view.layout.item_rows[first]);
        view.set_layout(closed);
        let after = view.row_y(view.layout.item_rows[place]);
        assert!((before - after).abs() <= 1.0, "{before} to {after}");
    }
}
