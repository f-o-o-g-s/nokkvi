//! What the plates of Your Year and its picture are both made of.

use iced::{
    Alignment, Color, ContentFit, Element, Length, Widget as _,
    font::Weight,
    widget::{Column, Row, column, container, image, row, space, text},
};
use nokkvi_data::{types::stats::Ranked, utils::noun::Noun};

use crate::{
    state::{MonthAlbum, RecapCovers},
    theme,
    widgets::{count_with_commas, format_count_with_commas},
};

/// One line of text, cut at the end of its room.
pub(super) fn line<'a, M: 'a>(
    words: impl text::IntoFragment<'a>,
    size: f32,
    weight: Weight,
    ink: Color,
) -> Element<'a, M> {
    text(words)
        .size(size)
        .font(theme::weighted_ui_font(weight))
        .color(ink)
        .wrapping(text::Wrapping::None)
        .ellipsis(text::Ellipsis::End)
        .boxed()
}

/// [`line`] over the whole width it has.
pub(super) fn wide_line<'a, M: 'a>(
    words: impl text::IntoFragment<'a>,
    size: f32,
    weight: Weight,
    ink: Color,
) -> Element<'a, M> {
    container(line(words, size, weight, ink))
        .width(Length::Fill)
        .boxed()
}

/// A plate's heading, in capitals.
pub(super) fn heading<'a, M: 'a>(words: &str, size: f32) -> Element<'a, M> {
    line(
        words.to_uppercase(),
        size,
        Weight::Bold,
        theme::accent_bright(),
    )
}

/// The year in large figures.
pub(super) fn year<'a, M: 'a>(year: i32, size: f32) -> Element<'a, M> {
    text(year.to_string())
        .size(size)
        .line_height(1.0)
        .font(theme::weighted_ui_font(Weight::Bold))
        .color(theme::fg0())
        .wrapping(text::Wrapping::None)
        .boxed()
}

/// What the songs' lengths add up to, and in what: "~1,350" and "estimated
/// hours", or minutes for less than one. `None` where it isn't known, as for
/// some years of ListenBrainz.
pub(super) fn estimate(seconds: u64) -> Option<(String, &'static str)> {
    const HOURS: Noun = Noun::new("estimated hour", "estimated hours");
    const MINUTES: Noun = Noun::new("estimated minute", "estimated minutes");
    let minutes = (seconds + 30) / 60;
    let (n, unit) = match minutes {
        _ if seconds == 0 => return None,
        0..60 => (minutes.max(1), MINUTES),
        60.. => ((seconds + 1800) / 3600, HOURS),
    };
    let n = u32::try_from(n).unwrap_or(u32::MAX);
    Some((format!("~{}", format_count_with_commas(n)), unit.word(n)))
}

/// "579 plays".
pub(super) fn plays(plays: u32) -> String {
    count_with_commas(plays as usize, Noun::PLAY)
}

/// A square cover, or the empty square a row without one has.
///
/// A picture that is saved has its corners cut out of the cover itself: the
/// renderer that draws it off screen knows no round ones.
pub(super) fn cover<'a, M: 'a>(
    handle: Option<&image::Handle>,
    size: f32,
    radius: iced::border::Radius,
) -> Element<'a, M> {
    let is_empty = handle.is_none();
    let picture = handle.map(|handle| {
        image(handle.clone())
            .content_fit(ContentFit::Cover)
            .border_radius(radius)
            .width(size)
            .height(size)
    });
    container(picture)
        .width(size)
        .height(size)
        .style(move |_| container::Style {
            background: is_empty.then(|| theme::bg2().into()),
            border: iced::Border {
                radius,
                ..iced::Border::default()
            },
            ..container::Style::default()
        })
        .boxed()
}

/// How the albums of the months stand.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(super) struct MonthsGrid {
    pub columns: usize,
    pub rows: usize,
    pub cover: f32,
    /// The names stand beside the covers, where a cell is much wider than
    /// high.
    pub beside: bool,
}

/// The room under a cover for the month and the album, and between two cells.
#[derive(Debug, Clone, Copy)]
pub(super) struct MonthsText {
    pub size: f32,
    pub gap: f32,
}

impl MonthsText {
    /// The names' height under a cover.
    fn names(self) -> f32 {
        (self.size * 1.4).ceil() * 2.0 + 6.0
    }
}

impl MonthsGrid {
    /// The grid with the largest covers for `count` months in `width` by
    /// `height`.
    pub(super) fn fit(count: usize, width: f32, height: f32, words: MonthsText) -> Self {
        let count = count.max(1);
        let mut best: Option<Self> = None;
        for columns in 1..=count {
            let rows = count.div_ceil(columns);
            // A last row with a cover or two in it looks left over.
            if rows > 1 && rows * columns - count > columns / 2 {
                continue;
            }
            let cell_width = (width - words.gap * (columns - 1) as f32) / columns as f32;
            let cell_height = (height - words.gap * (rows - 1) as f32) / rows as f32;
            // One or two covers would stand far apart with their names below.
            let shapes: &[bool] = if count <= 2 { &[true] } else { &[false, true] };
            for beside in shapes.iter().copied() {
                let cover = if beside {
                    // The names need the rest, or they are cut to nothing.
                    cell_height.min(cell_width * 0.6)
                } else {
                    cell_width.min(cell_height - words.names())
                };
                let cover = cover.max(8.0).floor();
                if best.is_none_or(|best| cover > best.cover) {
                    best = Some(Self {
                        columns,
                        rows,
                        cover,
                        beside,
                    });
                }
            }
        }
        best.unwrap_or(Self {
            columns: count,
            rows: 1,
            cover: 8.0,
            beside: false,
        })
    }
}

/// The album of each month, where one of the grid's lengths is `pixels` of the
/// screen's.
pub(super) fn months<'a, M: 'a>(
    months: &'a [MonthAlbum],
    covers: &'a RecapCovers,
    grid: MonthsGrid,
    words: MonthsText,
    pixels: f32,
) -> Element<'a, M> {
    let rows = months.chunks(grid.columns).map(|months| {
        let mut cells =
            Row::<Element<'a, M>>::new().spacing(if grid.beside { words.gap } else { 0.0 });
        for column in 0..grid.columns {
            // A row reaches both edges, and an unfinished one keeps the
            // columns of the one above.
            if column > 0 && !grid.beside {
                cells = cells.push(space().width(Length::Fill).boxed());
            }
            cells = cells.push(match months.get(column) {
                Some(month) => month_cell(covers, month, grid, words, pixels),
                None if grid.beside => space().width(Length::Fill).boxed(),
                None => space().width(grid.cover).boxed(),
            });
        }
        cells.boxed()
    });
    Column::with_children(rows).spacing(words.gap).boxed()
}

fn month_cell<'a, M: 'a>(
    covers: &'a RecapCovers,
    month: &'a MonthAlbum,
    grid: MonthsGrid,
    words: MonthsText,
    pixels: f32,
) -> Element<'a, M> {
    let album = month.album.as_ref();
    let picture = cover(
        (album.and_then(|album| album.id.as_ref()))
            .and_then(|id| covers.large.get(id))
            .map(|copies| copies.at(grid.cover * pixels)),
        grid.cover,
        theme::ui_radius_md(),
    );
    let MonthsText { size, .. } = words;
    let name = album.map_or("", |album| album.name.as_str());
    let month = line(month.month, size, Weight::Bold, theme::accent_bright());
    if !grid.beside {
        return column![
            picture,
            space().height(6),
            month,
            wide_line(name, size, Weight::Normal, theme::fg0()),
        ]
        .width(grid.cover)
        .boxed();
    }
    let album = album.map(|album| {
        column![
            text(name)
                .size(size * 1.9)
                .font(theme::weighted_ui_font(Weight::Bold))
                .color(theme::fg0()),
            text(album.by.as_str())
                .size(size)
                .font(theme::ui_font())
                .color(theme::fg2()),
            line(plays(album.plays), size, Weight::Normal, theme::fg3()),
        ]
        .spacing(4)
    });
    row![
        picture,
        container(column![month, album].spacing(6))
            .width(Length::Fill)
            .height(Length::Shrink.max(grid.cover))
            .clip(true),
    ]
    .spacing(words.gap * 2.0)
    .align_y(Alignment::Center)
    .width(Length::Fill)
    .boxed()
}

/// A list of names with their plays, as the picture has it.
pub(super) fn short_list<'a, M: 'a>(
    title: &'a str,
    list: &'a [Ranked],
    size: f32,
    row_height: f32,
) -> Element<'a, M> {
    let rows = list.iter().zip(1..).map(|(ranked, place): (_, u32)| {
        row![
            container(line(place.to_string(), size, Weight::Normal, theme::fg4()))
                .width(size * 1.7),
            wide_line(ranked.name.as_str(), size, Weight::Normal, theme::fg0()),
            space().width(12),
            line(
                format_count_with_commas(ranked.plays),
                size,
                Weight::Normal,
                theme::fg2()
            ),
        ]
        .align_y(Alignment::Center)
        .height(row_height)
        .boxed()
    });
    column![
        line(title, size, Weight::Bold, theme::accent_bright()),
        space().height(size * 0.5),
        Column::with_children(rows),
    ]
    .width(Length::Fill)
    .boxed()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Whatever the count and the room, the covers and their names stay in it.
    #[test]
    fn the_months_fit_their_room() {
        let words = MonthsText {
            size: 13.0,
            gap: 12.0,
        };
        for (width, height) in [(1170.0, 560.0), (500.0, 860.0), (984.0, 400.0)] {
            for count in 1..=12 {
                let grid = MonthsGrid::fit(count, width, height, words);
                assert!(grid.rows * grid.columns >= count, "{count}: {grid:?}");
                let (columns, rows) = (grid.columns as f32, grid.rows as f32);
                let names = if grid.beside { 0.0 } else { words.names() };
                let high = rows * (grid.cover + names) + (rows - 1.0) * words.gap;
                let wide = columns * grid.cover + (columns - 1.0) * words.gap;
                assert!(high <= height, "{count} in {width}x{height}: {grid:?}");
                assert!(wide <= width, "{count} in {width}x{height}: {grid:?}");
                assert!(grid.cover >= 90.0, "{count} in {width}x{height}: {grid:?}");
            }
        }
    }

    #[test]
    fn an_estimate_is_rounded_and_marked_as_about() {
        let said = |seconds| estimate(seconds).map(|(number, unit)| format!("{number} {unit}"));
        assert_eq!(said(0), None);
        assert_eq!(said(20).as_deref(), Some("~1 estimated minute"));
        assert_eq!(said(190).as_deref(), Some("~3 estimated minutes"));
        assert_eq!(said(59 * 60).as_deref(), Some("~59 estimated minutes"));
        assert_eq!(said(3_590).as_deref(), Some("~1 estimated hour"));
        assert_eq!(
            said(1_350 * 3_600 + 60).as_deref(),
            Some("~1,350 estimated hours")
        );
    }
}
