//! The picture of Your Year: always the same size, whatever the window's, so
//! it is drawn off screen, by the software renderer.
//!
//! That renderer draws a picture's corners square and scales it roughly, so
//! every cover is cut to its size and its corners first ([`cut`]).

use std::{collections::HashMap, io::Cursor};

use iced::{
    Alignment, Color, Element, Length, Rectangle, Size, Widget as _,
    advanced::{Layout, Renderer as _, layout::Limits, renderer, renderer::Headless, widget::Tree},
    font::Weight,
    widget::{column, container, image, row, space},
};
use nokkvi_data::{types::stats::Totals, utils::noun::Noun};

use super::parts::{self, MonthsGrid, MonthsText};
use crate::{
    state::{RecapCover, RecapCovers, RecapData},
    theme,
    widgets::{app_logo::app_logo, count_with_commas, day_squares::day_squares},
};

/// The picture as it is laid out.
pub(crate) const PAGE: Size = Size::new(1080.0, 1350.0);
/// How many of its pixels each of those is.
const SCALE: u32 = 2;
pub(super) const PIXELS: Size<u32> =
    Size::new(PAGE.width as u32 * SCALE, PAGE.height as u32 * SCALE);

const MARGIN: f32 = 56.0;
const WIDTH: f32 = PAGE.width - 2.0 * MARGIN;
/// The most the months' albums take of the page's height.
const MONTHS_HEIGHT: f32 = 410.0;
const MONTHS_TEXT: MonthsText = MonthsText {
    size: 13.0,
    gap: 12.0,
};

fn months_grid(data: &RecapData) -> MonthsGrid {
    MonthsGrid::fit(data.months.len(), WIDTH, MONTHS_HEIGHT, MONTHS_TEXT)
}

/// The picture, [`PAGE`] large. Its parts stand apart by what is left of the
/// page, so it is full with two months as with twelve. One of its lengths is
/// drawn as `pixels` of the screen's.
pub(super) fn page<'a, M: 'a>(
    data: &'a RecapData,
    covers: &'a RecapCovers,
    pixels: f32,
) -> Element<'a, M> {
    let recap = &data.recap;
    let totals = &recap.stats.totals;
    let dim = |words: String| parts::line(words, 16.0, Weight::Normal, theme::fg2());

    let title = row![
        parts::heading("A year in music", 16.0),
        space().width(Length::Fill),
        data.note.clone().map(dim),
    ];
    let numbers = column![
        parts::line(
            crate::widgets::format_count_with_commas(totals.plays),
            46.0,
            Weight::Bold,
            theme::fg0()
        ),
        dim(under_the_plays(totals)),
    ]
    .align_x(Alignment::End);
    let top = column![
        title,
        space().height(10),
        row![
            parts::year(recap.year, 168.0),
            space().width(Length::Fill),
            container(numbers).padding(iced::Padding::ZERO.bottom(18)),
        ]
        .align_y(Alignment::End),
    ];

    let months = (!data.months.is_empty())
        .then(|| parts::months(&data.months, covers, months_grid(data), MONTHS_TEXT, pixels));
    let lists = row![
        parts::short_list("Artists", data.artists(), 16.0, 28.0),
        space().width(48),
        parts::short_list("Songs", data.songs(), 16.0, 28.0),
    ];

    let mut last = vec![count_with_commas(totals.artists as usize, Noun::ARTIST)];
    if totals.new_artists > 0 {
        let new = crate::widgets::format_count_with_commas(totals.new_artists);
        last.push(format!("{new} of them new"));
    }
    if totals.longest_run > 1 {
        last.push(format!("{} days in a row", totals.longest_run));
    }
    let foot = row![
        app_logo(28.0),
        space().width(14),
        dim(last.join(" • ")),
        space().width(Length::Fill),
        dim("nokkvi".to_owned()),
    ]
    .align_y(Alignment::Center);

    let gap = || space().height(Length::Fill);
    container(column![
        top,
        gap(),
        months,
        (!data.months.is_empty()).then(gap),
        day_squares(&data.squares, 13.0),
        gap(),
        lists,
        gap(),
        foot,
    ])
    .padding(MARGIN)
    .width(PAGE.width)
    .height(PAGE.height)
    .style(theme::container_bg0_hard)
    .boxed()
}

/// What stands under the number of plays: "plays, ~1,350 estimated hours".
fn under_the_plays(totals: &Totals) -> String {
    let plays = Noun::PLAY.word(totals.plays);
    parts::estimate(totals.seconds).map_or_else(
        || plays.to_owned(),
        |(n, unit)| format!("{plays}, {n} {unit}"),
    )
}

/// The picture as a PNG. Takes a while: it is not for the UI thread.
pub(crate) fn png(data: &RecapData, covers: &RecapCovers) -> Result<Vec<u8>, String> {
    use iced::advanced::Widget as _;

    let covers = RecapCovers {
        large: cut_covers(data, &covers.large),
        small: HashMap::new(),
    };
    // It answers at once: only a renderer on the graphics card has to wait.
    let mut renderer = futures::executor::block_on(<iced::Renderer as Headless>::new(
        renderer::Settings {
            font: theme::ui_font(),
            line_height: theme::UI_LINE_HEIGHT,
            ..renderer::Settings::default()
        },
        Some("tiny-skia"),
    ))
    .ok_or("there is no software renderer")?;

    let mut page = page::<()>(data, &covers, SCALE as f32);
    let mut tree = Tree::empty();
    tree.diff(&mut page);
    page.layout(&mut tree, &renderer, &Limits::new(Size::ZERO, PAGE));
    renderer.reset(Rectangle::with_size(PAGE));
    page.draw(
        &tree,
        &mut renderer,
        &theme::iced_theme(),
        &renderer::Style {
            text_color: theme::fg0(),
        },
        Layout::new(tree.size),
        iced::mouse::Cursor::Unavailable,
        &Rectangle::with_size(PAGE),
    );
    let size = PIXELS;
    let pixels = renderer.screenshot(size, SCALE as f32, Color::BLACK);

    let pixels = ::image::RgbaImage::from_raw(size.width, size.height, pixels)
        .ok_or("the picture came out in another size")?;
    let mut png = Vec::new();
    ::image::DynamicImage::ImageRgba8(pixels)
        .into_rgb8()
        .write_to(&mut Cursor::new(&mut png), ::image::ImageFormat::Png)
        .map_err(|e| e.to_string())?;
    Ok(png)
}

/// The months' covers at the size they are drawn, their corners as the
/// theme's.
fn cut_covers(
    data: &RecapData,
    covers: &HashMap<String, RecapCover>,
) -> HashMap<String, RecapCover> {
    let side = months_grid(data).cover as u32 * SCALE;
    let radius = theme::ui_radius_md().top_left * SCALE as f32;
    let shown: std::collections::HashSet<&str> = (data.months.iter())
        .filter_map(|month| month.album.as_ref()?.id.as_deref())
        .collect();
    std::thread::scope(|scope| {
        let cut: Vec<_> = (covers.iter())
            .filter(|(id, _)| shown.contains(id.as_str()))
            .map(|(id, cover)| {
                scope.spawn(move || {
                    let cut = cut(&cover.whole, side, radius)?;
                    Some((id.clone(), RecapCover::alone(cut)))
                })
            })
            .collect();
        cut.into_iter()
            .filter_map(|cover| cover.join().ok().flatten())
            .collect()
    })
}

/// `cover` as a square of `side` pixels with its corners cut off. `None` for
/// one that can't be read.
fn cut(cover: &image::Handle, side: u32, radius: f32) -> Option<image::Handle> {
    let picture = match cover {
        image::Handle::Bytes(_, bytes) => ::image::load_from_memory(bytes)
            .inspect_err(|e| tracing::warn!("A cover of the recap can't be read: {e}"))
            .ok()?,
        image::Handle::Path(..) | image::Handle::Rgba { .. } => return None,
    };
    let mut square = picture
        .resize_to_fill(side, side, ::image::imageops::FilterType::Triangle)
        .into_rgba8();
    for (x, y, pixel) in square.enumerate_pixels_mut() {
        pixel.0[3] = (f32::from(pixel.0[3]) * inside(x, y, side, radius)).round() as u8;
    }
    Some(image::Handle::from_rgba(side, side, square.into_raw()))
}

/// How much of the pixel at `x`, `y` lies inside a square of `side` with
/// round corners.
fn inside(x: u32, y: u32, side: u32, radius: f32) -> f32 {
    let past = |at: u32| {
        let at = at as f32 + 0.5;
        (radius - at).max(at - (side as f32 - radius)).max(0.0)
    };
    let (x, y) = (past(x), past(y));
    if x == 0.0 || y == 0.0 {
        // Beside no corner: a radius of nothing cuts nothing.
        return 1.0;
    }
    (radius - x.hypot(y) + 0.5).clamp(0.0, 1.0)
}

#[cfg(test)]
mod tests {
    use nokkvi_data::types::{player_settings::RoundedMode, stats::sample};

    use super::*;

    /// A cover of one colour, as the server sends it.
    fn cover_of(colour: [u8; 3]) -> image::Handle {
        let mut bytes = Vec::new();
        ::image::RgbImage::from_pixel(40, 40, ::image::Rgb(colour))
            .write_to(&mut Cursor::new(&mut bytes), ::image::ImageFormat::Png)
            .expect("a picture");
        image::Handle::from_bytes(bytes)
    }

    fn rgb(colour: Color) -> [u8; 3] {
        let [r, g, b, _] = colour.into_rgba8();
        [r, g, b]
    }

    /// A theme with square corners cuts nothing, and dims nothing.
    #[test]
    fn a_cover_keeps_its_colours_whatever_the_corners() {
        for (radius, corner) in [(0.0, 255), (12.0, 0)] {
            let cut = cut(&cover_of([200, 30, 40]), 60, radius).expect("a cover");
            let image::Handle::Rgba { pixels, .. } = cut else {
                panic!("pixels");
            };
            let at = |x: usize, y: usize| &pixels[(y * 60 + x) * 4..][..4];
            assert_eq!(at(30, 30), [200, 30, 40, 255], "radius {radius}");
            assert_eq!(at(30, 0), [200, 30, 40, 255], "radius {radius}");
            assert_eq!(at(0, 0)[3], corner, "radius {radius}");
        }
    }

    /// ListenBrainz has no length for some years.
    #[test]
    fn the_hours_are_left_out_where_there_are_none() {
        let mut totals = Totals {
            plays: 31,
            seconds: 7_200,
            ..Totals::default()
        };
        assert_eq!(under_the_plays(&totals), "plays, ~2 estimated hours");
        totals.seconds = 0;
        assert_eq!(under_the_plays(&totals), "plays");
    }

    /// The picture as saved: its size, its ground, the covers with the
    /// theme's corners, and the empty square of a month without one.
    #[test]
    fn the_picture_is_drawn_whole_in_the_themes_look() {
        const RED: [u8; 3] = [200, 30, 40];
        const BLUE: [u8; 3] = [20, 60, 190];
        theme::set_rounded_mode(RoundedMode::On);
        let mut recap = sample::recap();
        for (at, month) in recap.months.iter_mut().enumerate() {
            if let Some(album) = month {
                album.id = Some(format!("album {at}"));
            }
        }
        let data = RecapData::new(recap, sample::TODAY, |_| None);
        assert_eq!(data.months.len(), 12, "precondition");
        let covers = RecapCovers {
            // The third has none.
            large: [("album 0", RED), ("album 1", BLUE)]
                .map(|(id, colour)| (id.to_owned(), RecapCover::alone(cover_of(colour))))
                .into(),
            small: HashMap::new(),
        };

        let png = png(&data, &covers).expect("a picture");
        let picture = ::image::load_from_memory(&png).expect("a PNG").into_rgb8();
        assert_eq!(picture.dimensions(), (2160, 2700));
        let ground = rgb(theme::bg0_hard());
        for corner in [(0, 0), (2159, 0), (0, 2699), (2159, 2699)] {
            assert_eq!(picture.get_pixel(corner.0, corner.1).0, ground);
        }

        let margin = MARGIN as u32 * SCALE;
        let side = months_grid(&data).cover as u32 * SCALE;
        // The first cover: down its middle, where nothing above it is red.
        let top = (0..2700)
            .find(|y| picture.get_pixel(margin + side / 2, *y).0 == RED)
            .expect("the first month's cover");
        assert_eq!(picture.get_pixel(margin, top).0, ground, "a round corner");
        assert_eq!(picture.get_pixel(margin + side - 1, top + side / 2).0, RED);
        let row: Vec<[u8; 3]> = (margin..2160 - margin)
            .map(|x| picture.get_pixel(x, top + side / 2).0)
            .collect();
        let long = |colour| row.iter().filter(|pixel| **pixel == colour).count() as u32;
        // The spread row can put a cover between two pixels.
        assert!((side - 2..=side).contains(&long(RED)), "{}", long(RED));
        assert!((side - 2..=side).contains(&long(BLUE)), "{}", long(BLUE));
        // Six in a row, four of them without a cover here.
        assert!(long(rgb(theme::bg2())) >= 4 * (side - 2));
    }
}
