//! The Now Playing card's two pictures of the playing cover, made off the UI
//! thread (`update/cover_card.rs` asks for them, `cover_card/` draws them):
//! the small sharp cover every Card Surface shows ([`tile`]), and Frosted's
//! ground ([`ground`]).
//!
//! The ground is the WHOLE cover squeezed to the card's shape, blurred and
//! then dimmed only as far as the card's small text needs. Squeezing puts
//! every colour of the cover in the card, and multiplying keeps the
//! contrast between them: a crop of a blurred cover pressed into a band of
//! lightness came out as one flat colour on most covers.

use iced::{Color, widget::image::Handle};
use image::{DynamicImage, Rgb, RgbImage, imageops::FilterType};

use crate::theme;

/// The shape of the card the pictures are for. Every card of one shape draws
/// them stretched to its own size (a compact card is a little squarer, which
/// a blur does not show), so one pair serves a cover at every window size.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CardShape {
    /// The rows with the small cover at their right.
    Wide,
    /// The same in three columns: a card 1140 px wide or more, as low as a
    /// docked one.
    Strip,
    /// A card half as low, a low window's, with a small cover to match.
    Low,
    /// ... and that one in three columns.
    LowStrip,
    /// The same on a card in a pane about as tall as it is wide
    /// ([`CardShape::beside_in`]).
    Square,
    /// A stacked pane's, with the cover above the rows, much larger.
    Tall,
}

impl CardShape {
    /// The ground's picture: half the full card's 616 x 172, which is plenty
    /// for a blur, and half of a stacked pane's. The wide one drawn in a
    /// stacked pane came out as vertical streaks, and so it did on a card
    /// about as tall as wide: a square one there.
    const fn ground_size(self) -> (u32, u32) {
        match self {
            Self::Wide => (308, 86),
            // As long as that card in a 1280 px window (1274 x 132), where the
            // blur comes out as wide as it is high. A longer picture kept the
            // cover's edges as blocks, `Wide`'s own drew them as streaks.
            Self::Strip => (424, 44),
            // 72 px high: as wide a picture as the taller card's, about half
            // as high, or the blur came out as flat streaks.
            Self::Low => (308, 36),
            Self::LowStrip => (424, 24),
            Self::Square => (240, 240),
            Self::Tall => (172, 308),
        }
    }

    /// The shape of a card of `size` in a pane, with its cover beside the
    /// rows: the card inside the pane's margin, which the ground is squeezed
    /// to, never the pane's body. The wide ground, or the square one for a
    /// card nearer square than that ground (half way between the two on a
    /// log scale, about 1.9:1), so the blur is stretched about as much each
    /// way.
    pub(crate) fn beside_in(size: iced::Size) -> Self {
        let (width, height) = Self::Wide.ground_size();
        let between = (width as f32 / height as f32).sqrt();
        if size.width < between * size.height {
            Self::Square
        } else {
            Self::Wide
        }
    }

    /// The small cover's picture: twice its drawn side on the full card (iced
    /// keeps no mipmaps, so the full-size cover drawn this small shimmers).
    /// Above the rows it is drawn as large as its pane, so it takes the most
    /// that still uploads in the frame that draws it (2 MiB of RGBA).
    const fn tile_side(self) -> u32 {
        match self {
            Self::Wide | Self::Strip | Self::Square => 280,
            // 60 px of the card.
            Self::Low | Self::LowStrip => 140,
            Self::Tall => 720,
        }
    }
}

/// The blur, in the ground picture's pixels: about 15 px of the card.
const BLUR_SIGMA: f32 = 7.5;
/// The blur averages a cover's colours together, which greys them.
const SATURATION: f32 = 1.35;

/// How much of the theme's light text colour the card's small text takes on
/// the frost (subtitle, times, icons); the title takes all of it.
const LIGHT_INK_SMALL: f32 = 0.82;
/// The contrast the small text is held to over the ground, all but
/// [`WORST_SHARE`] of it: WCAG AA for small text, with a hair to spare. The
/// few pixels past it (a bright spot) can be nearer 3.5:1.
pub(crate) const SMALL_TEXT_CONTRAST: f32 = 4.6;
/// The share of the ground that may miss [`SMALL_TEXT_CONTRAST`].
const WORST_SHARE: f32 = 0.02;
/// The least of itself the ground keeps under light text...
const LEAST_KEPT_DIMMED: f32 = 0.10;
/// ... and under dark text, where less would end as a blank white card.
const LEAST_KEPT_RAISED: f32 = 0.25;

/// The two pictures of one cover.
#[derive(Debug, Clone)]
pub struct CardPictures {
    /// The frosted cover, the card's ground on Frosted.
    pub ground: Handle,
    /// The sharp cover, small, on every surface.
    pub tile: Handle,
}

/// Whether text in `ink` is light, which is what decides the way the ground
/// moves (darker under light text, lighter under dark). Read from the colour
/// and never from the light / dark mode: six themes' light palettes keep a
/// near-white text colour.
pub(crate) fn ink_is_light(ink: Color) -> bool {
    theme::legible_text_on(ink) == Color::BLACK
}

/// The card's small text and icons on the frost, for the theme's text colour
/// `ink`: a step back from the title under light text; dark text keeps all
/// of itself, or the ground would have to go nearly white.
pub(crate) fn small_ink(ink: Color) -> Color {
    if ink_is_light(ink) {
        Color {
            a: LIGHT_INK_SMALL,
            ..ink
        }
    } else {
        ink
    }
}

/// The frosted ground of `cover` for a card of `shape` with text in `ink`,
/// dimmed (or raised) toward `toward`.
pub(crate) fn ground(cover: &DynamicImage, shape: CardShape, ink: Color, toward: Color) -> Handle {
    let mut frost = blurred(cover, shape, ink);
    let kept = kept_share(&frost, ink, toward);
    let light = ink_is_light(ink);
    for pixel in frost.pixels_mut() {
        *pixel = to_rgb8(moved(from_rgb8(*pixel), light, toward, kept));
    }
    let (width, height) = frost.dimensions();
    let rgba = DynamicImage::ImageRgb8(frost).into_rgba8();
    Handle::from_rgba(width, height, rgba.into_raw())
}

/// The sharp cover for a card of `shape`: its centred square (as the rows'
/// thumbnails are cut), scaled down to [`CardShape::tile_side`]. A cover
/// smaller than that (the 80 px thumbnail) keeps its own size.
pub(crate) fn tile(cover: &DynamicImage, shape: CardShape) -> Handle {
    let most = shape.tile_side();
    let side = cover.width().min(cover.height());
    let square = if cover.width() == cover.height() {
        None
    } else {
        Some(cover.crop_imm(
            (cover.width() - side) / 2,
            (cover.height() - side) / 2,
            side,
            side,
        ))
    };
    let square = square.as_ref().unwrap_or(cover);
    let tile = if side > most {
        square
            .resize_exact(most, most, FilterType::Lanczos3)
            .into_rgba8()
    } else {
        square.to_rgba8()
    };
    Handle::from_rgba(tile.width(), tile.height(), tile.into_raw())
}

/// `cover` squeezed to the card's `shape`, blurred and resaturated. Where it
/// is see-through (a station's logo) it lies on black under light text, on
/// white under dark.
fn blurred(cover: &DynamicImage, shape: CardShape, ink: Color) -> RgbImage {
    let (width, height) = shape.ground_size();
    let small = cover.resize_exact(width, height, FilterType::Triangle);
    let mut flat = if small.color().has_alpha() {
        let behind = if ink_is_light(ink) { 0.0 } else { 255.0 };
        let rgba = small.into_rgba8();
        RgbImage::from_fn(width, height, |x, y| {
            let [r, g, b, a] = rgba.get_pixel(x, y).0;
            let a = f32::from(a) / 255.0;
            Rgb([r, g, b].map(|c| (f32::from(c) * a + behind * (1.0 - a)).round() as u8))
        })
    } else {
        small.into_rgb8()
    };
    flat = image::imageops::blur(&flat, BLUR_SIGMA);
    for pixel in flat.pixels_mut() {
        let [r, g, b] = pixel.0.map(f32::from);
        let grey = 0.299 * r + 0.587 * g + 0.114 * b;
        pixel.0 = [r, g, b].map(|c| (grey + SATURATION * (c - grey)).clamp(0.0, 255.0) as u8);
    }
    flat
}

fn from_rgb8(Rgb([r, g, b]): Rgb<u8>) -> Color {
    Color::from_rgb8(r, g, b)
}

fn to_rgb8(color: Color) -> Rgb<u8> {
    Rgb([color.r, color.g, color.b].map(|c| (c * 255.0).round().clamp(0.0, 255.0) as u8))
}

/// `ground` with `kept` of itself and the rest given to `toward`: under light
/// text (`light`, [`ink_is_light`]) a multiply, so black stays black and
/// white goes to `toward`; under dark text a screen, its mirror.
fn moved(ground: Color, light: bool, toward: Color, kept: f32) -> Color {
    let channel = |g: f32, t: f32| {
        if light {
            g * (kept + (1.0 - kept) * t)
        } else {
            1.0 - (1.0 - g) * (kept + (1.0 - kept) * (1.0 - t))
        }
    };
    Color::from_rgb(
        channel(ground.r, toward.r),
        channel(ground.g, toward.g),
        channel(ground.b, toward.b),
    )
}

/// How much of itself the ground keeps: the most at which the small text
/// still reads at [`SMALL_TEXT_CONTRAST`] on all but [`WORST_SHARE`] of it.
fn kept_share(frost: &RgbImage, ink: Color, toward: Color) -> f32 {
    // Read once: they hold for every pixel of the picture.
    let light = ink_is_light(ink);
    let small = small_ink(ink);
    // One pixel in four is enough of a blur.
    let sample: Vec<Color> = frost
        .enumerate_pixels()
        .filter(|(x, y, _)| x % 2 == 0 && y % 2 == 0)
        .map(|(_, _, pixel)| from_rgb8(*pixel))
        .collect();
    let reads = |kept: f32| {
        let mut contrast: Vec<f32> = sample
            .iter()
            .map(|pixel| small_text_contrast(moved(*pixel, light, toward, kept), small))
            .collect();
        let worst = (contrast.len() as f32 * WORST_SHARE) as usize;
        let (_, worst, _) = contrast.select_nth_unstable_by(worst, f32::total_cmp);
        *worst >= SMALL_TEXT_CONTRAST
    };
    if reads(1.0) {
        return 1.0;
    }
    let (mut kept, mut lost) = if light {
        (LEAST_KEPT_DIMMED, 1.0)
    } else {
        (LEAST_KEPT_RAISED, 1.0)
    };
    // Halving the gap seven times lands within 1 % of the answer.
    for _ in 0..7 {
        let middle = f32::midpoint(kept, lost);
        if reads(middle) {
            kept = middle;
        } else {
            lost = middle;
        }
    }
    kept
}

/// The contrast of the card's small text, in `small` ([`small_ink`]), drawn
/// on `ground`.
pub(crate) fn small_text_contrast(ground: Color, small: Color) -> f32 {
    let drawn = |ink: f32, ground: f32| ink * small.a + ground * (1.0 - small.a);
    theme::contrast_ratio(
        Color::from_rgb(
            drawn(small.r, ground.r),
            drawn(small.g, ground.g),
            drawn(small.b, ground.b),
        ),
        ground,
    )
}

/// The grey nearest the text's own lightness that the small text, in `small`,
/// still reads on at [`SMALL_TEXT_CONTRAST`]: as bright (or, under dark text,
/// as dark) as a frosted ground is left.
pub(crate) fn brightest_ground(small: Color) -> Color {
    let light = ink_is_light(small);
    let grey = |level: u8| {
        let level = if light { level } else { u8::MAX - level };
        Color::from_rgb8(level, level, level)
    };
    let last = (0..=u8::MAX)
        .take_while(|level| small_text_contrast(grey(*level), small) >= SMALL_TEXT_CONTRAST)
        .last()
        .unwrap_or(0);
    grey(last)
}

#[cfg(test)]
mod tests {
    use super::*;

    const LIGHT: Color = Color::from_rgb(0.92, 0.94, 0.93);
    const DARK: Color = Color::from_rgb(0.12, 0.13, 0.14);
    const SHAPES: [CardShape; 6] = [
        CardShape::Wide,
        CardShape::Strip,
        CardShape::Low,
        CardShape::LowStrip,
        CardShape::Square,
        CardShape::Tall,
    ];

    fn pixels(handle: &Handle) -> (u32, u32, Vec<Color>) {
        let Handle::Rgba {
            width,
            height,
            pixels,
            ..
        } = handle
        else {
            panic!("an RGBA picture uploads in the frame that draws it: {handle:?}");
        };
        let colors = pixels
            .as_chunks::<4>()
            .0
            .iter()
            .map(|[r, g, b, _]| Color::from_rgb8(*r, *g, *b))
            .collect();
        (*width, *height, colors)
    }

    /// A cover whose left half is `left` and right half `right`.
    fn halves(left: [u8; 3], right: [u8; 3]) -> DynamicImage {
        DynamicImage::ImageRgb8(RgbImage::from_fn(400, 400, |x, _| {
            Rgb(if x < 200 { left } else { right })
        }))
    }

    /// The share of `ground` the small text misses its contrast on.
    fn missed(ground: &Handle, ink: Color) -> f32 {
        let (_, _, pixels) = pixels(ground);
        let missed = pixels
            .iter()
            .filter(|p| small_text_contrast(**p, small_ink(ink)) < 4.5)
            .count();
        missed as f32 / pixels.len() as f32
    }

    /// The whole cover is in the card: both halves' colours, side by side,
    /// not the crop that would lie under it.
    #[test]
    fn the_ground_is_the_whole_cover_squeezed_to_the_card() {
        let cover = halves([150, 20, 20], [20, 40, 120]);
        for shape in SHAPES {
            let frost = ground(&cover, shape, LIGHT, Color::BLACK);
            let (width, height, pixels) = pixels(&frost);
            assert_eq!((width, height), shape.ground_size());
            let row = (height / 2 * width) as usize;
            let (left, right) = (pixels[row + 10], pixels[row + width as usize - 10]);
            assert!(left.r > 2.0 * left.b, "{left:?}");
            assert!(right.b > 2.0 * right.r, "{right:?}");
        }
    }

    /// The text reads on the worst covers for it: a white one under light
    /// text, a black one under dark.
    #[test]
    fn the_small_text_reads_whatever_the_cover() {
        for cover in [
            halves([255; 3], [255; 3]),
            halves([255; 3], [0; 3]),
            halves([0; 3], [0; 3]),
            halves([250, 240, 60], [40, 200, 220]),
        ] {
            for (ink, toward) in [(LIGHT, Color::BLACK), (DARK, Color::WHITE)] {
                for shape in SHAPES {
                    let share = missed(&ground(&cover, shape, ink, toward), ink);
                    assert!(share <= 0.03, "{share} of the ground under {ink:?}");
                }
            }
        }
    }

    /// A cover dark enough already is left alone, and dimming keeps its
    /// contrast: black stays black, whatever it dims toward.
    #[test]
    fn it_dims_only_as_far_as_the_text_needs() {
        let dark = blurred(&halves([30, 10, 60], [0; 3]), CardShape::Wide, LIGHT);
        assert_eq!(kept_share(&dark, LIGHT, Color::BLACK), 1.0);
        let white = blurred(&halves([255; 3], [0; 3]), CardShape::Wide, LIGHT);
        let kept = kept_share(&white, LIGHT, Color::BLACK);
        assert!((0.2..0.6).contains(&kept), "{kept}");
        let navy = Color::from_rgb8(16, 24, 70);
        assert_eq!(moved(Color::BLACK, true, navy, 0.3), Color::BLACK);
        assert_eq!(moved(Color::WHITE, true, navy, 0.0), navy);
    }

    /// Under dark text the raise stops short of a blank card.
    #[test]
    fn a_raised_ground_keeps_some_of_the_cover() {
        // A grey no ground can give 4.6:1 to.
        let grey = Color::from_rgb(0.42, 0.42, 0.42);
        assert!(!ink_is_light(grey));
        let cover = blurred(&halves([0; 3], [0; 3]), CardShape::Wide, grey);
        let kept = kept_share(&cover, grey, Color::WHITE);
        assert!((kept - LEAST_KEPT_RAISED).abs() < 0.01, "{kept}");
    }

    /// The way the ground moves follows the text's own lightness.
    #[test]
    fn a_near_white_text_darkens_the_ground_in_any_mode() {
        assert!(ink_is_light(LIGHT));
        assert!(!ink_is_light(DARK));
        assert_eq!(small_ink(LIGHT).a, LIGHT_INK_SMALL);
        assert_eq!(small_ink(DARK), DARK, "dark text keeps all of itself");
    }

    /// A wide cover is cut to its middle, a big one scaled down, and a
    /// thumbnail left at its own size.
    #[test]
    fn the_small_cover_is_the_covers_middle_square() {
        let wide = DynamicImage::ImageRgb8(RgbImage::from_fn(900, 600, |x, _| {
            Rgb(if (150..750).contains(&x) {
                [0, 200, 0]
            } else {
                [200, 0, 0]
            })
        }));
        let (width, height, square) = pixels(&tile(&wide, CardShape::Wide));
        assert_eq!((width, height), (280, 280));
        assert!(square.iter().all(|p| p.r < 0.1), "no edge of the cover");
        // A tall card draws it several times larger: all the cover has.
        assert_eq!(pixels(&tile(&wide, CardShape::Tall)).0, 600);
        let mini = DynamicImage::ImageRgb8(RgbImage::new(80, 80));
        assert_eq!(pixels(&tile(&mini, CardShape::Wide)).0, 80);
        // At its largest it is still under the 2 MiB iced uploads in the
        // frame that draws it; past that a swap would blank for a frame.
        for shape in SHAPES {
            assert!(shape.tile_side().pow(2) * 4 < 2 * 1024 * 1024, "{shape:?}");
        }
    }

    /// A see-through logo lies on black under light text, on white under
    /// dark: its hidden pixels' own colour never shows.
    #[test]
    fn a_see_through_cover_lies_on_the_texts_opposite() {
        let clear = DynamicImage::ImageRgba8(image::RgbaImage::from_pixel(
            90,
            90,
            image::Rgba([255, 0, 0, 0]),
        ));
        assert!(
            blurred(&clear, CardShape::Wide, LIGHT)
                .pixels()
                .all(|p| p.0 == [0; 3])
        );
        assert!(
            blurred(&clear, CardShape::Wide, DARK)
                .pixels()
                .all(|p| p.0 == [255; 3])
        );
    }
}
