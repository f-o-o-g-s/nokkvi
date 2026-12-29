//! Theater Mode's split (`TheaterState::split`): the cover on the left and
//! the words on the right while a song's lyrics show. What it holds; when it
//! opens and where things go is `update/theater_split.rs`.

use std::time::{Duration, Instant};

use iced::Color;

use crate::{theme::CoverPalette, widgets::theater_light::LightColors};

/// How long the cover takes to move over, and back.
pub(crate) const SPLIT_DURATION: Duration = Duration::from_millis(650);
/// When the words begin to come in, into a whole move, and how long they take:
/// the cover's edge is past their column by then.
const WORDS_WAIT: Duration = Duration::from_millis(450);
const WORDS_IN: Duration = Duration::from_millis(280);
/// How long they take to go, ahead of the cover that grows over them.
const WORDS_OUT: Duration = Duration::from_millis(110);
/// How long the next song's words take to come in where the last one's stood.
const SHEET_IN: Duration = Duration::from_millis(250);
/// How long the last song's words take to go there, in milliseconds.
pub(crate) const SHEET_OUT_MS: u32 = 150;
/// How long the light takes to turn into the next cover's colors.
pub(crate) const LIGHT_TURN: Duration = Duration::from_millis(800);
/// How long the light takes to come to rest, and to get going again, in
/// seconds.
const LIGHT_COAST: f32 = 0.4;

/// Why an open split has no words to show right now.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SplitHold {
    /// This song's lyrics are still being looked up. Each song's own wait.
    Looking(String),
    /// Nothing plays: a skip can pass through a stopped moment.
    Stopped,
}

/// What the light's colors are made from.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct LightSource {
    /// The playing cover's, `None` until it is read or with no cover.
    pub palette: Option<CoverPalette>,
    /// The sung line's ink, for a song without one.
    pub ink: Color,
    /// Whether the light is the pale one of a light theme.
    pub day: bool,
}

/// The split's state. Stepped once a frame, by `theater::tick`.
#[derive(Debug)]
pub struct TheaterSplit {
    /// Where it is going: open, or back to the cover on the whole window.
    pub open: bool,
    /// When it last turned, and how far open it was then.
    pub since: Instant,
    pub from: f32,
    /// The words' opacity then.
    pub words_from: f32,
    /// The song whose words are on show, and since when.
    pub sheet: Option<(String, Instant)>,
    /// What it is held open for, and since when.
    pub hold: Option<(SplitHold, Instant)>,
    /// The light's clock, in seconds. Runs with the music and stands with it.
    pub light_clock: f32,
    /// How fast it runs, 0 (at rest) to 1: it coasts between the two.
    pub light_pace: f32,
    /// The last step, for the clock's own seconds.
    pub stepped: Option<Instant>,
    /// The light's colors: what they turn from, into, and since when. `None`
    /// until the split first opens.
    pub(crate) colors: Option<(LightColors, LightColors, Instant)>,
    /// The sung line's ink on it, stronger than the theme's.
    pub sung_ink: Option<Color>,
    /// What the colors it turns into were made from.
    pub(crate) source: Option<LightSource>,
}

/// How far `passed` is through `whole`, up to 1.
fn share(passed: Duration, whole: Duration) -> f32 {
    (passed.as_secs_f32() / whole.as_secs_f32()).min(1.0)
}

/// `t` eased in and out.
fn smooth(t: f32) -> f32 {
    t * t * (3.0 - 2.0 * t)
}

impl Default for TheaterSplit {
    fn default() -> Self {
        Self {
            open: false,
            since: Instant::now(),
            from: 0.0,
            words_from: 0.0,
            sheet: None,
            hold: None,
            light_clock: 0.0,
            light_pace: 0.0,
            stepped: None,
            colors: None,
            sung_ink: None,
            source: None,
        }
    }
}

impl TheaterSplit {
    /// How far open it is at `now`: 0 the cover alone, 1 the split.
    pub(crate) fn progress(&self, now: Instant) -> f32 {
        let target = if self.open { 1.0 } else { 0.0 };
        let t =
            now.saturating_duration_since(self.since).as_secs_f32() / SPLIT_DURATION.as_secs_f32();
        if t >= 1.0 {
            return target;
        }
        // In and out: a cover this large that set off at full speed would jolt.
        let eased = if t < 0.5 {
            4.0 * t * t * t
        } else {
            1.0 - (2.0 - 2.0 * t).powi(3) / 2.0
        };
        self.from + (target - self.from) * eased
    }

    /// The words' opacity at `now`: they and the cover never cross.
    pub(crate) fn words(&self, now: Instant) -> f32 {
        let passed = now.saturating_duration_since(self.since);
        if self.open {
            // The rest of a move turned back halfway is shorter.
            let wait = WORDS_WAIT.mul_f32((1.0 - self.from).clamp(0.0, 1.0));
            let t = share(passed.saturating_sub(wait), WORDS_IN);
            self.words_from + (1.0 - self.words_from) * smooth(t)
        } else {
            self.words_from * (1.0 - smooth(share(passed, WORDS_OUT)))
        }
    }

    /// How far `song`'s words have come in where the last song's stood. They
    /// can land between two steps, which is before they have set out.
    pub(crate) fn sheet_arrival(&self, song: Option<&str>, now: Instant) -> f32 {
        self.sheet.as_ref().map_or(1.0, |(shown, since)| {
            if Some(shown.as_str()) == song {
                smooth(share(now.saturating_duration_since(*since), SHEET_IN))
            } else {
                0.0
            }
        })
    }

    /// Whether the words are on their way in or out.
    fn words_turning(&self, now: Instant) -> bool {
        let passed = now.saturating_duration_since(self.since);
        let turn = if self.open {
            self.words_from < 1.0 && passed < WORDS_WAIT + WORDS_IN
        } else {
            self.words_from > 0.0 && passed < WORDS_OUT
        };
        turn || self
            .sheet
            .as_ref()
            .is_some_and(|(_, since)| now.saturating_duration_since(*since) < SHEET_IN)
    }

    /// `song`'s words are the ones on show from `now` on. Another song's that
    /// take their place come in; the first after the window split come with
    /// the cover's move.
    pub(crate) fn show_sheet(&mut self, song: Option<&str>, now: Instant) {
        let Some(song) = song else {
            return;
        };
        if self.sheet.as_ref().is_some_and(|(shown, _)| shown == song) {
            return;
        }
        let since = if self.sheet.is_some() {
            now
        } else {
            now.checked_sub(SHEET_IN).unwrap_or(now)
        };
        self.sheet = Some((song.to_owned(), since));
    }

    /// The time to draw it at: its last step's, so everything drawn in one
    /// frame, and the check for another frame, agree on where it is.
    pub(crate) fn drawn_at(&self) -> Instant {
        self.stepped.unwrap_or_else(Instant::now)
    }

    /// Whether anything of it is on screen.
    pub(crate) fn shows(&self, now: Instant) -> bool {
        self.open || self.progress(now) > 0.0
    }

    /// Whether the cover or the words are on their way.
    pub(crate) fn turning(&self, now: Instant) -> bool {
        self.moving(now) || self.words_turning(now)
    }

    /// Whether the cover is on its way.
    pub(crate) fn moving(&self, now: Instant) -> bool {
        let target = if self.open { 1.0 } else { 0.0 };
        self.from != target && now.saturating_duration_since(self.since) < SPLIT_DURATION
    }

    /// Head for `open`, from where it is.
    pub(crate) fn steer(&mut self, open: bool, now: Instant) {
        if open != self.open {
            (self.from, self.words_from) = (self.progress(now), self.words(now));
            self.open = open;
            self.since = now;
        }
    }

    /// Be at `open`, with no move.
    pub(crate) fn snap(&mut self, open: bool, now: Instant) {
        self.open = open;
        self.from = if open { 1.0 } else { 0.0 };
        self.words_from = self.from;
        self.since = now.checked_sub(SPLIT_DURATION).unwrap_or(now);
        self.hold = None;
        self.forget_look();
    }

    /// Nothing of it is on screen: the next split starts with its own song's
    /// words and its own cover's colors, turning from no other's.
    pub(crate) fn forget_look(&mut self) {
        self.colors = None;
        self.source = None;
        self.stepped = None;
        self.sheet = None;
        self.sung_ink = None;
    }

    /// Run the light's clock on to `now`: up to its pace while the music is
    /// `running`, down to rest while it is not.
    pub(crate) fn drift(&mut self, running: bool, now: Instant) {
        let Some(last) = self.stepped.replace(now) else {
            self.light_pace = if running { 1.0 } else { 0.0 };
            return;
        };
        // A gap between frames (a hidden window) is no time passed.
        let passed = now.saturating_duration_since(last).as_secs_f32().min(0.1);
        let step = passed / LIGHT_COAST;
        self.light_pace = if running {
            (self.light_pace + step).min(1.0)
        } else {
            (self.light_pace - step).max(0.0)
        };
        self.light_clock += passed * self.light_pace;
    }

    /// The light's colors at `now`.
    pub(crate) fn colors_at(&self, now: Instant) -> Option<LightColors> {
        self.colors.map(|(from, to, since)| {
            let t = share(now.saturating_duration_since(since), LIGHT_TURN);
            from.toward(to, smooth(t))
        })
    }

    /// Turn the light into `to`; at once when it has no colors yet.
    pub(crate) fn turn_light(&mut self, to: LightColors, now: Instant) {
        match self.colors {
            Some((_, heading, _)) if heading == to => {}
            Some(_) => {
                let from = self.colors_at(now).unwrap_or(to);
                self.colors = Some((from, to, now));
            }
            None => self.colors = Some((to, to, now)),
        }
    }

    /// Whether the light is still turning.
    pub(crate) fn light_turning(&self, now: Instant) -> bool {
        self.colors.is_some_and(|(from, to, since)| {
            from != to && now.saturating_duration_since(since) < LIGHT_TURN
        })
    }
}
