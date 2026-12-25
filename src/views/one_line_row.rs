//! The rows of a scrolling list that are one line high: the sizes their cells
//! are drawn at, the cells every view's rows share, and the row itself.
//!
//! A view asks [`OneLineSizes`] for its columns, lets [`LineColumns::fit`]
//! decide which of them the row has room for, and hands [`one_line_row`] what
//! each one says ([`LineCell`]). Each column keeps the width it is given; the
//! title and the dimmer name right after it share what is left, by measure.
//! [`SongCell`] and [`song_columns`] are the ones every list of songs has.

use iced::{
    Alignment, Element, Length, Widget as _,
    widget::{Row, container, image::Handle},
};
use nokkvi_data::utils::{formatters::format_duration, noun::Noun};

use super::{
    line_columns::{LineColumn, LineColumns, LineLead},
    queue::{QueueColumnVisibility, QueueSortMode},
    song_list_pane::{SONG_ROW_COLUMN_SPACING, genre_column_visible, plays_column_visible},
};
use crate::widgets::{
    list_layout::ListLayout,
    slot_list::{
        self, FavoriteIconKind, SLOT_LIST_SLOT_PADDING, STAR_ROW_SPACING, SlotListRowContext,
        SlotListRowMetrics, SlotListSlotStyle, SlotTextColumn, SubtitleMark, slot_list_text,
    },
    text_measure::{TextFace, text_width},
};

/// The title's room below which columns step aside for it, in its own letters:
/// 150 px at Compact.
const TITLE_LEAST_EM: f32 = 150.0 / 13.0;

/// The same for the column the list is sorted by, which stays longer: 100 px
/// at Compact.
const TITLE_LEAST_BESIDE_SORTED_EM: f32 = 100.0 / 13.0;

/// The least room an artist is cut to, in its own letters: 56 px at Compact.
const ARTIST_LEAST_EM: f32 = 5.1;

/// Room before a column that stands after the title, on top of the row's own
/// spacing.
const COLUMN_LEAD: f32 = 6.0;

/// Room beside the heart, on each side.
pub(crate) const HEART_PADDING: f32 = 4.0;

/// The room a name in a column of its own takes. It has no width to go by, so
/// it gets a share of the row, kept to a readable stretch of its letters.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct NameShare {
    share: f32,
    least: f32,
    most: f32,
}

impl NameShare {
    /// An album's name.
    pub(crate) const LONG: Self = Self {
        share: 0.2,
        least: 12.0,
        most: 30.0,
    };
    /// A genre's.
    pub(crate) const SHORT: Self = Self {
        share: 0.1,
        least: 8.0,
        most: 16.0,
    };
}

/// The sizes a list's one-line rows are drawn at: Row Density's letters and
/// what follows from them. One set for the whole list.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct OneLineSizes {
    pub title: f32,
    pub artist: f32,
    /// Everything after the title, the index and the track number.
    pub small: f32,
    pub star: f32,
    pub heart: f32,
    pub cover: f32,
}

impl OneLineSizes {
    /// The sizes of rows `height` px tall, `metrics` being their letters.
    /// `cards`: they are drawn as rounded cards, with a gap between them.
    pub(crate) fn new(height: f32, metrics: &SlotListRowMetrics, cards: bool) -> Self {
        Self {
            title: metrics.title_size_lg,
            artist: metrics.subtitle_size,
            small: metrics.metadata_size,
            star: metrics.title_size,
            heart: metrics.star_size,
            cover: Self::cover(height, cards),
        }
    }

    /// The cover of a row `height` tall: three pixels clear of the row above
    /// and below, five of a card's cell, whose gap takes some of them.
    pub(crate) fn cover(height: f32, cards: bool) -> f32 {
        height - if cards { 10.0 } else { 6.0 }
    }

    /// The room a title in letters of `size` has before a column steps aside
    /// for it.
    pub(crate) fn title_least(size: f32) -> f32 {
        (size * TITLE_LEAST_EM).round()
    }

    /// The room it has before even the column the list is sorted by does.
    pub(crate) fn title_least_beside_sorted(size: f32) -> f32 {
        (size * TITLE_LEAST_BESIDE_SORTED_EM).round()
    }

    /// The least room an artist in letters of `size` is cut to; a shorter one
    /// shows whole in less.
    pub(crate) fn artist_least(size: f32) -> f32 {
        (size * ARTIST_LEAST_EM).round()
    }

    /// The widest `label` can get with other digits in it, with a little room
    /// for the pixel grid. Measure the longest value of the whole list once per
    /// view (for the index the server's count, not the loaded rows'), so no
    /// column moves while the list scrolls or loads.
    pub(crate) fn figures(&self, label: &str) -> f32 {
        let face = TextFace::new(self.small, crate::theme::ui_font());
        let widest = ('0'..='9')
            .map(|digit| {
                let label: String = label
                    .chars()
                    .map(|c| if c.is_ascii_digit() { digit } else { c })
                    .collect();
                text_width(&label, face)
            })
            .fold(0.0, f32::max);
        widest + 2.0
    }

    /// The Index column's width in a list of `count` rows.
    pub(crate) fn index(&self, count: usize) -> f32 {
        self.figures(&count.max(10).to_string())
    }

    /// The room of a track number that stands where no cover does.
    pub(crate) fn number(&self) -> f32 {
        self.figures("00").max(self.small * 1.8)
    }

    /// A name's column in a row `width` px wide.
    pub(crate) fn name_column<C>(&self, id: C, width: f32, name: NameShare) -> LineColumn<C> {
        let room = (width * name.share)
            .clamp(self.small * name.least, self.small * name.most)
            .round();
        LineColumn {
            id,
            width: room + COLUMN_LEAD,
            leaves: None,
            roomy: false,
        }
    }

    /// A column of figures `widest` px wide ([`Self::figures`]).
    pub(crate) fn figures_column<C>(id: C, widest: f32) -> LineColumn<C> {
        LineColumn {
            id,
            width: widest + COLUMN_LEAD,
            leaves: None,
            roomy: false,
        }
    }

    /// The five stars' column.
    pub(crate) fn stars_column<C>(&self, id: C) -> LineColumn<C> {
        Self::figures_column(
            id,
            slot_list::star_row_intrinsic_width(self.star, STAR_ROW_SPACING),
        )
    }

    /// The heart's column, the row's last.
    pub(crate) fn heart_column<C>(&self, id: C) -> LineColumn<C> {
        LineColumn {
            id,
            width: self.heart + 2.0 * HEART_PADDING,
            leaves: None,
            roomy: true,
        }
    }
}

/// The columns a list of songs has after the title.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum SongCell {
    Album,
    Genre,
    Stars,
    Time,
    Plays,
    Heart,
}

/// The room a list of songs needs for its figures, by its longest ones.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct SongFigures {
    pub index: f32,
    /// Room of a track number that has no cover to line up with; `None` in a
    /// list without album headers, whose rows have none.
    pub number: Option<f32>,
    pub time: f32,
    pub plays: f32,
}

impl SongFigures {
    /// What the songs of `layout` need, in a list of `count` rows in all.
    pub(crate) fn of(layout: &ListLayout, count: usize, sizes: &OneLineSizes) -> Self {
        Self {
            index: sizes.index(count),
            number: layout.grouped().then(|| sizes.number()),
            time: sizes.figures(&format_duration(layout.longest().max(600))),
            plays: sizes.figures(&Noun::PLAY.count(layout.most_plays().max(10))),
        }
    }
}

/// Which columns a list of songs would show.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct SongTicks {
    pub index: bool,
    pub cover: bool,
    pub album: bool,
    pub genre: bool,
    pub stars: bool,
    pub time: bool,
    pub plays: bool,
    pub heart: bool,
}

/// The columns of a song's row `width` px wide, of those `ticked`. Plays, genre,
/// album and stars step aside for the title in that order; the time and the
/// heart never go.
pub(crate) fn song_columns(
    width: f32,
    sizes: &OneLineSizes,
    figures: &SongFigures,
    ticked: SongTicks,
    sorted: Option<SongCell>,
) -> LineColumns<SongCell> {
    let lead = LineLead {
        indent: 0.0,
        index: ticked.index.then_some(figures.index),
        cover: ticked.cover.then_some(sizes.cover),
        number: figures.number,
    };
    let after = [
        ticked.album.then(|| {
            sizes
                .name_column(SongCell::Album, width, NameShare::LONG)
                .leaving(2)
        }),
        ticked.genre.then(|| {
            sizes
                .name_column(SongCell::Genre, width, NameShare::SHORT)
                .leaving(1)
        }),
        ticked
            .stars
            .then(|| sizes.stars_column(SongCell::Stars).leaving(3)),
        ticked
            .time
            .then(|| OneLineSizes::figures_column(SongCell::Time, figures.time)),
        ticked
            .plays
            .then(|| OneLineSizes::figures_column(SongCell::Plays, figures.plays).leaving(0)),
        ticked.heart.then(|| sizes.heart_column(SongCell::Heart)),
    ];
    LineColumns::fit(width, sizes, lead, after.into_iter().flatten(), sorted)
}

/// [`song_columns`] of the Queue: its ticks, and the plays and the genre a sort
/// brings in.
pub(crate) fn queue_song_columns(
    width: f32,
    sizes: &OneLineSizes,
    figures: &SongFigures,
    ticked: &QueueColumnVisibility,
    sort: Option<QueueSortMode>,
) -> LineColumns<SongCell> {
    let ticks = SongTicks {
        index: ticked.index,
        cover: ticked.thumbnail,
        album: ticked.album,
        genre: genre_column_visible(sort, ticked.genre),
        stars: ticked.stars,
        time: ticked.duration,
        plays: plays_column_visible(sort, ticked.plays),
        heart: ticked.love,
    };
    let sorted = sort.and_then(|sort| match sort {
        QueueSortMode::MostPlayed => Some(SongCell::Plays),
        QueueSortMode::Genre => Some(SongCell::Genre),
        QueueSortMode::Album => Some(SongCell::Album),
        QueueSortMode::Rating => Some(SongCell::Stars),
        QueueSortMode::Artist
        | QueueSortMode::Title
        | QueueSortMode::Duration
        | QueueSortMode::Random => None,
    });
    song_columns(width, sizes, figures, ticks, sorted)
}

/// What leads a one-line row.
pub(crate) enum OneLineLead<'a> {
    Cover(Option<&'a Handle>),
    /// A track number, empty for a song without one; `None` where none of the
    /// album's songs has any.
    Number(Option<String>),
}

/// A name with the page it opens, `None` for plain text.
pub(crate) struct NameLink<M> {
    pub name: String,
    pub open: Option<M>,
}

/// What one column of a row says.
pub(crate) enum LineCell<'a, M> {
    /// A name, from the left, cut to its column.
    Name(NameLink<M>),
    /// A number with its unit, a time or a date, against the right edge.
    Figures(String),
    Stars {
        rating: usize,
        /// The message a click on a star sends.
        rate: Box<dyn Fn(usize) -> M + 'a>,
    },
    Heart {
        loved: bool,
        toggle: M,
    },
}

/// What a one-line row says before its columns.
pub(crate) struct OneLineRow<'a, M> {
    /// What the Index column says.
    pub index: String,
    pub lead: OneLineLead<'a>,
    /// The title and, where the row names one, the artist after it.
    pub text: SlotTextColumn<M>,
    pub mark: Option<SubtitleMark>,
}

/// A row on one line, as the content of its button: `row`, then what `cell`
/// says for each of `columns`. A column it has nothing for is left out of this
/// row, whose title takes the room (the album of a song under its header).
pub(crate) fn one_line_row<'a, C: Copy + PartialEq, M: Clone + 'static>(
    row: OneLineRow<'a, M>,
    columns: &LineColumns<C>,
    mut cell: impl FnMut(C) -> Option<LineCell<'a, M>>,
    sizes: &OneLineSizes,
    style: SlotListSlotStyle,
    ctx: &SlotListRowContext,
    is_current: bool,
) -> Element<'a, M> {
    let small = |text: String, color| {
        slot_list::on_baseline(
            slot_list_text(text, sizes.small, color),
            sizes.small,
            sizes.title,
        )
    };
    let framed = |content: Element<'a, M>, width: f32, align: Alignment| {
        container(content)
            .width(Length::Fixed(width))
            .height(Length::Fill)
            .clip(true)
            .align_x(align)
            .align_y(Alignment::Center)
            .boxed()
    };

    let mut line = Row::<Element<'a, M>>::new()
        .spacing(SONG_ROW_COLUMN_SPACING)
        .align_y(Alignment::Center);
    if let Some(width) = columns.index {
        let ink =
            slot_list::slot_list_static_icon_color(style, crate::theme::fg4(), ctx.opacity * 0.7);
        line = line.push(framed(small(row.index, ink), width, Alignment::End));
    }
    match (row.lead, columns.lead) {
        (OneLineLead::Cover(handle), Some(size)) if columns.cover => {
            line = line.push(slot_list::slot_list_artwork_column(
                handle,
                size,
                ctx.is_center,
                is_current,
                ctx.opacity,
            ));
        }
        (OneLineLead::Number(number), Some(width)) if columns.cover || number.is_some() => {
            let ink =
                slot_list::slot_list_static_icon_color(style, crate::theme::fg4(), ctx.opacity);
            line = line.push(framed(
                small(number.unwrap_or_default(), ink),
                width,
                Alignment::End,
            ));
        }
        // A lone song without its cover starts at the row's edge.
        (OneLineLead::Cover(_) | OneLineLead::Number(_), _) => {}
    }
    line = line.push(slot_list::slot_list_text_beside(
        row.text,
        row.mark,
        style,
        OneLineSizes::artist_least(sizes.artist),
    ));
    for column in &columns.after {
        let (content, align) = match cell(column.id) {
            None => continue,
            Some(LineCell::Name(link)) => {
                let text = crate::widgets::link_text::LinkText::new(link.name)
                    .size(sizes.small)
                    .color(style.subtext_color)
                    .hover_color(style.hover_text_color)
                    .font(crate::theme::ui_font())
                    .on_press(link.open);
                let text = container(slot_list::on_baseline(text, sizes.small, sizes.title));
                let lead = iced::Padding {
                    left: COLUMN_LEAD,
                    ..iced::Padding::ZERO
                };
                (text.padding(lead).boxed(), Alignment::Start)
            }
            Some(LineCell::Figures(figures)) => {
                (small(figures, style.subtext_color), Alignment::End)
            }
            Some(LineCell::Stars { rating, rate }) => (
                slot_list::slot_list_star_rating(rating, sizes.star, style, None, Some(rate)),
                Alignment::End,
            ),
            Some(LineCell::Heart { loved, toggle }) => (
                slot_list::slot_list_favorite_icon(
                    loved,
                    style,
                    sizes.heart,
                    FavoriteIconKind::Heart,
                    Some(toggle),
                ),
                Alignment::Center,
            ),
        };
        line = line.push(framed(content, column.width, align));
    }
    line.padding(iced::Padding {
        left: SLOT_LIST_SLOT_PADDING + columns.indent,
        right: columns.right_padding(),
        ..iced::Padding::ZERO
    })
    .height(Length::Fill)
    .boxed()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Row Density's four steps, flat and as cards, in List and in Albums.
    fn every_size() -> Vec<(OneLineSizes, SongFigures)> {
        use crate::widgets::list_layout::{ListItem, ListMetrics};
        let mut all = Vec::new();
        for (letters, song) in [(50.0, 28.0), (70.0, 40.0), (90.0, 50.0), (110.0, 56.0)] {
            for cards in [false, true] {
                for grouped in [false, true] {
                    let metrics = ListMetrics {
                        song,
                        grouped_song: song,
                        header: 56.0,
                        disc: 26.0,
                        pixel: 1.0,
                        letters,
                        one_line: true,
                    };
                    // A long mix, a favourite and a four-digit queue.
                    let items: Vec<_> = (0..1200)
                        .map(|key| ListItem {
                            key,
                            album_id: "a",
                            disc: None,
                            seconds: 7_300,
                            plays: 1_234,
                        })
                        .collect();
                    let layout = ListLayout::new(&items, metrics, grouped);
                    let card = if cards { letters - 3.0 } else { letters };
                    let letters = SlotListRowMetrics::from_row(card);
                    let sizes = OneLineSizes::new(song, &letters, cards);
                    let figures = SongFigures::of(&layout, layout.item_count(), &sizes);
                    all.push((sizes, figures));
                }
            }
        }
        all
    }

    fn compact() -> (OneLineSizes, SongFigures) {
        every_size()[0]
    }

    fn ticked(on: bool) -> QueueColumnVisibility {
        QueueColumnVisibility {
            select: false,
            index: on,
            thumbnail: on,
            stars: on,
            album: on,
            duration: on,
            love: on,
            plays: on,
            genre: on,
        }
    }

    /// Every sort, with the column it is about.
    const SORTS: [(Option<QueueSortMode>, Option<SongCell>); 9] = [
        (None, None),
        (Some(QueueSortMode::Album), Some(SongCell::Album)),
        (Some(QueueSortMode::Artist), None),
        (Some(QueueSortMode::Title), None),
        (Some(QueueSortMode::Duration), None),
        (Some(QueueSortMode::Genre), Some(SongCell::Genre)),
        (Some(QueueSortMode::Rating), Some(SongCell::Stars)),
        (Some(QueueSortMode::MostPlayed), Some(SongCell::Plays)),
        (Some(QueueSortMode::Random), None),
    ];

    /// The columns that may step aside and are still there.
    fn shown(columns: &LineColumns<SongCell>) -> Vec<SongCell> {
        let columns = columns.after.iter();
        columns
            .filter(|column| column.leaves.is_some())
            .map(|column| column.id)
            .collect()
    }

    /// The Queue's columns at `width`.
    fn of(
        width: f32,
        (sizes, figures): &(OneLineSizes, SongFigures),
        ticked: &QueueColumnVisibility,
        sort: Option<QueueSortMode>,
    ) -> LineColumns<SongCell> {
        queue_song_columns(width, sizes, figures, ticked, sort)
    }

    /// The order the columns leave in as a row narrows a pixel at a time.
    fn leaving(sort: Option<QueueSortMode>) -> Vec<SongCell> {
        let (sizes, ticked) = (compact(), ticked(true));
        let mut left = Vec::new();
        let mut before = shown(&of(1600.0, &sizes, &ticked, sort));
        assert_eq!(before.len(), 4, "a wide row shows every column");
        for width in (300..1600).rev() {
            let now = shown(&of(width as f32, &sizes, &ticked, sort));
            left.extend(before.iter().filter(|name| !now.contains(name)));
            assert!(
                now.iter().all(|name| before.contains(name)),
                "a column came back at {width}"
            );
            before = now;
        }
        left
    }

    #[test]
    fn columns_step_aside_in_order_and_the_sorted_one_last() {
        assert_eq!(
            leaving(None),
            [
                SongCell::Plays,
                SongCell::Genre,
                SongCell::Album,
                SongCell::Stars
            ]
        );
        assert_eq!(
            leaving(Some(QueueSortMode::MostPlayed)),
            [
                SongCell::Genre,
                SongCell::Album,
                SongCell::Stars,
                SongCell::Plays
            ]
        );
        assert_eq!(
            leaving(Some(QueueSortMode::Genre)),
            [
                SongCell::Plays,
                SongCell::Album,
                SongCell::Stars,
                SongCell::Genre
            ]
        );
        assert_eq!(
            leaving(Some(QueueSortMode::Album)),
            [
                SongCell::Plays,
                SongCell::Genre,
                SongCell::Stars,
                SongCell::Album
            ]
        );
        assert_eq!(
            leaving(Some(QueueSortMode::Rating)),
            [
                SongCell::Plays,
                SongCell::Genre,
                SongCell::Album,
                SongCell::Stars
            ]
        );
    }

    /// At every density, in windows of 300 to 1600 px and the interface at 80
    /// to 125 percent, with every column on: the time and the heart are there
    /// at their own width, what steps aside does it for a title under its
    /// room, and what is left fits beside a title that can be read.
    #[test]
    fn nothing_overlaps_at_any_width() {
        for list in every_size() {
            let (sizes, figures) = list;
            for (sort, sorted) in SORTS {
                // 300 px at 125 percent, 1600 px at 80, with the Select column
                // and without.
                for width in 200..=2000 {
                    let width = width as f32;
                    let columns = of(width, &list, &ticked(true), sort);
                    let at = format!("{width} {sort:?} {sizes:?}");
                    let time = columns.width_of(SongCell::Time);
                    assert_eq!(time, Some(figures.time + COLUMN_LEAD), "{at}");
                    let heart = columns.width_of(SongCell::Heart);
                    assert_eq!(heart, Some(sizes.heart + 8.0), "{at}");
                    assert!(columns.title_room(width) > 0.0, "{at}");
                    if width >= 240.0 {
                        assert!(columns.title_room(width) >= 40.0, "{at}");
                    }
                    let room = columns.title_room(width);
                    if room < OneLineSizes::title_least(sizes.title) {
                        let left = shown(&columns);
                        assert!(left.iter().all(|cell| Some(*cell) == sorted), "{at}");
                    }
                    if room < OneLineSizes::title_least_beside_sorted(sizes.title) {
                        assert!(shown(&columns).is_empty(), "{at}");
                    }
                    if columns.title_room(width) >= OneLineSizes::artist_least(sizes.artist)
                        && width >= 420.0
                    {
                        assert!(columns.index.is_some() && columns.cover, "{at}");
                    }
                }
            }
        }
    }

    /// What a list is sorted by is what its owner is reading: it stays while
    /// the title has 100 px at Compact, where the others go under 150.
    #[test]
    fn the_sorted_column_stays_in_a_narrow_list() {
        let sizes = compact();
        let ticks = QueueColumnVisibility::default();
        for (sort, name) in [
            (QueueSortMode::MostPlayed, SongCell::Plays),
            (QueueSortMode::Rating, SongCell::Stars),
        ] {
            let sorted = of(330.0, &sizes, &ticks, Some(sort));
            assert_eq!(shown(&sorted), [name]);
            assert!(sorted.title_room(330.0) >= 100.0, "{sort:?}");
        }
        let unsorted = of(330.0, &sizes, &ticks, None);
        assert!(unsorted.title_room(330.0) >= 150.0);
        // Down to its own limit, and no further.
        let sort = Some(QueueSortMode::MostPlayed);
        let narrowest = (200..600)
            .map(|width| width as f32)
            .find(|width| !shown(&of(*width, &sizes, &ticks, sort)).is_empty());
        let narrowest = narrowest.expect("a width that shows the plays");
        let columns = of(narrowest, &sizes, &ticks, sort);
        assert!((100.0..101.0).contains(&columns.title_room(narrowest)));
    }

    /// The title keeps the same number of letters at every density, not the
    /// same number of pixels.
    #[test]
    fn the_titles_limits_grow_with_its_letters() {
        assert_eq!(OneLineSizes::title_least(compact().0.title), 150.0);
        assert_eq!(
            OneLineSizes::title_least_beside_sorted(compact().0.title),
            100.0
        );
        for (sizes, _) in every_size() {
            let letters = OneLineSizes::title_least(sizes.title) / sizes.title;
            assert!((letters - 150.0 / 13.0).abs() < 0.05, "{sizes:?}");
        }
        // The owner's Comfortable list: the stars make room there, and stay at
        // Compact.
        let ticks = QueueColumnVisibility::default();
        let at = |list: (OneLineSizes, SongFigures)| shown(&of(516.0, &list, &ticks, None));
        assert_eq!(at(compact()), [SongCell::Stars]);
        assert!(at(every_size()[8]).is_empty());
    }

    /// An unticked column never shows, but for the two a sort brings in.
    #[test]
    fn only_ticked_and_sorted_columns_show() {
        let sizes = compact();
        for (sort, _) in SORTS {
            let columns = of(1600.0, &sizes, &ticked(false), sort);
            let expected: &[SongCell] = match sort {
                Some(QueueSortMode::MostPlayed) => &[SongCell::Plays],
                Some(QueueSortMode::Genre) => &[SongCell::Genre],
                _ => &[],
            };
            assert_eq!(shown(&columns), expected);
            assert_eq!((columns.index, columns.lead), (None, None));
            assert_eq!(columns.after.len(), expected.len());
        }
    }

    /// Without covers, only a row under a header leads with a cell.
    #[test]
    fn a_track_number_keeps_a_cell_only_in_albums() {
        for (list, albums) in every_size().into_iter().zip([false, true].repeat(8)) {
            let mut ticks = ticked(true);
            let with = of(800.0, &list, &ticks, None);
            assert_eq!((with.lead, with.cover), (Some(list.0.cover), true));
            ticks.thumbnail = false;
            let without = of(800.0, &list, &ticks, None);
            assert_eq!(without.lead.is_some(), albums);
            assert!(!without.cover);
        }
    }

    /// The artist's limit is 56 px at Compact and grows with the
    /// letters; a cover clears its row by whole pixels.
    #[test]
    fn sizes_follow_the_letters() {
        assert_eq!(OneLineSizes::artist_least(compact().0.artist), 56.0);
        assert_eq!(compact().0.cover, 22.0);
        assert_eq!(OneLineSizes::cover(28.0, true), 18.0);
        let least: Vec<f32> = every_size()
            .iter()
            .step_by(4)
            .map(|(sizes, _)| OneLineSizes::artist_least(sizes.artist))
            .collect();
        assert!(least.is_sorted_by(|a, b| a < b), "{least:?}");
    }
}
