//! Text measured the way iced lays it out: shaped in the face and size it is
//! drawn at, never estimated from a character count. `ui_font()` is the
//! user's pick of any system family (Fira Sans, proportional, by default), so
//! a count times a constant advance is wrong for nearly every string.
//!
//! Some of the callers run from `update` (`resync_slot_counts` sizes the
//! queue's chrome after every root message), so every answer is cached by its
//! inputs in a bounded LRU and shaping runs once per distinct question.

use std::{
    hash::{DefaultHasher, Hash, Hasher},
    num::NonZeroUsize,
    sync::LazyLock,
};

use iced::{
    Font, Pixels, Size,
    advanced::text::{self, Paragraph as _, Renderer as TextRenderer, Text},
    alignment,
};
use lru::LruCache;
use parking_lot::Mutex;

/// The face a text is drawn in: its size in logical pixels and its font.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct TextFace {
    pub(crate) size: f32,
    pub(crate) font: Font,
}

impl TextFace {
    pub(crate) const fn new(size: f32, font: Font) -> Self {
        Self { size, font }
    }

    /// Height of one line in this face, at the app's line height.
    fn line_height(self) -> f32 {
        f32::from(crate::theme::UI_LINE_HEIGHT.to_absolute(Pixels(self.size)))
    }
}

/// How many measured widths are kept. Labels are short and few (counts, sort
/// names, tab names, profile names and the cuts tried while fitting them).
const WIDTHS_KEPT: NonZeroUsize = match NonZeroUsize::new(1024) {
    Some(kept) => kept,
    None => NonZeroUsize::MIN,
};
/// How many clamped texts are kept: one per text and wrap width, and a window
/// resize asks at many widths.
const CLAMPS_KEPT: NonZeroUsize = match NonZeroUsize::new(64) {
    Some(kept) => kept,
    None => NonZeroUsize::MIN,
};

static WIDTHS: LazyLock<Mutex<LruCache<u64, f32>>> =
    LazyLock::new(|| Mutex::new(LruCache::new(WIDTHS_KEPT)));
static CLAMPS: LazyLock<Mutex<LruCache<u64, (String, usize)>>> =
    LazyLock::new(|| Mutex::new(LruCache::new(CLAMPS_KEPT)));

/// The cache key of one question: what is asked (`kind`), the text, the face
/// and the shape it is asked at.
fn key(kind: u8, content: &str, face: TextFace, width: f32, max_lines: usize) -> u64 {
    let mut hasher = DefaultHasher::new();
    kind.hash(&mut hasher);
    content.hash(&mut hasher);
    face.size.to_bits().hash(&mut hasher);
    face.font.hash(&mut hasher);
    width.to_bits().hash(&mut hasher);
    max_lines.hash(&mut hasher);
    hasher.finish()
}

/// Shape `content` in `face`, `width` wide (unbounded for a single line).
fn shape(
    content: &str,
    face: TextFace,
    width: f32,
    wrapping: text::Wrapping,
) -> <iced::Renderer as TextRenderer>::Paragraph {
    #[cfg(test)]
    tests::note_shaped();
    <iced::Renderer as TextRenderer>::Paragraph::with_text(Text {
        content,
        bounds: Size::new(width, f32::INFINITY),
        size: Pixels(face.size),
        line_height: crate::theme::UI_LINE_HEIGHT,
        font: face.font,
        align_x: text::Alignment::Left,
        align_y: alignment::Vertical::Top,
        // What iced's `text` widget shapes with when it is not told.
        shaping: text::Shaping::default(),
        wrapping,
        ellipsis: text::Ellipsis::None,
        hint_factor: None,
    })
}

/// Width of `content` on one line in `face`, rounded up to a whole pixel.
pub(crate) fn text_width(content: &str, face: TextFace) -> f32 {
    let key = key(0, content, face, 0.0, 0);
    if let Some(width) = WIDTHS.lock().get(&key) {
        return *width;
    }
    let width = shape(content, face, f32::INFINITY, text::Wrapping::None)
        .min_bounds()
        .width
        .ceil();
    WIDTHS.lock().put(key, width);
    width
}

/// Lines `content` takes in `face`, word-wrapped at `width` (iced's `text`
/// widget's own wrapping). An explicit line break starts a line.
fn wrapped_lines(content: &str, face: TextFace, width: f32) -> usize {
    let height = shape(content, face, width, text::Wrapping::Word)
        .min_bounds()
        .height;
    // Whole lines: the height is a multiple of the line height.
    #[expect(
        clippy::cast_possible_truncation,
        clippy::cast_sign_loss,
        reason = "a rounded, non-negative line count far below usize::MAX"
    )]
    let lines = (height / face.line_height()).round().max(1.0) as usize;
    lines
}

/// `content` cut so it takes at most `max_lines` lines in `face`, word-wrapped
/// at `width`, and the lines it takes. A cut text ends in an ellipsis and keeps
/// as much of the start as fits with it.
pub(crate) fn clamp_lines(
    content: &str,
    face: TextFace,
    width: f32,
    max_lines: usize,
) -> (String, usize) {
    let max_lines = max_lines.max(1);
    let key = key(1, content, face, width, max_lines);
    if let Some(answer) = CLAMPS.lock().get(&key) {
        return answer.clone();
    }
    let answer = clamp_uncached(content, face, width, max_lines);
    CLAMPS.lock().put(key, answer.clone());
    answer
}

fn clamp_uncached(content: &str, face: TextFace, width: f32, max_lines: usize) -> (String, usize) {
    let lines = wrapped_lines(content, face, width);
    if lines <= max_lines {
        return (content.to_owned(), lines);
    }
    // Every char boundary a cut can fall on, the whole text last.
    let ends: Vec<usize> = content
        .char_indices()
        .map(|(at, _)| at)
        .skip(1)
        .chain(std::iter::once(content.len()))
        .collect();
    let cut = |kept: usize| -> String {
        let end = kept
            .checked_sub(1)
            .and_then(|i| ends.get(i).copied())
            .unwrap_or(0);
        format!("{}…", content[..end].trim_end())
    };
    // The most characters whose cut fits. Nothing kept (the ellipsis alone)
    // always does; the whole text does not.
    let (mut fits, mut over) = (0, ends.len());
    while over - fits > 1 {
        let mid = fits + (over - fits) / 2;
        if wrapped_lines(&cut(mid), face, width) <= max_lines {
            fits = mid;
        } else {
            over = mid;
        }
    }
    let display = cut(fits);
    let lines = wrapped_lines(&display, face, width);
    (display, lines)
}

#[cfg(test)]
pub(crate) mod tests {
    use std::cell::Cell;

    use iced::{Font, font::Weight};

    use super::{TextFace, clamp_lines, text_width, wrapped_lines};

    thread_local! {
        /// Paragraphs shaped on this thread, so a test can see the cache.
        static SHAPED: Cell<usize> = const { Cell::new(0) };
    }

    pub(super) fn note_shaped() {
        load_bundled_faces();
        SHAPED.with(|shaped| shaped.set(shaped.get() + 1));
    }

    /// The Medium and Bold Fira Sans faces `main` hands iced, so a weighted
    /// measurement in a test is the app's and not a system fallback's.
    fn load_bundled_faces() {
        static LOADED: std::sync::Once = std::sync::Once::new();
        LOADED.call_once(|| {
            let Ok(mut fonts) = iced::advanced::graphics::text::font_system().write() else {
                return;
            };
            for face in [
                include_bytes!("../../assets/fonts/FiraSans-Medium.ttf").as_slice(),
                include_bytes!("../../assets/fonts/FiraSans-Bold.ttf").as_slice(),
            ] {
                fonts.load_font(std::borrow::Cow::Borrowed(face));
            }
        });
    }

    fn shaped() -> usize {
        SHAPED.with(Cell::get)
    }

    const FACE: TextFace = TextFace::new(12.0, Font::DEFAULT);

    #[test]
    fn a_proportional_face_measures_each_glyph() {
        // Same length, different glyphs: a char count can't tell these apart.
        assert!(text_width("WWWWWWWW", FACE) > text_width("iiiiiiii", FACE));
        assert!(
            text_width("59 songs", TextFace::new(14.0, Font::DEFAULT))
                > text_width("59 songs", FACE)
        );
        let bold = TextFace::new(
            12.0,
            Font {
                weight: Weight::Bold,
                ..Font::DEFAULT
            },
        );
        assert!(text_width("Playlists", bold) > text_width("Playlists", FACE));
        assert_eq!(text_width("", FACE), 0.0);
    }

    #[test]
    fn a_width_is_shaped_once() {
        let text = "a width is shaped once 4f1c";
        let before = shaped();
        let first = text_width(text, FACE);
        let after_first = shaped();
        assert_eq!(text_width(text, FACE), first);
        assert_eq!(shaped(), after_first, "the second ask hit the cache");
        assert!(after_first > before);
    }

    #[test]
    fn a_text_that_fits_is_kept_whole() {
        let (display, lines) = clamp_lines("Short note", FACE, 300.0, 5);
        assert_eq!((display.as_str(), lines), ("Short note", 1));
    }

    #[test]
    fn a_line_break_starts_a_line() {
        let (display, lines) = clamp_lines("one\ntwo\nthree", FACE, 300.0, 5);
        assert_eq!((display.as_str(), lines), ("one\ntwo\nthree", 3));
    }

    #[test]
    fn wide_glyphs_take_more_lines_than_narrow_ones() {
        // 60 letters each: a char-count estimate gives both the same lines.
        let narrow = "ill ".repeat(20);
        let wide = "WMW ".repeat(20);
        assert!(wrapped_lines(&wide, FACE, 200.0) > wrapped_lines(&narrow, FACE, 200.0));
    }

    #[test]
    fn a_long_text_is_cut_to_the_lines_with_an_ellipsis() {
        let comment = "word ".repeat(120);
        let (display, lines) = clamp_lines(&comment, FACE, 200.0, 5);
        assert!(display.ends_with('…'));
        assert!(comment.starts_with(display.trim_end_matches('…')));
        assert_eq!(lines, 5);
        assert_eq!(wrapped_lines(&display, FACE, 200.0), 5);
        // As much as fits: the next longer cut spills onto a sixth line.
        let kept = display.trim_end_matches('…').chars().count();
        let next = (kept + 1..)
            .map(|n| {
                let start: String = comment.chars().take(n).collect();
                format!("{}…", start.trim_end())
            })
            .find(|cut| *cut != display)
            .unwrap_or_default();
        assert!(wrapped_lines(&next, FACE, 200.0) > 5);
    }

    #[test]
    fn a_cut_never_splits_a_character() {
        let comment = "øø ".repeat(100);
        let (display, lines) = clamp_lines(&comment, FACE, 60.0, 2);
        assert!(display.ends_with('…'));
        assert!(lines <= 2);
        assert!(comment.starts_with(display.trim_end_matches('…')));
    }
}
