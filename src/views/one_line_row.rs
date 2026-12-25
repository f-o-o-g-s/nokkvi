//! The one-line song row of the Queue's List and Albums (Queue Row Height's
//! One Line): what fits it, how wide each column is, and the row itself.
//!
//! [`OneLineColumns::of`] decides from the row's own width, so every row of a
//! list shows the same columns. Each column keeps the width it is given; the
//! title and the artist right after it share what is left, by measure.

use iced::{
    Alignment, Element, Length, Widget as _,
    widget::{Row, container, image::Handle},
};
use nokkvi_data::utils::{formatters::format_duration, noun::Noun};

use super::{
    queue::{QueueColumnVisibility, QueueSortMode},
    song_list_pane::{
        SONG_ROW_COLUMN_SPACING, SongListRowEvent, genre_column_visible, plays_column_visible,
    },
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

/// The same for the column the queue is sorted by, which stays longer: 100 px
/// at Compact.
const TITLE_LEAST_BESIDE_SORTED_EM: f32 = 100.0 / 13.0;

/// The least room an artist is cut to, in its own letters: 56 px at Compact.
const ARTIST_LEAST_EM: f32 = 5.1;

/// Room before a column that stands after the title, on top of the row's own
/// spacing.
const COLUMN_LEAD: f32 = 6.0;

/// Room beside the heart, on each side.
pub(crate) const HEART_PADDING: f32 = 4.0;

/// The row's right edge: less beside a heart, which brings its own.
fn right_padding(heart: bool) -> f32 {
    if heart { 4.0 } else { 12.0 }
}

/// The widest `label` can get with other digits in it, with a little room for
/// the pixel grid.
pub(crate) fn figures_width(label: &str, face: TextFace) -> f32 {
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

/// The sizes a list's one-line rows are drawn at: Row Density's letters and
/// the widths they need. One set for the whole list.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct OneLineSizes {
    pub title: f32,
    pub artist: f32,
    /// Album, genre, time, plays, index and track number.
    pub small: f32,
    pub star: f32,
    pub heart: f32,
    pub cover: f32,
    /// Room of a track number that has no cover to line up with; zero in List,
    /// whose rows have none.
    pub track: f32,
    /// Room the list's longest index, time and plays take.
    pub index: f32,
    pub time: f32,
    pub plays: f32,
}

impl OneLineSizes {
    /// The sizes `layout`'s songs are drawn at, `metrics` being their letters.
    /// `cards`: the rows are drawn as rounded cards, with a gap between them.
    pub(crate) fn of(layout: &ListLayout, metrics: &SlotListRowMetrics, cards: bool) -> Self {
        let small = metrics.metadata_size;
        let face = TextFace::new(small, crate::theme::ui_font());
        Self {
            title: metrics.title_size_lg,
            artist: metrics.subtitle_size,
            small,
            star: metrics.title_size,
            heart: metrics.star_size,
            cover: Self::cover(layout.metrics().song, cards),
            track: if layout.grouped() {
                figures_width("00", face).max(small * 1.8)
            } else {
                0.0
            },
            index: figures_width(&layout.item_count().max(10).to_string(), face),
            time: figures_width(&format_duration(layout.longest().max(600)), face),
            plays: figures_width(&Noun::PLAY.count(layout.most_plays().max(10)), face),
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

    /// The room it has before even the column the queue is sorted by does.
    fn title_least_beside_sorted(size: f32) -> f32 {
        (size * TITLE_LEAST_BESIDE_SORTED_EM).round()
    }

    /// The least room an artist in letters of `size` is cut to; a shorter one
    /// shows whole in less.
    pub(crate) fn artist_least(size: f32) -> f32 {
        (size * ARTIST_LEAST_EM).round()
    }
}

/// A column that steps aside when the title is short of room.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Yielding {
    Plays,
    Genre,
    Album,
    Stars,
}

impl Yielding {
    #[cfg(test)]
    fn name(self) -> &'static str {
        match self {
            Self::Plays => "plays",
            Self::Genre => "genre",
            Self::Album => "album",
            Self::Stars => "stars",
        }
    }

    /// The first to go first.
    const ORDER: [Self; 4] = [Self::Plays, Self::Genre, Self::Album, Self::Stars];

    /// The one a sort is about.
    fn sorted_by(sort: QueueSortMode) -> Option<Self> {
        match sort {
            QueueSortMode::MostPlayed => Some(Self::Plays),
            QueueSortMode::Genre => Some(Self::Genre),
            QueueSortMode::Album => Some(Self::Album),
            QueueSortMode::Rating => Some(Self::Stars),
            QueueSortMode::Artist
            | QueueSortMode::Title
            | QueueSortMode::Duration
            | QueueSortMode::Random => None,
        }
    }
}

/// The columns of a one-line row and their widths, `None` for one that is not
/// there.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub(crate) struct OneLineColumns {
    pub index: Option<f32>,
    /// The cover, or the track number in its place under a header.
    pub lead: Option<f32>,
    /// `lead` is a cover's, so a row without a number keeps its room and every
    /// title starts on one edge.
    pub cover: bool,
    pub album: Option<f32>,
    pub genre: Option<f32>,
    pub stars: Option<f32>,
    pub time: Option<f32>,
    pub plays: Option<f32>,
    pub heart: Option<f32>,
}

impl OneLineColumns {
    /// The columns of a row `width` px wide, of those `ticked`. While the title
    /// has less than [`OneLineSizes::title_least`], they step aside one by one:
    /// plays, genre, album, stars. The one the queue is sorted by goes last, and
    /// stays with less room for the title. In a sliver the index and the cover
    /// follow; the time and the heart never go.
    pub(crate) fn of(
        width: f32,
        sizes: &OneLineSizes,
        ticked: &QueueColumnVisibility,
        sort: Option<QueueSortMode>,
    ) -> Self {
        // Names have no width of their own to go by: a share of the row, kept
        // to a readable stretch of letters.
        let name = |share: f32, least: f32, most: f32| {
            (width * share)
                .clamp(sizes.small * least, sizes.small * most)
                .round()
                + COLUMN_LEAD
        };
        let stars = slot_list::star_row_intrinsic_width(sizes.star, STAR_ROW_SPACING);
        let track = (sizes.track > 0.0).then_some(sizes.track);
        let mut columns = Self {
            index: ticked.index.then_some(sizes.index),
            lead: if ticked.thumbnail {
                Some(sizes.cover)
            } else {
                track
            },
            cover: ticked.thumbnail,
            album: ticked.album.then(|| name(0.2, 12.0, 30.0)),
            genre: genre_column_visible(sort, ticked.genre).then(|| name(0.1, 8.0, 16.0)),
            stars: ticked.stars.then_some(stars + COLUMN_LEAD),
            time: ticked.duration.then_some(sizes.time + COLUMN_LEAD),
            plays: plays_column_visible(sort, ticked.plays).then_some(sizes.plays + COLUMN_LEAD),
            heart: ticked.love.then_some(sizes.heart + 2.0 * HEART_PADDING),
        };

        let sorted = sort.and_then(Yielding::sorted_by);
        let others = Yielding::ORDER
            .into_iter()
            .filter(|column| Some(*column) != sorted);
        for column in others.chain(sorted) {
            let least = if Some(column) == sorted {
                OneLineSizes::title_least_beside_sorted(sizes.title)
            } else {
                OneLineSizes::title_least(sizes.title)
            };
            if columns.title_room(width) >= least {
                break;
            }
            *match column {
                Yielding::Plays => &mut columns.plays,
                Yielding::Genre => &mut columns.genre,
                Yielding::Album => &mut columns.album,
                Yielding::Stars => &mut columns.stars,
            } = None;
        }
        if columns.title_room(width) < OneLineSizes::artist_least(sizes.artist) {
            columns.index = None;
        }
        if columns.title_room(width) < OneLineSizes::artist_least(sizes.artist) && columns.cover {
            columns.cover = false;
            columns.lead = track;
        }
        columns
    }

    /// The columns there are, from the left, without the title.
    fn widths(&self) -> impl Iterator<Item = f32> {
        [
            self.index, self.lead, self.album, self.genre, self.stars, self.time, self.plays,
            self.heart,
        ]
        .into_iter()
        .flatten()
    }

    /// What the title and the artist share in a row `width` px wide.
    pub(crate) fn title_room(&self, width: f32) -> f32 {
        let columns: f32 = self
            .widths()
            .map(|column| column + SONG_ROW_COLUMN_SPACING)
            .sum();
        width - SLOT_LIST_SLOT_PADDING - right_padding(self.heart.is_some()) - columns
    }
}

/// What leads a one-line row.
pub(crate) enum OneLineLead<'a> {
    Cover(Option<&'a Handle>),
    /// A track number, empty for a song without one; `None` where none of the
    /// album's songs has any.
    Track(Option<String>),
}

/// A name with the page it opens, `None` for plain text.
pub(crate) struct NameLink<M> {
    pub name: String,
    pub open: Option<M>,
}

/// What a one-line row says.
pub(crate) struct OneLineSong<'a, M> {
    pub lead: OneLineLead<'a>,
    /// The title and, where the row names one, the artist after it.
    pub text: SlotTextColumn<M>,
    pub mark: Option<SubtitleMark>,
    /// `None` under a header, which names it: the title takes its room.
    pub album: Option<NameLink<M>>,
    pub genre: NameLink<M>,
    pub rating: usize,
    pub time: String,
    pub plays: u32,
    pub loved: bool,
}

/// A song on one line in `columns`, as the content of its row's button.
pub(crate) fn one_line_row<'a, M: Clone + 'static>(
    song: OneLineSong<'a, M>,
    columns: OneLineColumns,
    sizes: &OneLineSizes,
    style: SlotListSlotStyle,
    ctx: &SlotListRowContext,
    is_current: bool,
    on_event: &(impl Fn(SongListRowEvent) -> M + Clone + 'a),
) -> Element<'a, M> {
    let small = |text: String, color| {
        slot_list::on_baseline(
            slot_list_text(text, sizes.small, color),
            sizes.small,
            sizes.title,
        )
    };
    let cell = |content: Element<'a, M>, width: f32, align: Alignment| {
        container(content)
            .width(Length::Fixed(width))
            .height(Length::Fill)
            .clip(true)
            .align_x(align)
            .align_y(Alignment::Center)
            .boxed()
    };
    let name = |link: NameLink<M>, width: f32| {
        let text = crate::widgets::link_text::LinkText::new(link.name)
            .size(sizes.small)
            .color(style.subtext_color)
            .hover_color(style.hover_text_color)
            .font(crate::theme::ui_font())
            .on_press(link.open);
        let text = container(slot_list::on_baseline(text, sizes.small, sizes.title)).padding(
            iced::Padding {
                left: COLUMN_LEAD,
                ..iced::Padding::ZERO
            },
        );
        cell(text.boxed(), width, Alignment::Start)
    };

    let mut row = Row::<Element<'a, M>>::new()
        .spacing(SONG_ROW_COLUMN_SPACING)
        .align_y(Alignment::Center);
    if let Some(width) = columns.index {
        let ink =
            slot_list::slot_list_static_icon_color(style, crate::theme::fg4(), ctx.opacity * 0.7);
        let index = small((ctx.item_index + 1).to_string(), ink);
        row = row.push(cell(index, width, Alignment::End));
    }
    match (song.lead, columns.lead) {
        (OneLineLead::Cover(handle), Some(size)) if columns.cover => {
            row = row.push(slot_list::slot_list_artwork_column(
                handle,
                size,
                ctx.is_center,
                is_current,
                ctx.opacity,
            ));
        }
        (OneLineLead::Track(number), Some(width)) if columns.cover || number.is_some() => {
            let ink =
                slot_list::slot_list_static_icon_color(style, crate::theme::fg4(), ctx.opacity);
            row = row.push(cell(
                small(number.unwrap_or_default(), ink),
                width,
                Alignment::End,
            ));
        }
        // A lone song without its cover starts at the row's edge.
        (OneLineLead::Cover(_) | OneLineLead::Track(_), _) => {}
    }
    row = row.push(slot_list::slot_list_text_beside(
        song.text,
        song.mark,
        style,
        OneLineSizes::artist_least(sizes.artist),
    ));
    if let (Some(width), Some(album)) = (columns.album, song.album) {
        row = row.push(name(album, width));
    }
    if let Some(width) = columns.genre {
        row = row.push(name(song.genre, width));
    }
    if let Some(width) = columns.stars {
        let (item, rate) = (ctx.item_index, on_event.clone());
        let stars = slot_list::slot_list_star_rating(
            song.rating,
            sizes.star,
            style,
            None,
            Some(move |star: usize| rate(SongListRowEvent::SetRating(item, star))),
        );
        row = row.push(cell(stars, width, Alignment::End));
    }
    if let Some(width) = columns.time {
        let time = small(song.time, style.subtext_color);
        row = row.push(cell(time, width, Alignment::End));
    }
    if let Some(width) = columns.plays {
        let plays = small(Noun::PLAY.count(song.plays), style.subtext_color);
        row = row.push(cell(plays, width, Alignment::End));
    }
    if let Some(width) = columns.heart {
        let heart = slot_list::slot_list_favorite_icon(
            song.loved,
            style,
            sizes.heart,
            FavoriteIconKind::Heart,
            Some(on_event(SongListRowEvent::ToggleLove(ctx.item_index))),
        );
        row = row.push(cell(heart, width, Alignment::Center));
    }
    row.padding(iced::Padding {
        left: SLOT_LIST_SLOT_PADDING,
        right: right_padding(columns.heart.is_some()),
        ..iced::Padding::ZERO
    })
    .height(Length::Fill)
    .boxed()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Row Density's four steps, flat and as cards, in List and in Albums.
    fn every_size() -> Vec<OneLineSizes> {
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
                            ..ListItem::default()
                        })
                        .collect();
                    let layout = ListLayout::new(&items, metrics, grouped);
                    let card = if cards { letters - 3.0 } else { letters };
                    let letters = SlotListRowMetrics::from_row(card);
                    all.push(OneLineSizes::of(&layout, &letters, cards));
                }
            }
        }
        all
    }

    fn compact() -> OneLineSizes {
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

    const SORTS: [Option<QueueSortMode>; 9] = [
        None,
        Some(QueueSortMode::Album),
        Some(QueueSortMode::Artist),
        Some(QueueSortMode::Title),
        Some(QueueSortMode::Duration),
        Some(QueueSortMode::Genre),
        Some(QueueSortMode::Rating),
        Some(QueueSortMode::MostPlayed),
        Some(QueueSortMode::Random),
    ];

    /// The yielding columns still there, by name.
    fn shown(columns: &OneLineColumns) -> Vec<&'static str> {
        [
            ("album", columns.album),
            ("genre", columns.genre),
            ("stars", columns.stars),
            ("plays", columns.plays),
        ]
        .into_iter()
        .filter_map(|(name, width)| width.map(|_| name))
        .collect()
    }

    /// The order the columns leave in as a row narrows a pixel at a time.
    fn leaving(sort: Option<QueueSortMode>) -> Vec<&'static str> {
        let (sizes, ticked) = (compact(), ticked(true));
        let mut left = Vec::new();
        let mut before = shown(&OneLineColumns::of(1600.0, &sizes, &ticked, sort));
        assert_eq!(before.len(), 4, "a wide row shows every column");
        for width in (300..1600).rev() {
            let now = shown(&OneLineColumns::of(width as f32, &sizes, &ticked, sort));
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
        assert_eq!(leaving(None), ["plays", "genre", "album", "stars"]);
        assert_eq!(
            leaving(Some(QueueSortMode::MostPlayed)),
            ["genre", "album", "stars", "plays"]
        );
        assert_eq!(
            leaving(Some(QueueSortMode::Genre)),
            ["plays", "album", "stars", "genre"]
        );
        assert_eq!(
            leaving(Some(QueueSortMode::Album)),
            ["plays", "genre", "stars", "album"]
        );
        assert_eq!(
            leaving(Some(QueueSortMode::Rating)),
            ["plays", "genre", "album", "stars"]
        );
    }

    /// At every density, in windows of 300 to 1600 px and the interface at 80
    /// to 125 percent, with every column on: the time and the heart are there
    /// at their own width, what steps aside does it for a title under its
    /// room, and what is left fits beside a title that can be read.
    #[test]
    fn nothing_overlaps_at_any_width() {
        for sizes in every_size() {
            for sort in SORTS {
                // 300 px at 125 percent, 1600 px at 80, with the Select column
                // and without.
                for width in 200..=2000 {
                    let width = width as f32;
                    let columns = OneLineColumns::of(width, &sizes, &ticked(true), sort);
                    let at = format!("{width} {sort:?} {sizes:?}");
                    assert_eq!(columns.time, Some(sizes.time + COLUMN_LEAD), "{at}");
                    assert_eq!(columns.heart, Some(sizes.heart + 8.0), "{at}");
                    assert!(columns.title_room(width) > 0.0, "{at}");
                    if width >= 240.0 {
                        assert!(columns.title_room(width) >= 40.0, "{at}");
                    }
                    let sorted = sort.and_then(Yielding::sorted_by).map(Yielding::name);
                    let room = columns.title_room(width);
                    if room < OneLineSizes::title_least(sizes.title) {
                        let left = shown(&columns);
                        assert!(left.iter().all(|name| Some(*name) == sorted), "{at}");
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
            (QueueSortMode::MostPlayed, "plays"),
            (QueueSortMode::Rating, "stars"),
        ] {
            let sorted = OneLineColumns::of(330.0, &sizes, &ticks, Some(sort));
            assert_eq!(shown(&sorted), [name]);
            assert!(sorted.title_room(330.0) >= 100.0, "{sort:?}");
        }
        let unsorted = OneLineColumns::of(330.0, &sizes, &ticks, None);
        assert!(unsorted.title_room(330.0) >= 150.0);
        // Down to its own limit, and no further.
        let sort = Some(QueueSortMode::MostPlayed);
        let narrowest = (200..600)
            .map(|width| width as f32)
            .find(|width| !shown(&OneLineColumns::of(*width, &sizes, &ticks, sort)).is_empty());
        let narrowest = narrowest.expect("a width that shows the plays");
        let columns = OneLineColumns::of(narrowest, &sizes, &ticks, sort);
        assert!((100.0..101.0).contains(&columns.title_room(narrowest)));
    }

    /// The title keeps the same number of letters at every density, not the
    /// same number of pixels.
    #[test]
    fn the_titles_limits_grow_with_its_letters() {
        assert_eq!(OneLineSizes::title_least(compact().title), 150.0);
        assert_eq!(
            OneLineSizes::title_least_beside_sorted(compact().title),
            100.0
        );
        for sizes in every_size() {
            let letters = OneLineSizes::title_least(sizes.title) / sizes.title;
            assert!((letters - 150.0 / 13.0).abs() < 0.05, "{sizes:?}");
        }
        // The owner's Comfortable list: the stars make room there, and stay at
        // Compact.
        let ticks = QueueColumnVisibility::default();
        let at = |sizes: &OneLineSizes| shown(&OneLineColumns::of(516.0, sizes, &ticks, None));
        assert_eq!(at(&compact()), ["stars"]);
        assert!(at(&every_size()[8]).is_empty());
    }

    /// An unticked column never shows, but for the two a sort brings in.
    #[test]
    fn only_ticked_and_sorted_columns_show() {
        let sizes = compact();
        for sort in SORTS {
            let columns = OneLineColumns::of(1600.0, &sizes, &ticked(false), sort);
            let expected: &[&str] = match sort {
                Some(QueueSortMode::MostPlayed) => &["plays"],
                Some(QueueSortMode::Genre) => &["genre"],
                _ => &[],
            };
            assert_eq!(shown(&columns), expected);
            assert_eq!((columns.index, columns.lead), (None, None));
            assert_eq!((columns.time, columns.heart), (None, None));
        }
    }

    /// Without covers, only a row under a header leads with a cell.
    #[test]
    fn a_track_number_keeps_a_cell_only_in_albums() {
        for (sizes, albums) in every_size().into_iter().zip([false, true].repeat(8)) {
            let mut ticks = ticked(true);
            let with = OneLineColumns::of(800.0, &sizes, &ticks, None);
            assert_eq!((with.lead, with.cover), (Some(sizes.cover), true));
            ticks.thumbnail = false;
            let without = OneLineColumns::of(800.0, &sizes, &ticks, None);
            assert_eq!(without.lead.is_some(), albums);
            assert!(!without.cover);
        }
    }

    /// The artist's limit is 56 px at Compact and grows with the
    /// letters; a cover clears its row by whole pixels.
    #[test]
    fn sizes_follow_the_letters() {
        assert_eq!(OneLineSizes::artist_least(compact().artist), 56.0);
        assert_eq!(compact().cover, 22.0);
        assert_eq!(OneLineSizes::cover(28.0, true), 18.0);
        let least: Vec<f32> = every_size()
            .iter()
            .step_by(4)
            .map(|sizes| OneLineSizes::artist_least(sizes.artist))
            .collect();
        assert!(least.is_sorted_by(|a, b| a < b), "{least:?}");
    }
}
