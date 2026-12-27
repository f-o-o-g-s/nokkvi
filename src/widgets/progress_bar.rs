//! Seekable progress bar, drawn in one of five looks ([`SeekbarStyle`]).
//!
//! - **Classic**: a 6 px track (`theme::bg2()`) with an `accent_fill()` fill and
//!   a 14 px square (flat) / pill (rounded) handle with a 1 px `bg0_hard()`
//!   border. Dragging the handle seeks; a track click jumps.
//! - **Line**: a 4 px track that thickens to 6 px and shows a 12 px handle at
//!   the playhead while the cursor is over it.
//! - **Capsule**: a full-height block with the times drawn inside, their ink
//!   switching where the fill passes under them.
//! - **Cells**: a row of discrete cells, the playhead's cell lifted toward the
//!   foreground.
//! - **Waveform**: the track's envelope ([`Waveform`]); draws as Line until the
//!   envelope arrives, then fades it in.
//!
//! Every handle-less style seeks from anywhere on the track (press, then drag)
//! and previews the hovered time: a tooltip, plus a marker (Capsule) or a
//! highlighted range between the playhead and the cursor (Cells, Waveform).
//! Times passed through [`ProgressBar::time_labels`] sit inside a Capsule and
//! beside the track for the other styles; beside the track their widths are
//! measured in layout (the elapsed time against a widest-digits template), so
//! the track's edges stay put while the elapsed time ticks.
//!
//! Based on Iced's slider widget event handling pattern. The handle draws in
//! its own layer and the seek tooltip through `overlay()`, so both sit above
//! neighboring widgets.

use std::{
    sync::{Arc, Weak},
    time::{Duration, Instant},
};

use iced::{
    Color, Event, Length, Pixels, Point, Rectangle, Shadow, Size, Theme, Vector,
    advanced::{
        Shell,
        layout::{self, Layout},
        renderer,
        text::{self, Paragraph as _, Renderer as TextRenderer, Shaping, Text},
        widget::{self, Widget},
    },
    alignment, mouse, touch,
};
use nokkvi_data::types::{player_settings::SeekbarStyle, waveform::Waveform};

/// What the playhead does between two of the app's updates.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Motion {
    /// The music plays: the fill runs on with it.
    Running,
    /// Paused, stopped, or about to step to a place not known yet (Seek
    /// Forward / Backward on its way): the fill rests where it got to.
    Resting,
    /// A seek to a known place is out: the fill rests there until the music
    /// is there too.
    Seeking,
}

/// Which play the playhead is in: the queue row, and the lap of it. `row` is
/// `None` for a station and with nothing loaded.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub(crate) struct PlayId {
    pub row: Option<u64>,
    pub lap: u32,
}

/// Where the app says the playhead is (`Nokkvi::playhead`): what every seek
/// bar draws from.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct Playhead {
    /// Seconds from the song's start.
    pub secs: f32,
    pub motion: Motion,
    /// A drag belongs to the row it began in.
    pub play: PlayId,
}

/// The fill's own clock: the app hands over whole seconds, and between two of
/// them the fill moves on by itself.
#[derive(Debug, Clone, Copy)]
struct FillClock {
    /// What the app said last.
    told: Playhead,
    /// Where the fill stood at `since`, in seconds.
    at: f32,
    since: Instant,
}

impl FillClock {
    fn new(told: Playhead, now: Instant) -> Self {
        Self {
            told,
            at: told.secs,
            since: now,
        }
    }

    /// Take in what the app says now. A new second, and a seek's target,
    /// say where the fill is; a change of motion alone (a pause, a Play, a
    /// landing on the target) goes on from where it is.
    fn follow(&mut self, told: Playhead, now: Instant) {
        if told == self.told {
            return;
        }
        let at = if told.secs != self.told.secs || told.motion == Motion::Seeking {
            told.secs
        } else {
            self.read(now)
        };
        *self = Self {
            told,
            at,
            since: now,
        };
    }

    /// Where the fill is at `now`, in seconds. A running one waits for the
    /// app to name the next second before it goes past it: the music can be
    /// behind this clock (a stream that ran dry, an output still starting up
    /// after a seek), and the fill would have to step back.
    fn read(&self, now: Instant) -> f32 {
        match self.told.motion {
            Motion::Running => {
                let run = now.saturating_duration_since(self.since).as_secs_f32();
                (self.at + run).min(self.told.secs.floor() + 1.0)
            }
            Motion::Resting | Motion::Seeking => self.at,
        }
    }
}

/// State for progress bar interaction
#[derive(Debug, Clone)]
pub(crate) struct State {
    is_dragging: bool,
    drag_progress: f32,
    /// The play the drag is in ([`Self::follow_play`]).
    drag_play: PlayId,
    /// Where (in px) the button went down on the track, while the pointer
    /// has not left that place by more than [`CLICK_SLOP`]: so far it is a
    /// click, whose press has already sent its seek. `None` once it drags.
    click_at: Option<f32>,
    /// The place (`0..=1`) of the seek that the drag's own press sent.
    /// `None` for a drag of the handle, whose press sends none.
    pressed_place: Option<f32>,
    clock: FillClock,
    /// The cursor's position over the track as a `0..=1` fraction, for the
    /// handle-less styles' hover preview. `None` while the cursor is elsewhere.
    hover: Option<f32>,
    /// Measured widths of the times drawn beside the track.
    caps: CapWidths,
    /// The waveform that last started fading in, and when. Held as a `Weak`
    /// so the allocation (and its address) can't be reused by the next song's
    /// envelope while the comparison still refers to it.
    waveform_since: Option<(Weak<Waveform>, Instant)>,
}

impl State {
    fn new(playhead: Playhead) -> Self {
        Self {
            is_dragging: false,
            drag_progress: 0.0,
            drag_play: PlayId::default(),
            click_at: None,
            pressed_place: None,
            clock: FillClock::new(playhead, Instant::now()),
            hover: None,
            caps: CapWidths::default(),
            waveform_since: None,
        }
    }

    /// End a drag that `play`, what plays now, leaves behind. Returns whether
    /// it did.
    ///
    /// A place in a song is none in the next, so a drag ends, unsent, with
    /// the row it began in. The next lap of a row is the same song, and a
    /// drag goes on into it, unless the pointer is still about where it was
    /// pressed: that is a click, whose own seek is what ended the lap, and
    /// the release of a shaky hand would end the next one too.
    fn follow_play(&mut self, play: PlayId, track_width: f32) -> bool {
        if !self.is_dragging || play == self.drag_play {
            return false;
        }
        let same_row = play.row == self.drag_play.row;
        let clicked = self
            .pressed_place
            .is_some_and(|place| (self.drag_progress - place).abs() * track_width <= SHAKE);
        self.drag_play = play;
        if same_row && !clicked {
            return false;
        }
        self.is_dragging = false;
        self.click_at = None;
        true
    }
}

/// Widths of the left / right times beside the track, keyed by the templates
/// and the font they were measured with, so layout only re-shapes text when
/// one of those changes (the font picker changes the font live).
#[derive(Debug, Clone, Default)]
struct CapWidths {
    key: (String, String),
    font: Option<iced::Font>,
    left: f32,
    right: f32,
}

/// One end-cap label. `full` is the entire string (time + codec / bitrate),
/// drawn at the dimmer metadata ink; `time` is the elapsed / duration portion
/// re-drawn at full ink over the same outer-edge alignment anchor (left cap →
/// left edge, right cap → right edge), so only the codec / bitrate reads
/// dimmer than the time. When the cap carries no metadata, `time == full`.
#[derive(Debug, Clone)]
pub(crate) struct CapLabel {
    pub full: String,
    pub time: String,
}

impl CapLabel {
    /// Cap with no metadata — `time == full`, renders fully opaque.
    pub(crate) fn time_only(time: impl Into<String>) -> Self {
        let time = time.into();
        Self {
            full: time.clone(),
            time,
        }
    }

    /// Cap whose `time` stays opaque while the rest of `full` (codec / bitrate)
    /// renders dimmer.
    pub(crate) fn new(full: impl Into<String>, time: impl Into<String>) -> Self {
        Self {
            full: full.into(),
            time: time.into(),
        }
    }

    /// Whether there's a dimmer codec / bitrate segment to underpaint (i.e. the
    /// full string differs from the bare time).
    fn has_meta(&self) -> bool {
        self.full != self.time
    }
}

/// Seekable progress bar; see the module docs for the five looks.
pub(crate) struct ProgressBar<'a, Message> {
    playhead: Playhead,
    duration: f32,
    on_seek: Box<dyn Fn(f32) -> Message + 'a>,
    width: Length,
    height: f32,
    hide_handle: bool,
    interactive: bool,
    style: SeekbarStyle,
    /// `(left, right)` end-cap labels: inside a Capsule, beside the track for
    /// the other styles. See [`CapLabel`].
    time_labels: Option<(CapLabel, CapLabel)>,
    /// The track's envelope for the Waveform style; `None` draws Line.
    waveform: Option<Arc<Waveform>>,
    /// See [`Self::unplayed`].
    unplayed: Option<Color>,
    /// See [`Self::played`].
    played: Option<Color>,
}

/// Classic: track thickness within the widget bounds. The bounds may be
/// taller (to accommodate the handle hit target); the track is centered.
const TRACK_THICKNESS: f32 = 6.0;
/// Classic: handle size — 14 px square in flat mode, pill in rounded mode.
const HANDLE_SIZE: f32 = 14.0;
/// How far (px) the pointer can stray from where it was pressed and still
/// make a click, not a drag: a hand shakes that much. Well under the
/// toolkits' usual 8, so a short drag to adjust a place still counts.
const CLICK_SLOP: f32 = 2.0;
/// How far (px) from its press a hold can stand and still have been meant as
/// a click, where the song has started again since. The toolkits' usual drag
/// distance: a finger strays that much.
const SHAKE: f32 = 8.0;

/// Line: track thickness at rest, and under the cursor / while dragging.
const LINE_THICKNESS: f32 = 4.0;
const LINE_THICKNESS_ACTIVE: f32 = 6.0;
/// Line: the handle shown at the playhead under the cursor.
const LINE_HANDLE_SIZE: f32 = 12.0;
/// Cells: how many cells span the track (fewer when they'd be thinner than
/// `MIN_CELL_WIDTH`), the gap between them, and their height.
const CELL_COUNT: usize = 64;
const CELL_GAP: f32 = 2.0;
const MIN_CELL_WIDTH: f32 = 4.0;
const CELL_HEIGHT: f32 = 12.0;
/// Cells (and waveform bars): corner radius in rounded mode. The `xs` scale
/// step would round a 12 px cell into a dot.
const CELL_RADIUS_ROUNDED: f32 = 2.0;
/// Waveform: bar pitch (bar + gap) the bar count is derived from, the gap,
/// and the inset above and below the tallest bar.
const WAVE_PITCH: f32 = 6.0;
const WAVE_GAP: f32 = 1.0;
const WAVE_INSET: f32 = 2.0;
/// How long a newly arrived waveform takes to fade in over the Line.
const WAVE_FADE_SECS: f32 = 0.2;
/// End caps: padding from the widget edge, gap to the track, text size.
pub(crate) const CAP_PAD: f32 = 10.0;
const CAP_GAP: f32 = 10.0;
const CAP_TEXT_SIZE: f32 = 11.0;
/// Codec / bitrate opacity relative to the time — reads as secondary.
const META_ALPHA: f32 = 0.6;
/// Capsule: width of the hover marker.
const HOVER_MARKER_WIDTH: f32 = 2.0;
/// How far the playhead cell, and the hovered played range, lift toward the
/// foreground from `accent_fill()`.
const PLAYHEAD_LIFT: f32 = 0.45;
const HOVER_LIFT: f32 = 0.25;
/// How far an unplayed cell under the hover range lifts toward the foreground
/// from `bg2()` — `bg3()` sits too close to `bg2()` on the muted palettes to
/// read as a highlight.
const UNPLAYED_HOVER_LIFT: f32 = 0.18;

impl<'a, Message> ProgressBar<'a, Message> {
    pub(crate) fn new<F>(playhead: Playhead, duration: f32, on_seek: F) -> Self
    where
        F: 'a + Fn(f32) -> Message,
    {
        Self {
            playhead,
            duration: duration.max(1.0), // Avoid division by zero
            on_seek: Box::new(on_seek),
            width: Length::Fill,
            height: 24.0,
            hide_handle: false,
            interactive: true,
            style: SeekbarStyle::Classic,
            time_labels: None,
            waveform: None,
            unplayed: None,
            played: None,
        }
    }

    /// Which look to draw. See the module docs.
    pub(crate) fn style(mut self, style: SeekbarStyle) -> Self {
        self.style = style;
        self
    }

    /// The end-cap labels: drawn inside a Capsule (color-aware against the
    /// fill and track) and beside the track for the other styles. See
    /// [`CapLabel`].
    pub(crate) fn time_labels(mut self, left: CapLabel, right: CapLabel) -> Self {
        self.time_labels = Some((left, right));
        self
    }

    /// The unplayed part's colour, for a bar over a ground that is not the
    /// theme's chrome; `None` keeps each style's own.
    pub(crate) fn unplayed(mut self, color: Option<Color>) -> Self {
        self.unplayed = color;
        self
    }

    /// The played part's colour and the handle's, for a bar over a ground the
    /// accent is lost on (the Now Playing card's frost under dark text);
    /// `None` is the accent.
    pub(crate) fn played(mut self, color: Option<Color>) -> Self {
        self.played = color;
        self
    }

    /// The played part's colour in every style.
    fn played_colour(&self) -> Color {
        self.played.unwrap_or_else(crate::theme::accent_fill)
    }

    /// Ink on the played part.
    fn on_played(&self) -> Color {
        self.played
            .map_or_else(crate::theme::on_accent_fill, crate::theme::legible_text_on)
    }

    /// The track's envelope for the Waveform style. `None` draws the Line
    /// look until it arrives.
    pub(crate) fn waveform(mut self, waveform: Option<Arc<Waveform>>) -> Self {
        self.waveform = waveform;
        self
    }

    pub(crate) fn hide_handle(mut self, hide: bool) -> Self {
        self.hide_handle = hide;
        self
    }

    /// Whether click/drag seeking (and the hover preview) is enabled. Defaults
    /// to `true`. Set `false` for non-seekable streams (radio). Decoupled from
    /// [`Self::hide_handle`] so a handle-less bar can still be clickable.
    pub(crate) fn interactive(mut self, interactive: bool) -> Self {
        self.interactive = interactive;
        self
    }

    pub(crate) fn width(mut self, width: impl Into<Length>) -> Self {
        self.width = width.into();
        self
    }

    pub(crate) fn height(mut self, height: f32) -> Self {
        self.height = height;
        self
    }

    /// The look actually drawn: a Waveform without its envelope draws Line.
    fn drawn_style(&self) -> SeekbarStyle {
        match self.style {
            SeekbarStyle::Waveform if self.waveform.is_none() => SeekbarStyle::Line,
            style => style,
        }
    }

    /// Whether the end caps sit beside the track (every style but Capsule).
    fn has_outside_caps(&self) -> bool {
        self.time_labels.is_some() && !self.style.times_inside()
    }

    /// The seekable track inside the widget bounds: the whole bounds, or the
    /// span between the end caps when they sit beside it.
    fn track(&self, caps: &CapWidths, bounds: Rectangle) -> Rectangle {
        if !self.has_outside_caps() {
            return bounds;
        }
        let left = bounds.x + CAP_PAD + caps.left + CAP_GAP;
        let right = bounds.x + bounds.width - CAP_PAD - caps.right - CAP_GAP;
        Rectangle {
            x: left,
            width: (right - left).max(0.0),
            ..bounds
        }
    }

    /// Where the fill ends at `now`, as a `0..=1` fraction: under the cursor
    /// during a drag, else where the clock is.
    fn progress(&self, state: &State, now: Instant) -> f32 {
        if state.is_dragging {
            return state.drag_progress;
        }
        // Followed here too, so a view drawn before any event reached it
        // shows its own playhead and not the last view's.
        let mut clock = state.clock;
        clock.follow(self.playhead, now);
        (clock.read(now) / self.duration).clamp(0.0, 1.0)
    }

    /// The `0..=1` position under `cursor_x` on `track`. Classic reserves
    /// `HANDLE_SIZE` so the handle center tracks the cursor; the handle-less
    /// styles map the full width.
    fn fraction_at(&self, cursor_x: f32, track: Rectangle) -> f32 {
        let (effective_width, offset) = if self.style.has_grab_handle() {
            (track.width - HANDLE_SIZE, HANDLE_SIZE / 2.0)
        } else {
            (track.width, 0.0)
        };
        if effective_width <= 0.0 {
            return 0.0;
        }
        ((cursor_x - track.x - offset) / effective_width).clamp(0.0, 1.0)
    }

    /// Calculate the seek position (seconds) under `cursor_x` on `track`.
    fn locate(&self, cursor_x: f32, track: Rectangle) -> f32 {
        self.fraction_at(cursor_x, track) * self.duration
    }

    /// Measure the end caps beside the track, re-shaping only when their
    /// templates change. Both caps carry numbers that move during playback:
    /// the left one its elapsed time (measured against a widest-digits
    /// template), the right one the live bitrate (every digit run padded to
    /// [`MIN_TEMPLATE_DIGITS`] zeros). So the widths, and the track's edges,
    /// hold while those numbers change.
    fn measure_caps(&self, caps: &mut CapWidths) {
        let Some((left, right)) = &self.time_labels else {
            return;
        };
        let template = widest_time_template(&left.time, &right.time);
        let left_key = match left.full.strip_prefix(left.time.as_str()) {
            Some(meta) => format!("{template}{meta}"),
            None => left.full.clone(),
        };
        let right_key = match right.full.strip_suffix(right.time.as_str()) {
            Some(meta) => format!(
                "{}{}",
                padded_digit_template(meta),
                widest_time_template(&right.time, "")
            ),
            None => padded_digit_template(&right.full),
        };
        let key = (left_key, right_key);
        let font = crate::theme::ui_font();
        if caps.key == key && caps.font == Some(font) {
            return;
        }
        caps.left = cap_text_width(&key.0);
        caps.right = cap_text_width(&key.1);
        caps.key = key;
        caps.font = Some(font);
    }
}

/// Fastest and slowest redraw pacing for the playing fill.
const PROGRESS_FRAME_MIN: Duration = Duration::from_millis(16);
const PROGRESS_FRAME_MAX: Duration = Duration::from_millis(250);

/// Time for a `track_width` fill over a `duration`-second track to move half
/// a pixel, clamped to [`PROGRESS_FRAME_MIN`]..=[`PROGRESS_FRAME_MAX`].
fn progress_frame(track_width: f32, duration: f32) -> Duration {
    if track_width <= 0.0 || duration <= 0.0 {
        return PROGRESS_FRAME_MAX;
    }
    let secs_per_half_px = 0.5 * duration / track_width;
    Duration::from_secs_f32(secs_per_half_px).clamp(PROGRESS_FRAME_MIN, PROGRESS_FRAME_MAX)
}

/// A time string for the widest elapsed time the left cap can show: the
/// longer of `elapsed` and `duration`, every digit swapped for `0` (the
/// widest digit in most UI fonts).
pub(crate) fn widest_time_template(elapsed: &str, duration: &str) -> String {
    let longer = if elapsed.chars().count() >= duration.chars().count() {
        elapsed
    } else {
        duration
    };
    longer
        .chars()
        .map(|c| if c.is_ascii_digit() { '0' } else { c })
        .collect()
}

/// Digits a number in the right cap's template reserves at least: a live
/// bitrate under 10 000 kbps never changes the cap's width.
const MIN_TEMPLATE_DIGITS: usize = 4;

/// `text` with every run of digits swapped for at least
/// [`MIN_TEMPLATE_DIGITS`] zeros (more when the run is longer).
fn padded_digit_template(text: &str) -> String {
    let mut out = String::with_capacity(text.len() + MIN_TEMPLATE_DIGITS);
    let mut run = 0;
    let flush = |out: &mut String, run: &mut usize| {
        if *run > 0 {
            out.extend(std::iter::repeat_n('0', (*run).max(MIN_TEMPLATE_DIGITS)));
            *run = 0;
        }
    };
    for c in text.chars() {
        if c.is_ascii_digit() {
            run += 1;
        } else {
            flush(&mut out, &mut run);
            out.push(c);
        }
    }
    flush(&mut out, &mut run);
    out
}

/// The end-cap text spec, shared by measuring and drawing so both shape the
/// same glyphs.
fn cap_text<C>(content: C, bounds: Size, align_x: text::Alignment) -> Text<C> {
    Text {
        content,
        bounds,
        size: Pixels(CAP_TEXT_SIZE),
        line_height: crate::theme::UI_LINE_HEIGHT,
        font: crate::theme::ui_font(),
        align_x,
        align_y: alignment::Vertical::Center,
        shaping: Shaping::default(),
        wrapping: text::Wrapping::None,
        ellipsis: text::Ellipsis::default(),
        hint_factor: Some(1.0),
    }
}

/// Laid-out width of an end-cap string.
fn cap_text_width(content: &str) -> f32 {
    let paragraph = <iced::Renderer as TextRenderer>::Paragraph::with_text(cap_text(
        content,
        Size::INFINITE,
        text::Alignment::Left,
    ));
    paragraph.min_bounds().width.ceil()
}

/// What a cell shows, from its index, the playhead's cell and the hovered
/// cell.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum CellRole {
    Playhead,
    Played,
    /// Played, between the hovered cell and the playhead.
    PlayedHovered,
    Unplayed,
    /// Unplayed, between the playhead and the hovered cell.
    UnplayedHovered,
}

fn cell_role(index: usize, playhead: usize, hovered: Option<usize>) -> CellRole {
    use std::cmp::Ordering::{Equal, Greater, Less};
    match index.cmp(&playhead) {
        Equal => CellRole::Playhead,
        Less if hovered.is_some_and(|h| h <= index) => CellRole::PlayedHovered,
        Less => CellRole::Played,
        Greater if hovered.is_some_and(|h| h >= index) => CellRole::UnplayedHovered,
        Greater => CellRole::Unplayed,
    }
}

/// Whether a waveform bar centered at `x` (a `0..=1` fraction) falls between
/// the playhead and the hovered point.
fn in_hover_range(x: f32, progress: f32, hover: Option<f32>) -> bool {
    hover.is_some_and(|h| (x > progress && x <= h) || (x < progress && x >= h))
}

/// How many cells fit `width`: [`CELL_COUNT`], or fewer when a cell would be
/// thinner than [`MIN_CELL_WIDTH`].
fn cell_count(width: f32) -> usize {
    let fit = ((width + CELL_GAP) / (MIN_CELL_WIDTH + CELL_GAP)).floor();
    (fit.max(1.0) as usize).min(CELL_COUNT)
}

/// How many waveform bars fit `width` at [`WAVE_PITCH`].
fn wave_bar_count(width: f32) -> usize {
    ((width + WAVE_GAP) / WAVE_PITCH).floor().clamp(1.0, 2048.0) as usize
}

/// Corner radius for cells and waveform bars: square in flat mode, a small
/// [`CELL_RADIUS_ROUNDED`] in rounded mode.
fn cell_radius() -> iced::border::Radius {
    if crate::theme::is_rounded_for_player() {
        CELL_RADIUS_ROUNDED.into()
    } else {
        0.0.into()
    }
}

fn with_alpha(color: Color, alpha: f32) -> Color {
    Color {
        a: color.a * alpha,
        ..color
    }
}

impl<Message> iced::advanced::widget::Meta for ProgressBar<'_, Message> {}

impl<Message: Clone> Widget<Message, Theme, iced::Renderer> for ProgressBar<'_, Message> {
    fn tag(&self) -> widget::tree::Tag {
        widget::tree::Tag::of::<State>()
    }

    fn state(&self) -> widget::tree::State {
        widget::tree::State::new(State::new(self.playhead))
    }

    fn size(&self) -> Size<Length> {
        Size {
            width: self.width,
            height: Length::Fixed(self.height),
        }
    }

    fn layout(
        &mut self,
        tree: &mut widget::Tree,
        _renderer: &iced::Renderer,
        limits: &layout::Limits,
    ) {
        if self.has_outside_caps() {
            let state = tree.state.downcast_mut::<State>();
            self.measure_caps(&mut state.caps);
        }
        tree.size = layout::atomic(limits, self.width, self.height);
    }

    fn update(
        &mut self,
        tree: &mut widget::Tree,
        event: &Event,
        layout: Layout,
        cursor: mouse::Cursor,
        _renderer: &iced::Renderer,
        shell: &mut Shell<'_, Message>,
        _viewport: &Rectangle,
    ) {
        let state = tree.state.downcast_mut::<State>();
        let bounds = layout.bounds();
        let track = self.track(&state.caps, bounds);

        state.clock.follow(self.playhead, Instant::now());
        if state.follow_play(self.playhead.play, track.width) {
            shell.request_redraw();
        }

        // If playing, redraw as often as the fill moves half a pixel: a
        // three-minute track on a 600 px bar moves ~3 px a second, so a
        // redraw per display frame was nearly all repeats.
        if self.playhead.motion == Motion::Running && !state.is_dragging {
            shell.request_redraw_at(Instant::now() + progress_frame(track.width, self.duration));
        }

        // A newly arrived waveform fades in; keep redrawing until it has.
        if self.drawn_style() == SeekbarStyle::Waveform
            && let Some(waveform) = &self.waveform
        {
            match &state.waveform_since {
                Some((seen, since)) if Weak::ptr_eq(seen, &Arc::downgrade(waveform)) => {
                    if since.elapsed().as_secs_f32() < WAVE_FADE_SECS {
                        shell.request_redraw();
                    }
                }
                _ => {
                    state.waveform_since = Some((Arc::downgrade(waveform), Instant::now()));
                    shell.request_redraw();
                }
            }
        }

        // Non-seekable streams (radio) disable all interaction. Note this is
        // decoupled from `hide_handle`: a handle-less bar stays seekable.
        if !self.interactive {
            // A drag in progress when the bar turned non-seekable (the queue
            // moved on to a live transcode mid-drag) ends here, unpublished:
            // otherwise the release goes unseen and the next release anywhere
            // seeks the next song to a stale point.
            let had_hover = state.hover.take().is_some();
            let was_dragging = std::mem::take(&mut state.is_dragging);
            state.click_at = None;
            if had_hover || was_dragging {
                shell.request_redraw();
            }
            return;
        }

        match event {
            Event::Mouse(mouse::Event::ButtonPressed(mouse::Button::Left))
            | Event::Touch(touch::Event::FingerPressed { .. }) => {
                if let Some(cursor_position) = cursor.position_over(track) {
                    let current_progress = self.progress(state, Instant::now());

                    // Classic: did the press land on the handle itself? The
                    // handle-less styles always take a track press.
                    let clicked_on_handle = self.style.has_grab_handle() && {
                        let handle_x = track.x + current_progress * (track.width - HANDLE_SIZE);
                        cursor_position.x >= handle_x && cursor_position.x <= handle_x + HANDLE_SIZE
                    };

                    if clicked_on_handle {
                        // Start dragging from current position
                        state.is_dragging = true;
                        state.drag_play = self.playhead.play;
                        state.pressed_place = None;
                        state.drag_progress = current_progress;
                        shell.capture_event();
                        shell.request_redraw();
                    } else {
                        // Clicked on track - immediately seek to clicked position
                        let seek_pos = self.locate(cursor_position.x, track);
                        state.drag_progress = (seek_pos / self.duration).clamp(0.0, 1.0);
                        // The handle-less styles have nothing to grab, so a
                        // track press also begins a drag — click-and-drag
                        // scrub from anywhere along the bar.
                        if !self.style.has_grab_handle() {
                            state.is_dragging = true;
                            state.drag_play = self.playhead.play;
                            state.click_at = Some(cursor_position.x);
                            state.pressed_place = Some(state.drag_progress);
                        }
                        shell.publish((self.on_seek)(seek_pos));
                        shell.capture_event();
                        shell.request_redraw();
                    }
                }
            }
            Event::Mouse(mouse::Event::ButtonReleased(mouse::Button::Left))
            | Event::Touch(touch::Event::FingerLifted { .. } | touch::Event::FingerLost { .. })
                if state.is_dragging =>
            {
                state.is_dragging = false;
                if state.click_at.take().is_some() {
                    // The press sent this place. Sent again now, a click at
                    // the bar's end, whose press ended the song, could end
                    // the next one too.
                    shell.request_redraw();
                } else {
                    // C++ pattern: ONLY seek to final position when user releases after drag
                    // This prevents seek spam during dragging
                    let seek_pos = state.drag_progress * self.duration;
                    shell.publish((self.on_seek)(seek_pos));
                }
            }
            Event::Mouse(mouse::Event::CursorMoved { .. })
            | Event::Touch(touch::Event::FingerMoved { .. }) => {
                if state.is_dragging
                    && let Some(Point { x, .. }) = cursor.position()
                {
                    if state
                        .click_at
                        .is_none_or(|pressed| (x - pressed).abs() > CLICK_SLOP)
                    {
                        state.click_at = None;
                        // C++ pattern: Update visual position ONLY, don't seek during drag
                        // This ensures smooth handle movement without audio interruption
                        state.drag_progress = self.fraction_at(x, track);
                        // Request redraw to show updated handle position
                        shell.request_redraw();
                    }
                    shell.capture_event();
                }
                // The handle-less styles preview the hovered time. Redraw only
                // when the hovered point changes.
                if !self.style.has_grab_handle() {
                    let hover = cursor
                        .position_over(track)
                        .map(|p| self.fraction_at(p.x, track));
                    if hover != state.hover {
                        state.hover = hover;
                        shell.request_redraw();
                    }
                }
            }
            Event::Mouse(mouse::Event::CursorLeft) if state.hover.take().is_some() => {
                shell.request_redraw();
            }
            // A bar that moves under a pointer at rest (the lifted bar or the
            // Now Playing card sliding in or out, Theater's bar) sees no
            // cursor move: the hover is re-read against where the track is
            // drawn this frame, or the time tooltip stays wherever the last
            // move left it (over the card's volume slider, say). The frame
            // draws after this update, so no redraw is asked for.
            Event::Window(iced::window::Event::RedrawRequested(_))
                if !self.style.has_grab_handle() =>
            {
                state.hover = cursor
                    .position_over(track)
                    .map(|p| self.fraction_at(p.x, track));
            }
            _ => {}
        }
    }

    fn draw(
        &self,
        tree: &widget::Tree,
        renderer: &mut iced::Renderer,
        _theme: &Theme,
        _style: &renderer::Style,
        layout: Layout,
        _cursor: mouse::Cursor,
        _viewport: &Rectangle,
    ) {
        let state = tree.state.downcast_ref::<State>();
        let bounds = layout.bounds();
        let track = self.track(&state.caps, bounds);

        let progress = self.progress(state, Instant::now());
        // While dragging, the fill already follows the cursor; the preview is
        // for hovering only.
        let hover = if state.is_dragging || !self.interactive {
            None
        } else {
            state.hover
        };

        match self.drawn_style() {
            SeekbarStyle::Classic => self.draw_classic(renderer, track, progress),
            SeekbarStyle::Line => {
                let active = state.is_dragging || hover.is_some();
                self.draw_line(renderer, track, progress, active, 1.0);
            }
            SeekbarStyle::Capsule => self.draw_capsule(renderer, track, progress, hover),
            SeekbarStyle::Cells => draw_cells(
                renderer,
                track,
                progress,
                hover,
                self.played_colour(),
                self.unplayed,
            ),
            SeekbarStyle::Waveform => {
                let fade = state.waveform_since.as_ref().map_or(1.0, |(_, since)| {
                    (since.elapsed().as_secs_f32() / WAVE_FADE_SECS).min(1.0)
                });
                if fade < 1.0 {
                    self.draw_line(renderer, track, progress, false, 1.0 - fade);
                }
                if let Some(waveform) = &self.waveform {
                    draw_waveform(
                        renderer,
                        track,
                        progress,
                        hover,
                        waveform,
                        fade,
                        (self.played_colour(), self.unplayed),
                    );
                }
            }
        }

        if self.has_outside_caps()
            && let Some((left, right)) = &self.time_labels
        {
            draw_outside_caps(renderer, bounds, left, right);
        }

        // Tooltip is drawn via overlay() for proper z-ordering
    }

    fn mouse_interaction(
        &self,
        tree: &widget::Tree,
        layout: Layout,
        cursor: mouse::Cursor,
        _viewport: &Rectangle,
        _renderer: &iced::Renderer,
    ) -> mouse::Interaction {
        if !self.interactive {
            return mouse::Interaction::default();
        }

        let state = tree.state.downcast_ref::<State>();

        if state.is_dragging {
            mouse::Interaction::Grabbing
        } else if cursor.is_over(self.track(&state.caps, layout.bounds())) {
            mouse::Interaction::Grab
        } else {
            mouse::Interaction::default()
        }
    }

    fn overlay<'b>(
        &'b mut self,
        tree: &'b mut widget::Tree,
        layout: Layout,
        _renderer: &iced::Renderer,
        _viewport: &Rectangle,
        translation: Vector,
        _window: Size,
    ) -> Vec<iced::advanced::overlay::Element<'b, Message, Theme, iced::Renderer>> {
        self.tooltip(tree.state.downcast_ref(), layout.bounds() + translation)
            .map(|tooltip| iced::advanced::overlay::Element::new(Box::new(tooltip)))
            .into_iter()
            .collect()
    }
}

impl<Message> ProgressBar<'_, Message> {
    /// The time over the bar at `bounds` (window coordinates): the dragged one
    /// while dragging, the hovered one for the handle-less styles.
    fn tooltip(&self, state: &State, bounds: Rectangle) -> Option<TooltipOverlay> {
        let fraction = if state.is_dragging {
            Some(state.drag_progress)
        } else if self.interactive && !self.style.has_grab_handle() {
            state.hover
        } else {
            None
        }?;

        let track = self.track(&state.caps, bounds);
        let center_x = if self.style.has_grab_handle() {
            track.x + fraction * (track.width - HANDLE_SIZE) + HANDLE_SIZE / 2.0
        } else {
            track.x + fraction * track.width
        };
        Some(TooltipOverlay::new(
            center_x,
            bounds.y,
            fraction,
            self.duration,
        ))
    }

    /// Classic: the 6 px track, its fill, and the 14 px handle.
    fn draw_classic(&self, renderer: &mut iced::Renderer, track: Rectangle, progress: f32) {
        use iced::advanced::Renderer;

        let effective_width = track.width - HANDLE_SIZE;
        let handle_x = track.x + progress * effective_width;
        let track_y = track.y + (track.height - TRACK_THICKNESS) / 2.0;
        // `ui_radius_pill_player()` returns `0.0.into()` in flat mode and the
        // pill radius in rounded mode — no separate ladder needed.
        let radius = crate::theme::ui_radius_pill_player();

        renderer.fill_quad(
            renderer::Quad {
                bounds: Rectangle {
                    x: track.x,
                    y: track_y,
                    width: track.width,
                    height: TRACK_THICKNESS,
                },
                border: iced::Border {
                    radius,
                    ..Default::default()
                },
                ..Default::default()
            },
            unplayed_colour(SeekbarStyle::Classic, self.unplayed),
        );

        // The fill runs to the handle center.
        let fill_width = (handle_x - track.x + HANDLE_SIZE / 2.0).clamp(0.0, track.width);
        if fill_width > 0.0 {
            renderer.fill_quad(
                renderer::Quad {
                    bounds: Rectangle {
                        x: track.x,
                        y: track_y,
                        width: fill_width,
                        height: TRACK_THICKNESS,
                    },
                    border: iced::Border {
                        radius,
                        ..Default::default()
                    },
                    ..Default::default()
                },
                self.played_colour(),
            );
        }

        if !self.hide_handle {
            draw_handle(
                renderer,
                track,
                Rectangle {
                    x: handle_x,
                    y: track.y + (track.height - HANDLE_SIZE) / 2.0,
                    width: HANDLE_SIZE,
                    height: HANDLE_SIZE,
                },
                self.played_colour(),
            );
        }
    }

    /// Line: the thin track and its fill, thickened with the handle shown at
    /// the playhead while `active` (hovered or dragging). `alpha` fades the
    /// whole look out under an arriving waveform.
    fn draw_line(
        &self,
        renderer: &mut iced::Renderer,
        track: Rectangle,
        progress: f32,
        active: bool,
        alpha: f32,
    ) {
        use iced::advanced::Renderer;

        let thickness = if active {
            LINE_THICKNESS_ACTIVE
        } else {
            LINE_THICKNESS
        };
        let y = track.y + (track.height - thickness) / 2.0;
        let radius = crate::theme::ui_radius_pill_player();
        renderer.fill_quad(
            renderer::Quad {
                bounds: Rectangle {
                    x: track.x,
                    y,
                    width: track.width,
                    height: thickness,
                },
                border: iced::Border {
                    radius,
                    ..Default::default()
                },
                ..Default::default()
            },
            with_alpha(unplayed_colour(SeekbarStyle::Line, self.unplayed), alpha),
        );
        let fill_width = (progress * track.width).clamp(0.0, track.width);
        if fill_width > 0.0 {
            renderer.fill_quad(
                renderer::Quad {
                    bounds: Rectangle {
                        x: track.x,
                        y,
                        width: fill_width,
                        height: thickness,
                    },
                    border: iced::Border {
                        radius,
                        ..Default::default()
                    },
                    ..Default::default()
                },
                with_alpha(self.played_colour(), alpha),
            );
        }
        if active && !self.hide_handle && self.interactive && track.width > LINE_HANDLE_SIZE {
            let x = (track.x + fill_width - LINE_HANDLE_SIZE / 2.0)
                .clamp(track.x, track.x + track.width - LINE_HANDLE_SIZE);
            draw_handle(
                renderer,
                track,
                Rectangle {
                    x,
                    y: track.y + (track.height - LINE_HANDLE_SIZE) / 2.0,
                    width: LINE_HANDLE_SIZE,
                    height: LINE_HANDLE_SIZE,
                },
                self.played_colour(),
            );
        }
    }

    /// Capsule: the full-height block, its fill, the hover marker, and the
    /// times inside.
    fn draw_capsule(
        &self,
        renderer: &mut iced::Renderer,
        track: Rectangle,
        progress: f32,
        hover: Option<f32>,
    ) {
        use iced::advanced::Renderer;

        // Always square, so the block reads as one connected element even in
        // rounded mode. The darker `bg0` track sets it apart from the bar.
        renderer.fill_quad(
            renderer::Quad {
                bounds: track,
                ..Default::default()
            },
            unplayed_colour(SeekbarStyle::Capsule, self.unplayed),
        );
        let fill_width = (progress * track.width).clamp(0.0, track.width);
        if fill_width > 0.0 {
            renderer.fill_quad(
                renderer::Quad {
                    bounds: Rectangle {
                        width: fill_width,
                        ..track
                    },
                    ..Default::default()
                },
                self.played_colour(),
            );
        }

        // Hover marker: ink that contrasts with whichever side it lands on.
        // Skipped on a block too narrow to hold it (the clamp below needs it).
        if let Some(h) = hover
            && track.width >= HOVER_MARKER_WIDTH
        {
            let x = track.x + h * track.width;
            let ink = if x < track.x + fill_width {
                self.on_played()
            } else {
                crate::theme::fg0()
            };
            renderer.fill_quad(
                renderer::Quad {
                    bounds: Rectangle {
                        x: (x - HOVER_MARKER_WIDTH / 2.0)
                            .clamp(track.x, track.x + track.width - HOVER_MARKER_WIDTH),
                        width: HOVER_MARKER_WIDTH,
                        ..track
                    },
                    ..Default::default()
                },
                ink,
            );
        }

        // Color-aware overlaid end-cap labels. Each cap is painted twice —
        // clipped to the fill region (dark text over the bright fill) and the
        // track region (light text over the dark track) — so it stays legible
        // and flips color exactly at the fill edge. The codec / bitrate is
        // underpainted at a dimmer opacity (the full string), then the bare
        // time is repainted opaque over the same outer-edge anchor so only the
        // time pops.
        let Some((left, right)) = &self.time_labels else {
            return;
        };
        let on_fill = self.on_played();
        let on_track = crate::theme::fg1();
        let fill_clip = Rectangle {
            width: fill_width,
            ..track
        };
        let track_clip = Rectangle {
            x: track.x + fill_width,
            width: (track.width - fill_width).max(0.0),
            ..track
        };
        let cy = track.center_y();
        let left_pos = Point::new(track.x + CAP_PAD, cy);
        let right_pos = Point::new(track.x + track.width - CAP_PAD, cy);

        let mut paint =
            |content: &str, align_x: text::Alignment, pos: Point, fill_c: Color, track_c: Color| {
                for (clip, color) in [(fill_clip, fill_c), (track_clip, track_c)] {
                    renderer.fill_text(
                        cap_text(content.to_owned(), track.size(), align_x),
                        pos,
                        color,
                        clip,
                    );
                }
            };
        for (cap, align_x, pos) in [
            (left, text::Alignment::Left, left_pos),
            (right, text::Alignment::Right, right_pos),
        ] {
            if cap.has_meta() {
                paint(
                    &cap.full,
                    align_x,
                    pos,
                    with_alpha(on_fill, META_ALPHA),
                    with_alpha(on_track, META_ALPHA),
                );
            }
            paint(&cap.time, align_x, pos, on_fill, on_track);
        }
    }
}

/// The square (flat) / pill (rounded) handle with its 1 px border, on its own
/// layer so it draws above neighboring quads.
fn draw_handle(renderer: &mut iced::Renderer, clip: Rectangle, handle: Rectangle, color: Color) {
    use iced::advanced::Renderer;

    renderer.with_layer(clip, |renderer| {
        renderer.fill_quad(
            renderer::Quad {
                bounds: handle,
                border: iced::Border {
                    color: crate::theme::bg0_hard(),
                    width: 1.0,
                    radius: crate::theme::ui_radius_pill_player(),
                },
                ..Default::default()
            },
            color,
        );
    });
}

/// Cells: played cells in `accent_fill()`, the playhead's cell lifted toward
/// the foreground, the hovered range washed.
fn draw_cells(
    renderer: &mut iced::Renderer,
    track: Rectangle,
    progress: f32,
    hover: Option<f32>,
    played: Color,
    unplayed: Option<Color>,
) {
    use iced::advanced::Renderer;

    let n = cell_count(track.width);
    let cell_width = (track.width - CELL_GAP * (n - 1) as f32) / n as f32;
    if cell_width <= 0.0 {
        return;
    }
    let height = CELL_HEIGHT.min(track.height - 4.0).max(2.0);
    let y = track.y + (track.height - height) / 2.0;
    let index_at = |fraction: f32| ((fraction * n as f32) as usize).min(n - 1);
    let playhead = index_at(progress);
    let hovered = hover.map(index_at);

    let track_color = unplayed_colour(SeekbarStyle::Cells, unplayed);
    let colors = |role: CellRole| match role {
        CellRole::Playhead => crate::theme::toward_foreground(played, PLAYHEAD_LIFT),
        CellRole::Played => played,
        CellRole::PlayedHovered => crate::theme::toward_foreground(played, HOVER_LIFT),
        CellRole::Unplayed => track_color,
        CellRole::UnplayedHovered => {
            crate::theme::toward_foreground(track_color, UNPLAYED_HOVER_LIFT)
        }
    };
    let radius = cell_radius();
    for i in 0..n {
        renderer.fill_quad(
            renderer::Quad {
                bounds: Rectangle {
                    x: track.x + i as f32 * (cell_width + CELL_GAP),
                    y,
                    width: cell_width,
                    height,
                },
                border: iced::Border {
                    radius,
                    ..Default::default()
                },
                ..Default::default()
            },
            colors(cell_role(i, playhead, hovered)),
        );
    }
}

/// The unplayed part's colour in `style`: the bar's own `unplayed` where one
/// is given (the Now Playing card's ink, `ProgressBar::unplayed`), else the
/// style's theme colour. Every style reads it here, so none can skip the
/// card's ink (the Capsule did: a dark theme block on a tinted card).
fn unplayed_colour(style: SeekbarStyle, unplayed: Option<Color>) -> Color {
    unplayed.unwrap_or_else(match style {
        SeekbarStyle::Classic | SeekbarStyle::Line | SeekbarStyle::Cells => crate::theme::bg2,
        // The darker block sets the Capsule apart from the bar.
        SeekbarStyle::Capsule => crate::theme::bg0,
        SeekbarStyle::Waveform => crate::theme::fg4,
    })
}

/// Waveform: one bar per [`WAVE_PITCH`], played bars in `accent_fill()` (the
/// bar under the playhead split at it), the hovered range lifted, all at
/// `alpha` while fading in.
fn draw_waveform(
    renderer: &mut iced::Renderer,
    track: Rectangle,
    progress: f32,
    hover: Option<f32>,
    waveform: &Waveform,
    alpha: f32,
    (played, unplayed): (Color, Option<Color>),
) {
    use iced::advanced::Renderer;

    let n = wave_bar_count(track.width);
    let bar_width = (track.width - WAVE_GAP * (n - 1) as f32) / n as f32;
    if bar_width <= 0.0 {
        return;
    }
    let available = (track.height - 2.0 * WAVE_INSET).max(2.0);
    let center_y = track.center_y();
    let fill_x = track.x + progress * track.width;
    let radius = cell_radius();

    let played_hovered = crate::theme::toward_foreground(played, HOVER_LIFT);
    let unplayed = unplayed_colour(SeekbarStyle::Waveform, unplayed);
    let unplayed_hovered = crate::theme::fg2();

    let mut quad = |x: f32, width: f32, height: f32, color: Color| {
        renderer.fill_quad(
            renderer::Quad {
                bounds: Rectangle {
                    x,
                    y: center_y - height / 2.0,
                    width,
                    height,
                },
                border: iced::Border {
                    radius,
                    ..Default::default()
                },
                ..Default::default()
            },
            with_alpha(color, alpha),
        );
    };
    for (i, column) in waveform.columns(n).into_iter().enumerate() {
        let x = track.x + i as f32 * (bar_width + WAVE_GAP);
        let height = (column * available).max(2.0);
        let center = (i as f32 + 0.5) / n as f32;
        let hovered = in_hover_range(center, progress, hover);
        let (played_c, unplayed_c) = if hovered {
            (played_hovered, unplayed_hovered)
        } else {
            (played, unplayed)
        };
        if fill_x >= x + bar_width {
            quad(x, bar_width, height, played_c);
        } else if fill_x <= x {
            quad(x, bar_width, height, unplayed_c);
        } else {
            // The playhead's bar: played to the fill edge, unplayed after.
            quad(x, fill_x - x, height, played_c);
            quad(fill_x, x + bar_width - fill_x, height, unplayed_c);
        }
    }
}

/// The times beside the track: the elapsed time at the left edge with its
/// codec trailing, the bitrate leading the duration at the right edge. The
/// codec / bitrate underpaint dimmer, then the bare time repaints at full ink.
fn draw_outside_caps(
    renderer: &mut iced::Renderer,
    bounds: Rectangle,
    left: &CapLabel,
    right: &CapLabel,
) {
    let time_ink = crate::theme::legible_strip_text(crate::theme::fg1(), crate::theme::bg0_hard());
    let meta_ink = crate::theme::legible_strip_text(crate::theme::fg3(), crate::theme::bg0_hard());
    let cy = bounds.center_y();
    for (cap, align_x, x) in [
        (left, text::Alignment::Left, bounds.x + CAP_PAD),
        (
            right,
            text::Alignment::Right,
            bounds.x + bounds.width - CAP_PAD,
        ),
    ] {
        let pos = Point::new(x, cy);
        if cap.has_meta() {
            renderer.fill_text(
                cap_text(cap.full.clone(), bounds.size(), align_x),
                pos,
                meta_ink,
                bounds,
            );
        }
        renderer.fill_text(
            cap_text(cap.time.clone(), bounds.size(), align_x),
            pos,
            time_ink,
            bounds,
        );
    }
}

/// Overlay for the seek time tooltip — renders on top of all other widgets.
///
/// Flat design: 1 px `theme::border()` outline on `theme::bg0_hard()` background;
/// no 3D bevel. A small downward arrow points at the seek point.
struct TooltipOverlay {
    /// The tooltip body plus the arrow under it, in window coordinates.
    bounds: Rectangle,
    drag_progress: f32,
    duration: f32,
}

// Tooltip dimensions
const TOOLTIP_HEIGHT: f32 = 20.0;
const TOOLTIP_WIDTH: f32 = 44.0;
const TOOLTIP_ARROW_SIZE: f32 = 6.0;
const TOOLTIP_GAP: f32 = 2.0;

impl TooltipOverlay {
    /// A tooltip centered on `center_x` (window coordinates), floating just
    /// above the bar's top edge `bounds_y`.
    fn new(center_x: f32, bounds_y: f32, drag_progress: f32, duration: f32) -> Self {
        let tooltip_x = center_x - TOOLTIP_WIDTH / 2.0;
        let tooltip_y = bounds_y - TOOLTIP_HEIGHT - TOOLTIP_ARROW_SIZE - TOOLTIP_GAP;

        Self {
            bounds: Rectangle::new(
                Point::new(tooltip_x, tooltip_y),
                Size::new(TOOLTIP_WIDTH, TOOLTIP_HEIGHT + TOOLTIP_ARROW_SIZE),
            ),
            drag_progress,
            duration,
        }
    }

    /// The time being seeked to, as `m:ss`.
    fn time_text(&self) -> String {
        let seek_time = self.drag_progress * self.duration;
        let seek_minutes = (seek_time / 60.0) as u32;
        let seek_seconds = (seek_time % 60.0) as u32;
        format!("{seek_minutes}:{seek_seconds:02}")
    }
}

impl<Message> iced::advanced::overlay::Overlay<Message, Theme, iced::Renderer> for TooltipOverlay {
    fn draw(
        &self,
        renderer: &mut iced::Renderer,
        _theme: &Theme,
        _style: &renderer::Style,
        _cursor: mouse::Cursor,
    ) {
        use iced::advanced::Renderer;

        let bounds = self.bounds;
        let tooltip_height = TOOLTIP_HEIGHT;
        let tooltip_width = TOOLTIP_WIDTH;
        let tooltip_arrow_size = TOOLTIP_ARROW_SIZE;

        let tooltip_x = bounds.x;
        let tooltip_y = bounds.y;

        let time_text = self.time_text();

        use crate::theme;
        let tooltip_bg = theme::bg0_hard();
        let tooltip_border = theme::border();
        let tooltip_text_color = theme::fg1();
        // `ui_radius_sm()` returns `0.0.into()` in flat mode.
        let radius = crate::theme::ui_radius_sm_player();

        // Arrow pointing down toward the seek point. Drawn as a small filled
        // square tucked below the tooltip body — keeps the visual link without
        // needing a triangle primitive.
        let arrow_x = tooltip_x + tooltip_width / 2.0 - tooltip_arrow_size / 2.0;
        let arrow_y = tooltip_y + tooltip_height;

        // The tooltip draws in its own layer, above the widgets under it.
        renderer.with_layer(bounds, |renderer| {
            renderer.fill_quad(
                renderer::Quad {
                    bounds: Rectangle {
                        x: arrow_x,
                        y: arrow_y,
                        width: tooltip_arrow_size,
                        height: tooltip_arrow_size / 2.0,
                    },
                    ..Default::default()
                },
                tooltip_bg,
            );

            // Tooltip body — flat fill with 1 px border.
            renderer.fill_quad(
                renderer::Quad {
                    bounds: Rectangle {
                        x: tooltip_x,
                        y: tooltip_y,
                        width: tooltip_width,
                        height: tooltip_height,
                    },
                    border: iced::Border {
                        color: tooltip_border,
                        width: 1.0,
                        radius,
                    },
                    shadow: Shadow::default(),
                    ..Default::default()
                },
                tooltip_bg,
            );

            // Draw the time text centered in tooltip
            let tooltip_bounds = Rectangle {
                x: tooltip_x,
                y: tooltip_y,
                width: tooltip_width,
                height: tooltip_height,
            };

            renderer.fill_text(
                Text {
                    content: time_text,
                    bounds: tooltip_bounds.size(),
                    size: Pixels(12.0),
                    line_height: crate::theme::UI_LINE_HEIGHT,
                    font: crate::theme::ui_font(),
                    align_x: text::Alignment::Center,
                    align_y: alignment::Vertical::Center,
                    shaping: Shaping::default(),
                    wrapping: text::Wrapping::default(),
                    ellipsis: text::Ellipsis::default(),
                    hint_factor: Some(1.0),
                },
                tooltip_bounds.center(),
                tooltip_text_color,
                Rectangle::with_size(Size::INFINITE),
            );
        });
    }
}

/// Helper function to create a progress bar
pub(crate) fn progress_bar<'a, Message: Clone + 'a>(
    playhead: Playhead,
    duration: f32,
    on_seek: impl Fn(f32) -> Message + 'a,
) -> ProgressBar<'a, Message> {
    ProgressBar::new(playhead, duration, on_seek)
}

#[cfg(test)]
mod tests {
    /// Every style draws its unplayed part in the bar's own colour where one
    /// is given: the Now Playing card's ink, on every seek style.
    #[test]
    fn every_style_takes_the_given_unplayed_colour() {
        use iced::Color;

        use super::{SeekbarStyle, unplayed_colour};
        let ink = Color::from_rgba(0.1, 0.2, 0.3, 0.4);
        for style in [
            SeekbarStyle::Classic,
            SeekbarStyle::Line,
            SeekbarStyle::Capsule,
            SeekbarStyle::Cells,
            SeekbarStyle::Waveform,
        ] {
            assert_eq!(unplayed_colour(style, Some(ink)), ink, "{style:?}");
        }
    }

    #[test]
    fn the_playing_fill_redraws_per_half_pixel_within_bounds() {
        use std::time::Duration;

        // 180 s over 600 px: 0.15 s per half pixel.
        assert_eq!(
            super::progress_frame(600.0, 180.0),
            Duration::from_secs_f32(0.15)
        );
        // A short track on a wide bar is capped at ~60 fps.
        assert_eq!(
            super::progress_frame(2000.0, 10.0),
            super::PROGRESS_FRAME_MIN
        );
        // A long track on a narrow bar still redraws four times a second.
        assert_eq!(
            super::progress_frame(100.0, 3600.0),
            super::PROGRESS_FRAME_MAX
        );
        assert_eq!(super::progress_frame(0.0, 180.0), super::PROGRESS_FRAME_MAX);
    }

    use super::*;

    fn at(secs: f32, motion: Motion) -> Playhead {
        Playhead {
            secs,
            motion,
            play: PlayId::default(),
        }
    }

    fn bar(duration: f32, style: SeekbarStyle) -> ProgressBar<'static, ()> {
        ProgressBar::new(at(0.0, Motion::Resting), duration, |_| ()).style(style)
    }

    fn bounds(width: f32) -> Rectangle {
        Rectangle {
            x: 0.0,
            y: 0.0,
            width,
            height: 20.0,
        }
    }

    /// The pointer three quarters along a song of 3:20 reads 2:30, over the
    /// place it points at. A bar with a handle shows a time while it is
    /// dragged only.
    #[tokio::test]
    async fn the_tooltip_names_the_time_under_the_pointer() {
        let renderer = crate::test_helpers::software_renderer().await;
        let room = Size::new(400.0, 20.0);
        let tooltip = |style| {
            let mut bar = bar(200.0, style);
            let mut tree = widget::Tree::new::<(), Theme, iced::Renderer>(&bar);
            let limits = layout::Limits::new(Size::ZERO, room);
            Widget::<(), Theme, iced::Renderer>::layout(&mut bar, &mut tree, &renderer, &limits);
            let position = Point::new(300.0, 10.0);
            let laid_out = Layout::new(tree.size);
            crate::test_helpers::answer(|shell| {
                bar.update(
                    &mut tree,
                    &Event::Mouse(mouse::Event::CursorMoved { position }),
                    laid_out,
                    mouse::Cursor::Available(position),
                    &renderer,
                    shell,
                    &Rectangle::with_size(room),
                );
            });
            bar.tooltip(tree.state.downcast_ref(), Rectangle::with_size(room))
                .map(|tooltip| (tooltip.time_text(), tooltip.bounds.center_x()))
        };
        assert_eq!(
            tooltip(SeekbarStyle::Line),
            Some(("2:30".to_string(), 300.0))
        );
        assert_eq!(tooltip(SeekbarStyle::Classic), None);
    }

    /// The handle-less styles seek across the FULL width — the edges map to
    /// the track ends with no handle inset, so click/drag-to-seek lands
    /// accurately.
    #[test]
    fn handleless_locate_maps_full_width_edges_to_ends() {
        for style in [
            SeekbarStyle::Line,
            SeekbarStyle::Capsule,
            SeekbarStyle::Cells,
            SeekbarStyle::Waveform,
        ] {
            let b = bar(100.0, style);
            assert_eq!(b.locate(0.0, bounds(100.0)), 0.0, "{style:?}");
            assert_eq!(b.locate(50.0, bounds(100.0)), 50.0, "{style:?}");
            assert_eq!(b.locate(100.0, bounds(100.0)), 100.0, "{style:?}");
        }
    }

    /// Classic reserves `HANDLE_SIZE`; the cursor at the handle's leftmost
    /// center (x = HANDLE_SIZE/2) maps to the start. Guards against a future
    /// refactor leaking the handle offset into the handle-less styles.
    #[test]
    fn classic_locate_insets_by_half_handle() {
        let b = bar(100.0, SeekbarStyle::Classic);
        assert_eq!(b.locate(HANDLE_SIZE / 2.0, bounds(100.0)), 0.0);
    }

    /// With the times beside the track, seeking maps the span between them,
    /// not the whole widget.
    #[test]
    fn outside_caps_narrow_the_seekable_track() {
        let b = bar(100.0, SeekbarStyle::Line)
            .time_labels(CapLabel::time_only("0:00"), CapLabel::time_only("1:40"));
        let caps = CapWidths {
            key: Default::default(),
            font: None,
            left: 30.0,
            right: 30.0,
        };
        let track = b.track(&caps, bounds(200.0));
        assert_eq!(track.x, CAP_PAD + 30.0 + CAP_GAP);
        assert_eq!(track.width, 200.0 - 2.0 * (CAP_PAD + 30.0 + CAP_GAP));
        assert_eq!(b.locate(track.x, track), 0.0);
        assert_eq!(b.locate(track.x + track.width, track), 100.0);
        // A Capsule draws its times inside, so its track is the whole bar.
        let capsule = bar(100.0, SeekbarStyle::Capsule)
            .time_labels(CapLabel::time_only("0:00"), CapLabel::time_only("1:40"));
        assert_eq!(capsule.track(&caps, bounds(200.0)), bounds(200.0));
    }

    #[test]
    fn waveform_without_an_envelope_draws_line() {
        assert_eq!(
            bar(100.0, SeekbarStyle::Waveform).drawn_style(),
            SeekbarStyle::Line
        );
        let wf = Arc::new(Waveform::new(vec![1], vec![1]).expect("waveform"));
        assert_eq!(
            bar(100.0, SeekbarStyle::Waveform)
                .waveform(Some(wf))
                .drawn_style(),
            SeekbarStyle::Waveform
        );
    }

    /// The left cap is measured against the widest time it can show, so its
    /// width (and the track's left edge) holds while the elapsed time ticks.
    #[test]
    fn widest_time_template_covers_the_duration() {
        assert_eq!(widest_time_template("0:44", "15:39"), "00:00");
        assert_eq!(widest_time_template("9:59", "4:12"), "0:00");
        // Radio: the elapsed time outgrows the placeholder duration.
        assert_eq!(widest_time_template("125:03", "--:--"), "000:00");
    }

    /// The right cap's live bitrate moves every second; its template holds
    /// the width for any bitrate under 10 000 kbps.
    #[test]
    fn padded_digit_template_holds_the_bitrate_width() {
        assert_eq!(padded_digit_template("957kbps · "), "0000kbps · ");
        assert_eq!(padded_digit_template("1411kbps · "), "0000kbps · ");
        assert_eq!(padded_digit_template("12345kbps · "), "00000kbps · ");
        assert_eq!(padded_digit_template("no digits"), "no digits");
    }

    #[test]
    fn cell_roles_follow_the_playhead_and_hover() {
        use CellRole::*;
        let roles =
            |hovered| -> Vec<CellRole> { (0..6).map(|i| cell_role(i, 2, hovered)).collect() };
        assert_eq!(
            roles(None),
            [Played, Played, Playhead, Unplayed, Unplayed, Unplayed]
        );
        // Hovering ahead washes the unplayed cells up to the cursor.
        assert_eq!(
            roles(Some(4)),
            [
                Played,
                Played,
                Playhead,
                UnplayedHovered,
                UnplayedHovered,
                Unplayed
            ]
        );
        // Hovering behind lifts the played cells back to the cursor.
        assert_eq!(
            roles(Some(1)),
            [
                Played,
                PlayedHovered,
                Playhead,
                Unplayed,
                Unplayed,
                Unplayed
            ]
        );
    }

    #[test]
    fn hover_range_spans_playhead_to_cursor_either_way() {
        assert!(in_hover_range(0.6, 0.5, Some(0.7)));
        assert!(!in_hover_range(0.8, 0.5, Some(0.7)));
        assert!(in_hover_range(0.4, 0.5, Some(0.3)));
        assert!(!in_hover_range(0.2, 0.5, Some(0.3)));
        assert!(!in_hover_range(0.6, 0.5, None));
    }

    #[test]
    fn narrow_tracks_draw_fewer_wider_cells() {
        assert_eq!(cell_count(2000.0), CELL_COUNT);
        let n = cell_count(100.0);
        assert!(n < CELL_COUNT);
        let width = (100.0 - CELL_GAP * (n - 1) as f32) / n as f32;
        assert!(width >= MIN_CELL_WIDTH);
        assert_eq!(cell_count(0.0), 1);
    }

    #[test]
    fn cap_label_has_meta_distinguishes_time_only() {
        assert!(!CapLabel::time_only("3:40").has_meta());
        assert!(CapLabel::new("3:40 · FLAC 44.1kHz", "3:40").has_meta());
    }

    /// Where a fill told `told` at zero, and then each `(seconds, playhead)`
    /// in turn, stands at `read`.
    fn fill_after(told: Playhead, then: &[(f32, Playhead)], read: f32) -> f32 {
        let start = Instant::now();
        let after = |secs| start + Duration::from_secs_f32(secs);
        let mut clock = FillClock::new(told, start);
        for (secs, told) in then {
            clock.follow(*told, after(*secs));
        }
        clock.read(after(read))
    }

    fn close(a: f32, b: f32) -> bool {
        (a - b).abs() < 0.001
    }

    #[test]
    fn the_fill_runs_on_between_two_seconds() {
        use Motion::Running;
        let from_ten = at(10.0, Running);
        assert!(close(fill_after(from_ten, &[], 0.4), 10.4));
        // The same second told again (nine ticks in ten) changes nothing.
        let again = [(0.1, from_ten), (0.2, from_ten)];
        assert!(close(fill_after(from_ten, &again, 0.4), 10.4));
        // The next one takes over.
        let next = [(1.05, at(11.0, Running))];
        assert!(close(fill_after(from_ten, &next, 1.25), 11.2));
    }

    /// A seek that waits for the server takes seconds. The fill rests at its
    /// target and runs on from there, however long that took.
    #[test]
    fn a_seeking_fill_rests_and_runs_on_from_its_landing() {
        use Motion::{Running, Seeking};
        let ten = at(10.0, Running);
        let out = (0.6, at(42.3, Seeking));
        assert_eq!(fill_after(ten, &[out], 0.6), 42.3);
        assert_eq!(fill_after(ten, &[out], 4.0), 42.3);
        let landed = (4.0, at(42.3, Running));
        assert!(close(fill_after(ten, &[out, landed], 4.2), 42.5));
        // The place the app named last, asked for again: the fill had run on.
        let same = (0.6, at(10.0, Seeking));
        assert_eq!(fill_after(ten, &[same], 0.7), 10.0);
        // Within a hair of it, too.
        let near = (0.6, at(10.005, Seeking));
        assert_eq!(fill_after(ten, &[near], 0.7), 10.005);
    }

    /// The app's clock names every second as it begins, so a fill past the
    /// next one is ahead of the music: a stream that ran dry, the output
    /// starting up after a seek. It waits there and never steps back.
    #[test]
    fn a_fill_waits_for_the_next_second_to_begin() {
        use Motion::Running;
        assert_eq!(fill_after(at(10.0, Running), &[], 3.0), 11.0);
        assert_eq!(fill_after(at(42.3, Running), &[], 3.0), 43.0);
    }

    /// Paused at 10.6 the fill stays there, and a Play an hour later goes on
    /// from there.
    #[test]
    fn a_pause_holds_the_fill_where_it_got_to() {
        use Motion::{Resting, Running};
        let ten = at(10.0, Running);
        let paused = (0.6, at(10.0, Resting));
        assert!(close(fill_after(ten, &[paused], 0.6), 10.6));
        assert!(close(fill_after(ten, &[paused], 3600.0), 10.6));
        let played = (3600.0, ten);
        assert!(close(fill_after(ten, &[paused, played], 3600.2), 10.8));
        // A stop, a new song or a seek meanwhile says where instead.
        let moved = (5.0, at(0.0, Resting));
        assert_eq!(fill_after(ten, &[paused, moved], 6.0), 0.0);
    }

    /// A seek bar 1400 px wide on a one-minute song (23 px a second), and
    /// the tree its state lives in from one view to the next.
    struct OnScreen {
        renderer: iced::Renderer,
        tree: widget::Tree,
        style: SeekbarStyle,
    }

    const WIDTH: f32 = 1400.0;
    const LENGTH: f32 = 60.0;

    impl OnScreen {
        async fn new(style: SeekbarStyle, told: Playhead) -> Self {
            let mut on_screen = Self {
                renderer: crate::test_helpers::software_renderer().await,
                tree: widget::Tree::empty(),
                style,
            };
            on_screen.view(told);
            on_screen
        }

        fn bar(&self, told: Playhead) -> ProgressBar<'static, f32> {
            ProgressBar::new(told, LENGTH, |secs| secs).style(self.style)
        }

        /// A new view, as after every update of the app.
        fn view(&mut self, told: Playhead) {
            let mut bar = self.bar(told);
            self.tree.diff(&mut bar);
            let limits = layout::Limits::new(Size::ZERO, Size::new(WIDTH, 24.0));
            bar.layout(&mut self.tree, &self.renderer, &limits);
        }

        /// Hand `event` to the bar told `told`, the pointer at `x`. Returns
        /// the seeks it asked for and whether it asked for a frame.
        fn send(&mut self, told: Playhead, event: Event, x: f32) -> (Vec<f32>, bool) {
            let mut bar = self.bar(told);
            let size = self.tree.size;
            let mut asked = false;
            let sent = crate::test_helpers::answer(|shell| {
                bar.update(
                    &mut self.tree,
                    &event,
                    Layout::new(size),
                    mouse::Cursor::Available(Point::new(x, 12.0)),
                    &self.renderer,
                    shell,
                    &Rectangle::with_size(size),
                );
                asked = shell.redraw_request() != iced::window::RedrawRequest::Wait;
            })
            .sent;
            (sent, asked)
        }

        /// Where the fill of the bar told `told` ends now, in px.
        fn fill(&self, told: Playhead) -> f32 {
            let state = self.tree.state.downcast_ref::<State>();
            self.bar(told).progress(state, Instant::now()) * WIDTH
        }
    }

    const STYLES: [SeekbarStyle; 5] = [
        SeekbarStyle::Classic,
        SeekbarStyle::Line,
        SeekbarStyle::Capsule,
        SeekbarStyle::Cells,
        SeekbarStyle::Waveform,
    ];

    fn press() -> Event {
        Event::Mouse(mouse::Event::ButtonPressed(mouse::Button::Left))
    }

    fn release() -> Event {
        Event::Mouse(mouse::Event::ButtonReleased(mouse::Button::Left))
    }

    fn moved(x: f32) -> Event {
        Event::Mouse(mouse::Event::CursorMoved {
            position: Point::new(x, 12.0),
        })
    }

    fn frame() -> Event {
        Event::Window(iced::window::Event::RedrawRequested(Instant::now()))
    }

    /// A drag from the playhead at 10 s to three quarters of the bar, let go
    /// there: the fill is where the pointer left it in every view from the
    /// release to the landing, in every style.
    #[tokio::test]
    async fn the_fill_stays_where_a_drag_let_go() {
        for style in STYLES {
            let old = at(10.0, Motion::Running);
            let mut screen = OnScreen::new(style, old).await;
            screen.send(old, press(), 10.0 / LENGTH * WIDTH);
            screen.send(old, moved(1050.0), 1050.0);
            let dragged = screen.fill(old);
            assert!((dragged - 1050.0).abs() <= HANDLE_SIZE, "{style:?}");

            let (sent, _) = screen.send(old, release(), 1050.0);
            let [target] = sent[..] else {
                panic!("{style:?}: one seek on the release, got {sent:?}");
            };
            for motion in [Motion::Seeking, Motion::Running] {
                let told = at(target, motion);
                screen.view(told);
                // Drawn before any event has reached the new view, and after.
                let first = screen.fill(told);
                screen.send(told, frame(), 1050.0);
                for shown in [first, screen.fill(told)] {
                    assert!(
                        (shown - dragged).abs() < 1.0,
                        "{style:?} {motion:?}: {dragged} px dragged, {shown} px shown"
                    );
                }
            }
        }
    }

    /// A click is one seek, sent by its press, however little the hand
    /// shakes before the release. The release once sent the same place
    /// again; for a click at the bar's end that came after the press had
    /// ended the song, and could end the next one too.
    #[tokio::test]
    async fn a_click_seeks_once() {
        for style in STYLES {
            let old = at(10.0, Motion::Running);
            let mut screen = OnScreen::new(style, old).await;

            let (sent, _) = screen.send(old, press(), WIDTH - 1.0);
            let [target] = sent[..] else {
                panic!("{style:?}: one seek on the press, got {sent:?}");
            };
            assert!((target - LENGTH).abs() < 0.1, "{style:?}: {target}");
            // The next song has started under the held button.
            let next = at(0.0, Motion::Running);
            screen.view(next);
            screen.send(next, moved(WIDTH - 3.0), WIDTH - 3.0);
            let (sent, asked) = screen.send(next, release(), WIDTH - 3.0);

            assert!(sent.is_empty(), "{style:?}: the release sent {sent:?}");
            assert!(screen.fill(next) < 24.0, "{style:?}: back with the clock");
            assert!(asked, "{style:?}: no message redraws it");
        }
    }

    /// A drag that leaves the pressed place and comes back is still a drag:
    /// its release seeks.
    #[tokio::test]
    async fn a_drag_back_to_the_pressed_place_seeks_there() {
        let old = at(10.0, Motion::Running);
        let mut screen = OnScreen::new(SeekbarStyle::Line, old).await;
        screen.send(old, press(), 700.0);
        for x in [900.0, 700.0] {
            screen.send(old, moved(x), x);
        }

        let (sent, _) = screen.send(old, release(), 700.0);

        assert_eq!(sent.len(), 1, "{sent:?}");
        assert!((sent[0] - LENGTH / 2.0).abs() < 0.1, "{sent:?}");
    }

    /// The bar told to stand at `secs` in lap `lap` of row `row`.
    fn in_play(secs: f32, row: u64, lap: u32) -> Playhead {
        Playhead {
            play: PlayId {
                row: Some(row),
                lap,
            },
            ..at(secs, Motion::Running)
        }
    }

    /// A place in a song is not a place in the next one: when the next row
    /// starts under a held bar the drag ends unsent, and the fill is back
    /// with the clock before the button is. A click at the bar's end whose
    /// press ended the song is the same drag once the hand shakes: its
    /// release ended the next song too.
    #[tokio::test]
    async fn a_drag_ends_unsent_when_the_next_row_starts() {
        let old = in_play(30.0, 1, 0);
        let next = in_play(0.0, 2, 0);
        for style in STYLES {
            // The pressed place (Classic's handle, for its drag), then where
            // the pointer goes before the next row starts, and after it.
            for (pressed, before, after) in [
                (WIDTH / 2.0, 900.0, 1000.0),
                (WIDTH - 1.0, WIDTH - 1.0, WIDTH - 4.0),
                (WIDTH - 1.0, WIDTH - 6.0, WIDTH - 9.0),
            ] {
                let case = format!("{style:?}, pressed at {pressed}");
                let mut screen = OnScreen::new(style, old).await;
                screen.send(old, press(), pressed);
                screen.send(old, moved(before), before);

                screen.view(next);
                let (_, asked) = screen.send(next, frame(), before);
                let shown = screen.fill(next);
                let (on_move, _) = screen.send(next, moved(after), after);
                let (on_release, _) = screen.send(next, release(), after);

                assert!(asked, "{case}: drawn anew");
                assert!(shown < 24.0, "{case}: back with the clock, not {shown}");
                assert_eq!((on_move, on_release), (vec![], vec![]), "{case}");
            }
        }
    }

    /// Repeat One: the next lap is the same song, so a drag held into it
    /// still lands where it is let go, whether it began on the handle or
    /// with a press that sent a seek of its own.
    #[tokio::test]
    async fn a_drag_goes_on_into_the_next_lap() {
        let old = in_play(30.0, 1, 0);
        for style in STYLES {
            let mut screen = OnScreen::new(style, old).await;
            screen.send(old, press(), WIDTH / 2.0);
            screen.send(old, moved(900.0), 900.0);
            for lap in 1..=2 {
                let again = in_play(0.0, 1, lap);
                screen.view(again);
                screen.send(again, frame(), 900.0);
            }
            let again = in_play(0.0, 1, 2);
            screen.send(again, moved(1000.0), 1000.0);
            let (sent, _) = screen.send(again, release(), 1000.0);

            assert_eq!(sent.len(), 1, "{style:?}: {sent:?}");
            assert!(
                (sent[0] - 1000.0 / WIDTH * LENGTH).abs() < 0.5,
                "{style:?}: {sent:?}"
            );
        }
    }

    /// But a click whose press ended the lap has done what it was for: a
    /// shaky hand's release does not end the next one, whether it shook
    /// before that lap began or after.
    #[tokio::test]
    async fn a_shaky_click_ends_one_lap() {
        let old = in_play(30.0, 1, 0);
        let again = in_play(0.0, 1, 1);
        for style in STYLES {
            for (before, after) in [(0.0, 3.0), (3.0, 3.0), (5.0, 8.0), (7.0, 12.0)] {
                let mut screen = OnScreen::new(style, old).await;
                let (sent, _) = screen.send(old, press(), WIDTH - 1.0);
                assert_eq!(sent.len(), 1, "{style:?}: the press ends the lap");
                let x = WIDTH - 1.0 - before;
                screen.send(old, moved(x), x);

                screen.view(again);
                let x = WIDTH - 1.0 - after;
                screen.send(again, moved(x), x);
                let (sent, _) = screen.send(again, release(), x);

                assert!(
                    sent.is_empty(),
                    "{style:?}, {before} then {after}: {sent:?}"
                );
            }
        }
    }

    /// Up to a second of the song lies between the app's clock and the drawn
    /// handle (23 px here): a press on the handle takes hold of it where it
    /// is drawn, and it does not jump back under the pointer.
    #[tokio::test]
    async fn the_handle_is_grabbed_where_it_is_drawn() {
        let told = at(10.0, Motion::Running);
        let mut screen = OnScreen::new(SeekbarStyle::Classic, told).await;
        let state = screen.tree.state.downcast_mut::<State>();
        state.clock = FillClock::new(told, Instant::now() - Duration::from_millis(900));
        let drawn = screen.fill(told);
        let centre = 10.95 / LENGTH * (WIDTH - HANDLE_SIZE) + HANDLE_SIZE / 2.0;

        let (sent, _) = screen.send(told, press(), centre);

        assert!(
            sent.is_empty(),
            "a press on the handle is no seek: {sent:?}"
        );
        assert!((screen.fill(told) - drawn).abs() < 1.0);
    }

    /// Only a running fill asks for frames of its own; one that waits for
    /// its seek or rests draws once per view.
    #[tokio::test]
    async fn only_a_running_fill_asks_for_frames() {
        for (motion, wants) in [
            (Motion::Running, true),
            (Motion::Seeking, false),
            (Motion::Resting, false),
        ] {
            let told = at(10.0, motion);
            let mut screen = OnScreen::new(SeekbarStyle::Classic, told).await;
            let (_, asked) = screen.send(told, frame(), 0.0);
            assert_eq!(asked, wants, "{motion:?}");
        }
    }
}
