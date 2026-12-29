//! Theater Mode's split: when a song's lyrics move the cover to the left and
//! take the right side themselves, and where the two go (ui-theater.md "The
//! split"). Drawn by `Nokkvi::theater_stage` (`app_view.rs`).

use std::time::{Duration, Instant};

use iced::{Color, Point, Rectangle, Size};
use nokkvi_data::types::player_settings::{LyricsMode, TheaterLyrics};

use crate::{
    Nokkvi,
    state::{LightSource, SplitHold},
    theme::{self, AccentSeed, CoverPalette},
    widgets::{lyrics_viewport::SheetInk, theater_light::LightColors},
};

/// How long an open split waits for the next song's lookup. A lookup can take
/// twice as long (`data/src/services/lyrics_source.rs`); past this the cover
/// has the window back, and moves again if the words do come.
pub(crate) const LOOKUP_HOLD: Duration = Duration::from_secs(6);
/// How long it waits through a stopped player.
pub(crate) const STOPPED_HOLD: Duration = Duration::from_millis(1500);

/// The cover's side, as a share of the window's height and at most of its
/// width.
const COVER_OF_HEIGHT: f32 = 0.76;
const COVER_OF_WIDTH: f32 = 0.46;
/// The least cover side. A smaller one has no room for the Now Playing card,
/// and the words beside it none for a line.
const COVER_MIN: f32 = 480.0;
/// The least width of a split window, and the least share of its height: the
/// cover shrinks away in a squarer one, and the lines wrap in a narrower one.
const LEAST_WIDTH: f32 = 1100.0;
const LEAST_ASPECT: f32 = 1.4;
/// The window's left margin and right margin, as shares of its width.
const LEFT: f32 = 0.05;
const RIGHT: f32 = 0.035;
/// Between the cover and the words, as a share of the cover's side.
const GAP: f32 = 0.08;
/// The widest the words' column gets, as a share of the cover's side: on a
/// very wide window the pair stays together in the middle.
const WORDS_MAX: f32 = 1.2;

/// The light's clock starts anywhere in this many seconds: far enough round
/// for a new picture, near enough for `f32` to keep the drift smooth.
const LIGHT_ROUND: u64 = 7200;

/// Where the cover and the words go in a split window.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct SplitPlaces {
    pub cover: Rectangle,
    pub words: Rectangle,
}

/// [`SplitPlaces`] of a `window` this large; `None` where it is too small or
/// too tall for the two side by side.
pub(crate) fn split_places(window: Size) -> Option<SplitPlaces> {
    let side = (window.height * COVER_OF_HEIGHT)
        .min(window.width * COVER_OF_WIDTH)
        .floor();
    if side < COVER_MIN || window.width < (window.height * LEAST_ASPECT).max(LEAST_WIDTH) {
        return None;
    }
    let (left, right, gap) = (window.width * LEFT, window.width * RIGHT, side * GAP);
    let room = window.width - left - side - gap - right;
    let words = room.min(side * WORDS_MAX);
    let left = (left + (room - words) / 2.0).round();
    Some(SplitPlaces {
        cover: Rectangle::new(
            Point::new(left, ((window.height - side) / 2.0).round()),
            Size::new(side, side),
        ),
        words: Rectangle::new(
            Point::new((left + side + gap).round(), 0.0),
            Size::new(words.floor(), window.height),
        ),
    })
}

/// `t` of the way from `a` to `b`.
pub(crate) fn between(a: Rectangle, b: Rectangle, t: f32) -> Rectangle {
    let mix = |a: f32, b: f32| a + (b - a) * t;
    Rectangle {
        x: mix(a.x, b.x),
        y: mix(a.y, b.y),
        width: mix(a.width, b.width),
        height: mix(a.height, b.height),
    }
}

/// What is known of the playing song's lyrics.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum SheetState {
    /// The lookup has not answered.
    Looking,
    /// It found none.
    Missing,
    /// There are words.
    Words,
}

/// The light's colors for `palette`, on a light theme (`day`) or a dark one.
/// `ink` stands in for a cover not read yet.
///
/// The two most prominent colors carry the ground and the fields, darkened
/// (on a light theme paled) to shades the words read on, whatever the cover's
/// own lightness. The threads run from the livelier of the two into the other
/// on a dark theme, and are all but white on a light one, where a darker line reads as a crack.
pub(crate) fn light_colors(palette: Option<&CoverPalette>, ink: Color, day: bool) -> LightColors {
    let ink = AccentSeed::from_color(ink);
    let seeds = palette.map_or(&[][..], CoverPalette::colors);
    let first = seeds.first().copied().unwrap_or(ink);
    let second = seeds.get(1).copied().unwrap_or(first);
    if day {
        let pale = |seed: AccentSeed, l, most: f32| seed.shade(l, seed.chroma.min(most));
        let white = |seed: AccentSeed| {
            let line = pale(seed, 0.985, 0.012);
            let up = |v: f32| v * 0.6 + 0.4;
            Color::from_rgb(up(line.r), up(line.g), up(line.b))
        };
        return LightColors {
            ground: pale(first, 0.90, 0.030),
            field_a: pale(first, 0.82, 0.065),
            field_b: pale(second, 0.84, 0.065),
            thread: white(second),
            thread_b: white(first),
        };
    }
    // A muted cover still reads as its color once it is this dark.
    let deep = |seed: AccentSeed, l, most: f32| {
        AccentSeed {
            hue: clear_of_olive(seed.hue),
            ..seed
        }
        .shade(l, (seed.chroma * 1.5).min(most))
    };
    let lit = |seed: AccentSeed| seed.shade(0.80, (seed.chroma * 1.2).min(0.125));
    let (lively, calm) = if second.chroma > first.chroma {
        (second, first)
    } else {
        (first, second)
    };
    LightColors {
        ground: deep(first, 0.165, 0.040),
        field_a: deep(first, 0.365, 0.115),
        field_b: deep(second, 0.325, 0.115),
        thread: lit(lively),
        thread_b: lit(calm),
    }
}

/// `hue` (radians) kept clear of olive: a dark yellow is mud, so it leans to
/// amber, and a yellow green to green.
fn clear_of_olive(hue: f32) -> f32 {
    const AMBER: f32 = 55.0;
    const OLIVE: f32 = 112.0;
    const GREEN: f32 = 145.0;
    let degrees = hue.to_degrees().rem_euclid(360.0);
    let toward = |end: f32| (degrees + (end - degrees) * 0.6).to_radians();
    if degrees > AMBER && degrees < OLIVE {
        toward(AMBER)
    } else if (OLIVE..GREEN).contains(&degrees) {
        toward(GREEN)
    } else {
        hue
    }
}

impl Nokkvi {
    fn window_size(&self) -> Size {
        Size::new(self.window.width, self.window.height)
    }

    /// Whether the light is the pale one: it goes by the words' ink and never by
    /// the light / dark mode, since six shipped themes have no light colors.
    pub(crate) fn light_is_day() -> bool {
        !crate::widgets::cover_frost::ink_is_light(theme::fg0())
    }

    /// What the split's words are written in. MilkDrop's presets are dark ones,
    /// so over it a light theme's words turn round too: pale, on dark.
    pub(crate) fn split_ink(&self, over_milkdrop: bool) -> SheetInk {
        let own = SheetInk::of_theme();
        if over_milkdrop && Self::light_is_day() {
            return SheetInk {
                text: own.halo,
                halo: own.text,
                sung: theme::ink_that_stands_out(own.sung, own.text),
            };
        }
        SheetInk {
            sung: self.theater.split.sung_ink.unwrap_or(own.sung),
            ..own
        }
    }

    /// Where the cover and the words go when this window splits; `None` where
    /// it never does: outside Theater Mode, with the lyrics kept on the cover
    /// (Theater Lyrics), with the cover hidden (Cover Art), for a station, or
    /// in a window with no room for both.
    pub(crate) fn theater_split_places(&self) -> Option<SplitPlaces> {
        (self.theater.active
            && self.settings.theater_lyrics == TheaterLyrics::BesideCover
            && !Self::theater_cover_hidden()
            && self.active_playback.is_queue())
        .then(|| split_places(self.window_size()))
        .flatten()
    }

    /// What is known of the playing song's lyrics; `None` with no song or
    /// with lyrics off.
    pub(crate) fn sheet_state(&self) -> Option<SheetState> {
        let song = self.queue_song_id()?;
        if !self.settings.lyrics_mode.is_active() {
            return None;
        }
        Some(if self.lyrics.matched_song_id.as_deref() != Some(song) {
            SheetState::Looking
        } else if self.lyrics.doc.lines.is_empty() {
            SheetState::Missing
        } else {
            SheetState::Words
        })
    }

    /// Whether Toggle Lyrics hid this song's lyrics (Auto's own switch).
    fn lyrics_hidden_for_this_song(&self) -> bool {
        self.settings.lyrics_mode == LyricsMode::Auto
            && self
                .lyrics
                .auto_override
                .as_ref()
                .is_some_and(|o| !o.show && Some(o.song_id.as_str()) == self.queue_song_id())
    }

    /// What an open split would wait for now; `None` where it has its words,
    /// or never gets any.
    fn split_hold(&self) -> Option<SplitHold> {
        if !self.playback.has_track() {
            return Some(SplitHold::Stopped);
        }
        (self.sheet_state() == Some(SheetState::Looking) && !self.lyrics_hidden_for_this_song())
            .then(|| self.queue_song_id().map(str::to_owned))
            .flatten()
            .map(SplitHold::Looking)
    }

    /// Whether the window should be split at `now`: the playing song's words
    /// show, or it is split already and waits for the next song's.
    pub(crate) fn theater_split_target(&self, now: Instant) -> bool {
        if self.theater_split_places().is_none() {
            return false;
        }
        match self.split_hold() {
            Some(why) => {
                let most = match why {
                    SplitHold::Looking(_) => LOOKUP_HOLD,
                    SplitHold::Stopped => STOPPED_HOLD,
                };
                self.theater.split.open
                    && self.settings.lyrics_mode.is_active()
                    && self
                        .theater
                        .split
                        .hold
                        .as_ref()
                        .is_none_or(|(_, since)| now.saturating_duration_since(*since) < most)
            }
            None => self.sheet_state() == Some(SheetState::Words) && self.lyrics_layer_wanted(),
        }
    }

    /// Whether the split is on screen, or on its way in or out.
    pub(crate) fn theater_split_shows(&self, now: Instant) -> bool {
        self.theater_split_places().is_some() && self.theater.split.shows(now)
    }

    /// The song whose words the split has; `None` while it has none.
    pub(crate) fn split_sheet_song(&self) -> Option<&str> {
        (!self.lyrics.doc.lines.is_empty())
            .then_some(self.lyrics.matched_song_id.as_deref())
            .flatten()
    }

    /// Whether the frame on screen has any of the split in it. Everything that
    /// draws, or draws elsewhere because of it, asks this one.
    pub(crate) fn theater_split_drawn(&self) -> bool {
        self.theater_split_shows(self.theater.split.drawn_at())
    }

    /// Whether the split needs the next frame: it moves or is due to turn, its
    /// light turns into another cover's, a wait has just begun, or the light
    /// drifts with the music.
    pub(crate) fn theater_split_in_motion(&self, now: Instant) -> bool {
        let split = &self.theater.split;
        // By the frame on screen: one that still moves is not the last.
        let drawn = split.stepped.unwrap_or(now);
        if split.turning(drawn) || self.theater_split_target(now) != split.open {
            return true;
        }
        self.theater_split_shows(now)
            && (self.transport_running()
                || split.light_pace > 0.0
                || split.light_turning(drawn)
                || !self.theater_light_current()
                || split.sheet_arrival(self.split_sheet_song(), drawn) < 1.0
                    && self.split_sheet_song().is_some()
                || self.split_hold().as_ref() != split.hold.as_ref().map(|(why, _)| why))
    }

    /// The step of the split (from `theater::tick`): turn it toward its
    /// target, run the light's clock with the music and turn its colors with
    /// the cover's.
    pub(crate) fn step_theater_split(&mut self, now: Instant) {
        let hold = self.split_hold();
        let split = &mut self.theater.split;
        if hold.as_ref() != split.hold.as_ref().map(|(why, _)| why) {
            split.hold = hold.map(|why| (why, now));
        }
        let target = self.theater_split_target(now);
        self.theater.split.steer(target, now);
        let shows = self.theater_split_shows(now);
        let running = self.transport_running();
        if !shows {
            self.theater.split.forget_look();
            return;
        }
        let new = (!self.theater_light_current()).then(|| self.theater_light_source());
        let sheet = self.split_sheet_song().map(str::to_owned);
        let split = &mut self.theater.split;
        split.show_sheet(sheet.as_deref(), now);
        if let Some(source) = new {
            let colors = light_colors(source.palette.as_ref(), source.ink, source.day);
            split.turn_light(colors, now);
            split.sung_ink = Some(theme::ink_that_stands_out(source.ink, theme::bg0_hard()));
            split.source = Some(source);
        }
        split.drift(running, now);
    }

    /// What the light's colors come from right now.
    fn theater_light_source(&self) -> LightSource {
        LightSource {
            palette: self.dynamic_accent.shown_palette.clone(),
            ink: theme::lyrics_accent(),
            day: Self::light_is_day(),
        }
    }

    /// Whether the light has, or is turning into, the colors of what plays.
    /// Asked at every message, so it compares without making them.
    fn theater_light_current(&self) -> bool {
        self.theater.split.source.as_ref().is_some_and(|source| {
            source.palette == self.dynamic_accent.shown_palette
                && source.ink == theme::lyrics_accent()
                && source.day == Self::light_is_day()
        })
    }

    /// Whether the split stands open on screen: with words in it, or waiting
    /// for the next song's.
    pub(crate) fn theater_split_open(&self) -> bool {
        self.theater.split.open && self.theater_split_places().is_some()
    }

    /// Entering Theater Mode, the window opens as it will stay: no move.
    pub(crate) fn snap_theater_split(&mut self, now: Instant) {
        self.theater.split.snap(false, now);
        let target = self.theater_split_target(now);
        self.theater.split.snap(target, now);
        // The same few threads at every entry would read as a picture.
        self.theater.split.light_clock = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0.0, |since| (since.as_secs() % LIGHT_ROUND) as f32);
        self.step_theater_split(now);
    }
}
