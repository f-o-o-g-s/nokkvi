//! Chrome that slides in on activity and away after an idle: Theater Mode's
//! bar ([`super::TheaterState`]) and the player bar lifted over a cover
//! ([`LiftedBarState`], Over the Cover). Each says when it is wanted on
//! screen; how it gets there (the flip, the eased slide, whether a frame is
//! needed) is [`TransientChrome`]'s, written once.

use std::time::{Duration, Instant};

use super::ChromeMotion;

/// Idle time before an auto-hiding bar (and Theater Mode's cursor) leaves;
/// the same hold as the auto-hide toolbar's hotkey reveal.
pub(crate) const HIDE_DELAY: Duration = Duration::from_millis(2500);
/// How long a bar takes to slide fully in or out.
pub(crate) const SLIDE_DURATION: Duration = Duration::from_millis(220);

/// The chrome's slide offset at `now`: 0 = fully shown, 1 = fully hidden,
/// easing from the flip's recorded `from`.
pub(crate) fn slide_offset(chrome: ChromeMotion, now: Instant) -> f32 {
    let (since, from, target) = match chrome {
        ChromeMotion::Shown { since, from } => (since, from, 0.0),
        ChromeMotion::Hidden { since, from } => (since, from, 1.0),
    };
    let t = now.saturating_duration_since(since).as_secs_f32() / SLIDE_DURATION.as_secs_f32();
    let eased = crate::widgets::lyrics_viewport::ease_out_expo(t.clamp(0.0, 1.0));
    (from + (target - from) * eased).clamp(0.0, 1.0)
}

/// A bar that slides in and out. The owner decides where the bar should be
/// (its own target: hover, menus, activity); everything about getting there
/// lives here.
pub(crate) trait TransientChrome {
    /// Where the chrome is going, since when, and from what offset it left.
    fn motion(&self) -> ChromeMotion;
    /// [`Self::motion`], to flip.
    fn motion_mut(&mut self) -> &mut ChromeMotion;

    /// Flip toward `target`, recording the offset it leaves from, so a
    /// reversal mid-slide eases from where the bar is. The owner's per-frame
    /// step calls this, and it is the only place the chrome flips.
    fn steer(&mut self, target: bool, now: Instant) {
        let current = self.motion();
        if target != current.is_shown() {
            let from = slide_offset(current, now);
            *self.motion_mut() = if target {
                ChromeMotion::Shown { since: now, from }
            } else {
                ChromeMotion::Hidden { since: now, from }
            };
        }
    }

    /// Sliding, or due to flip toward `target`: what the frame demand
    /// counts. A bar at rest, shown or hidden, needs no frame; the 10 Hz
    /// tick re-reads the subscription, so a hide deadline is met within a
    /// tick, and a mouse move raises its own update.
    fn in_motion(&self, target: bool, now: Instant) -> bool {
        let chrome = self.motion();
        let since = match chrome {
            ChromeMotion::Shown { since, .. } | ChromeMotion::Hidden { since, .. } => since,
        };
        now.saturating_duration_since(since) < SLIDE_DURATION || target != chrome.is_shown()
    }

    /// The slide offset at `now` (0 shown, 1 hidden).
    fn offset(&self, now: Instant) -> f32 {
        slide_offset(self.motion(), now)
    }
}

impl TransientChrome for super::TheaterState {
    fn motion(&self) -> ChromeMotion {
        self.chrome
    }

    fn motion_mut(&mut self) -> &mut ChromeMotion {
        &mut self.chrome
    }
}

/// Where the lifted bar or card is drawn (`LiftedBarState::last_box`).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct LiftedBox {
    /// The box it sits in.
    pub area: iced::Rectangle,
    /// Whether it hangs from that box's top edge.
    pub top: bool,
    /// The card's position in force; `None` for the Bar style. Its size
    /// follows from the box.
    pub card: Option<nokkvi_data::types::player_settings::CoverCardPosition>,
}

/// The player bar lifted over a cover (`Nokkvi.lifted_bar`, Over the
/// Cover): when it shows (`update/bar_over_cover.rs`). Transient, never
/// persisted. It starts hidden: the bar comes up on the pointer, a playback
/// action, a new song, or the moment it lifts.
#[derive(Debug)]
pub struct LiftedBarState {
    /// Until when the last playback action, new song or lift keeps the bar
    /// up ([`HIDE_DELAY`] after it).
    pub activity_until: Option<Instant>,
    /// Until when the pointer keeps the bar up: [`HIDE_DELAY`] after its
    /// last move over the host (the video-player rule), cut to
    /// `LEAVE_DELAY` once it leaves the host; floating, `LEAVE_DELAY` after
    /// the catch strip or the bar.
    pub pointer_until: Option<Instant>,
    /// The pointer is on the bar itself, from the cursor position against
    /// the bar's rectangle (never a widget's enter / exit, which goes stale
    /// when its host unmounts). Holds the bar up.
    pub bar_hovered: bool,
    /// Where the bar is going, since when, and from what offset it left.
    pub chrome: ChromeMotion,
    /// What played at the last settle (`LiftedBarItem`), so a new song or a
    /// new station brings the bar up once.
    pub item: Option<LiftedBarItem>,
    /// What the bar's controls showed at the last settle ([`BarFace`]), so
    /// a play, a pause, a mode turned on or off or the volume brings the bar
    /// up, from whatever route did it.
    pub face: Option<BarFace>,
    /// The visualizer's mode at the last settle. A new one shows the card
    /// while the old or the new one plays on it (`note_bar_changes`).
    pub visualizer: Option<nokkvi_data::types::player_settings::VisualizationMode>,
    /// Where the bar was drawn at the last settle: when it moves (another
    /// host, the editor's title bars, a tab brought up over the cover, a new
    /// Card Position) the pointer is not on the bar until its next move says
    /// so.
    pub last_box: Option<LiftedBox>,
    /// Whether the lifted bar floated at the bottom edge (`true`) or sat
    /// over a cover (`false`) at the last settle; `None` while docked. A
    /// move between the two shows where the bar went, as the lift does.
    pub last_floating: Option<bool>,
    /// The Card Position setting at the last settle while a card sat on a
    /// cover; `None` otherwise (docked, floating, the Bar style, withheld).
    /// A change between two recorded values shows the card where it went
    /// (`show_a_new_card_position`).
    pub last_card_position: Option<nokkvi_data::types::player_settings::CoverCardPosition>,
    /// Where the pointer was at its last move over the window; `None` once
    /// it left. A bar that slides in under a pointer that stopped there is
    /// under it, though no move says so (`bar_over_cover::tick`).
    pub pointer: Option<iced::Point>,
    /// A left press that began on the shown Now Playing card is held down:
    /// the card stays up until its release (`lifted_bar_pressed`), so a
    /// seek or volume drag never loses it.
    pub card_pressed: bool,
    /// The pointer moved where only a widget saw it (a slider or a seek
    /// handle captured the moves while it dragged): `bar_hovered` still
    /// says where it was before, and the next release tests the hover at
    /// `pointer` (`lifted_bar_released`).
    pub captured_moves: bool,
}

/// Which of its places the Now Playing card is drawn in (`CardSite::spot`).
/// Each builds a card of its own, so a pointer or a press on one says nothing
/// about the next, not even at the same size.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum CardSpot {
    /// Lifted, on a cover or floating.
    Cover,
    /// A Now Playing Card pane.
    Pane,
    /// Docked along an edge.
    Dock,
    /// Theater Mode's.
    Theater,
}

impl CardSpot {
    /// Whether the card there and the one at `other` are one widget, which
    /// goes on where it was as the card moves: in its pane and at a dock it is
    /// one (`standing_card_layer`), and says no second time that the pointer
    /// is on it. The lifted card and Theater Mode's are widgets of their own,
    /// and none says the pointer left another.
    pub(crate) fn same_widget(self, other: Self) -> bool {
        let widget = |spot| match spot {
            Self::Cover => 0,
            Self::Pane | Self::Dock => 1,
            Self::Theater => 2,
        };
        widget(self) == widget(other)
    }
}

/// The pointer resting on the Now Playing card (`Nokkvi.card_hold`), and
/// the keys that stand still under it (`Nokkvi::hold_the_cards_keys`).
#[derive(Debug, Default)]
pub struct CardHold {
    /// The pointer is on the card, by the card's own enter and leave. A card
    /// that unmounts sends no leave: each settle without one clears this.
    pub over: bool,
    /// A left press that began on the card is held down.
    pub pressed: bool,
    /// Where the card was at the last settle and its room there: another
    /// room seats its keys anew, and a card lifted or put back is another
    /// widget.
    pub(crate) seat: Option<(CardSpot, crate::widgets::cover_card::CardRoom)>,
    /// The keys held; `None` where nothing is.
    pub(crate) keys: Option<crate::widgets::player_bar::HeldKeys>,
}

impl CardHold {
    /// Whether the card was at `spot` at the last settle.
    pub(crate) fn at(&self, spot: CardSpot) -> bool {
        self.seat.is_some_and(|(at, _)| at == spot)
    }
}

/// What the lifted bar's controls show: the transport, the modes and the
/// volume. A change of any of them brings the bar up to show it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct BarFace {
    /// The volume's bits (`f32` has no `Eq`): any change counts.
    pub volume: u32,
    pub playing: bool,
    pub paused: bool,
    pub random: bool,
    pub repeat: bool,
    pub repeat_queue: bool,
    pub consume: bool,
    pub autoplay: bool,
}

impl Default for LiftedBarState {
    fn default() -> Self {
        Self {
            activity_until: None,
            pointer_until: None,
            bar_hovered: false,
            chrome: ChromeMotion::Hidden {
                since: Instant::now(),
                from: 1.0,
            },
            item: None,
            face: None,
            visualizer: None,
            last_box: None,
            last_floating: None,
            last_card_position: None,
            pointer: None,
            card_pressed: false,
            captured_moves: false,
        }
    }
}

impl LiftedBarState {
    /// Keep the bar up until at least `now + hold` by an action.
    pub(crate) fn stamp_activity(&mut self, now: Instant, hold: Duration) {
        self.activity_until = Some(later(self.activity_until, now + hold));
    }

    /// Keep the bar up until at least `now + hold` by the pointer.
    pub(crate) fn stamp_pointer(&mut self, now: Instant, hold: Duration) {
        self.pointer_until = Some(later(self.pointer_until, now + hold));
    }

    /// The pointer left: its hold ends `hold` from now at the latest.
    pub(crate) fn cut_pointer(&mut self, now: Instant, hold: Duration) {
        self.pointer_until = self.pointer_until.map(|until| until.min(now + hold));
    }

    /// An action or the pointer holds the bar up at `now`.
    pub(crate) fn held(&self, now: Instant) -> bool {
        [self.activity_until, self.pointer_until]
            .into_iter()
            .flatten()
            .any(|until| now < until)
    }

    /// Forget every hold (the window lost focus, the bar unmounted): the bar
    /// comes back on the next real activity, not on its own.
    pub(crate) fn release(&mut self) {
        self.activity_until = None;
        self.pointer_until = None;
        self.bar_hovered = false;
        self.card_pressed = false;
        self.captured_moves = false;
    }
}

fn later(a: Option<Instant>, b: Instant) -> Instant {
    a.map_or(b, |a| a.max(b))
}

impl TransientChrome for LiftedBarState {
    fn motion(&self) -> ChromeMotion {
        self.chrome
    }

    fn motion_mut(&mut self) -> &mut ChromeMotion {
        &mut self.chrome
    }
}

/// What plays, as far as the lifted bar cares: a queue song, or a station,
/// by id. A new one brings the bar up; a station's next ICY title does not
/// (the station is the item), nor does a tick naming the row of the same
/// song.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum LiftedBarItem {
    Song(String),
    Station(String),
}
