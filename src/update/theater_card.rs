//! The Now Playing card in Theater Mode: where it sits, how large it is drawn
//! and what keeps it up (ui-theater.md "The card").
//!
//! Whoever's player is the card ([`Nokkvi::player_style`]) has it there in the
//! bar's place: bottom centre, drawn larger on a larger window (a TV is looked
//! at from across the room). It is the card of a cover as large as the window,
//! or of the cover beside the words in a split one, laid out in that size
//! divided by [`TheaterCard::scale`] and drawn through [`Scaled`](crate::widgets::scaled::Scaled). It comes and goes with
//! Theater's own chrome (`TheaterState::chrome`), so the Theater Controls
//! setting is its setting too.

use std::time::Instant;

use iced::{Point, Rectangle, Size, Task};
use nokkvi_data::types::player_settings::{CoverCardPosition, PlayerStyle};

use crate::{
    Nokkvi,
    app_message::Message,
    update::bar_over_cover::TOAST_HEIGHT,
    widgets::{
        PlayerBarMessage,
        cover_card::{self, CardRoom},
        theater_corner::{CORNER_BUTTON_SIZE, CORNER_INSET},
    },
};

/// The window's shorter side that shows the card at its own size; a larger
/// window draws it larger by as much.
const OWN_SIZE_SIDE: f32 = 900.0;
/// The most it is drawn larger: a 4K screen at scale 1 has it.
const MAX_SCALE: f32 = 2.4;
/// The gap under the card, in window pixels, up to [`GAP_SCALE`].
const GAP: f32 = 32.0;
/// The card's scale past which its gap grows with it (a 1440 px high window),
/// or it looks thin under so large a card.
const GAP_SCALE: f32 = 1.6;

/// The Now Playing card in Theater Mode ([`Nokkvi::theater_card`]).
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct TheaterCard {
    /// The window in the card's own pixels: its size divided by `scale`.
    window: Size,
    /// What the card sits on and is clipped to, in the same pixels: the
    /// window, as the cover fills it, or in a split window the cover beside
    /// the words, which it so never covers.
    pub area: Rectangle,
    /// What the card is fitted to there.
    pub room: CardRoom,
    /// The gap under the card, in the same pixels.
    gutter: f32,
    /// How many times its own size it is drawn.
    pub scale: f32,
}

impl TheaterCard {
    /// The card of a `window` this large, or of the `cover` in it that a split
    /// moves there: `open` for where it heads, `progress` for how far it is.
    /// The card takes the cover's room at once and goes along with it.
    fn in_window(window: Size, split: Option<(Rectangle, bool, f32)>) -> Self {
        let scale = (window.width.min(window.height) / OWN_SIZE_SIDE).clamp(1.0, MAX_SCALE);
        let own = Size::new(window.width / scale, window.height / scale);
        let whole = Rectangle::new(Point::ORIGIN, own);
        let (area, room) = match split {
            None => (whole, CardRoom::Cover(own)),
            Some((cover, open, progress)) => {
                let cover = cover * (1.0 / scale);
                let size = if open { cover.size() } else { own };
                let foot = |r: Rectangle| Point::new(r.x + r.width / 2.0, r.y + r.height);
                let (from, to) = (foot(whole), foot(cover));
                let foot = from + (to - from) * progress;
                let area = Rectangle::new(
                    Point::new(foot.x - size.width / 2.0, foot.y - size.height),
                    size,
                );
                let room = if open {
                    CardRoom::PlainCover(size)
                } else {
                    CardRoom::Cover(size)
                };
                (area, room)
            }
        };
        let card = cover_card::card_size_in(room);
        Self {
            window: own,
            area,
            room,
            gutter: cover_card::gutter_beside(area.size(), card, GAP / scale.min(GAP_SCALE)),
            scale,
        }
    }

    /// The card `offset` of the way out of sight, in its own pixels: at the
    /// bottom whatever Card Position says, which is the cover's (the lyrics
    /// have the middle here).
    pub(crate) fn slid(&self, offset: f32) -> Rectangle {
        cover_card::slid_rect(
            self.area,
            cover_card::card_size_in(self.room),
            CoverCardPosition::Bottom,
            self.gutter,
            offset,
        )
    }

    /// The card at rest, in window coordinates.
    pub(crate) fn rest(&self) -> Rectangle {
        self.slid(0.0) * self.scale
    }

    /// The exit icon with the chrome `offset` of the way out of sight, in
    /// window coordinates: in the window's corner, above the card's right end
    /// where the card at rest covers that corner (a narrow window), and out
    /// through the bottom edge as the card goes. `None` where a low window
    /// leaves no room above the card.
    pub(crate) fn corner(&self, offset: f32) -> Option<Rectangle> {
        let window = self.window * self.scale;
        let icon = Rectangle::new(
            Point::new(
                window.width - CORNER_INSET - CORNER_BUTTON_SIZE,
                window.height - CORNER_INSET - CORNER_BUTTON_SIZE,
            ),
            Size::new(CORNER_BUTTON_SIZE, CORNER_BUTTON_SIZE),
        );
        let card = self.rest();
        let at = if card.intersects(&icon) {
            Point::new(
                card.x + card.width - CORNER_BUTTON_SIZE,
                card.y - CORNER_INSET - CORNER_BUTTON_SIZE,
            )
        } else {
            icon.position()
        };
        (at.y >= 0.0).then_some(Rectangle {
            x: at.x,
            y: at.y + offset * (window.height - at.y),
            ..icon
        })
    }

    /// How far above the window's bottom edge a toast sits with the chrome
    /// `offset` of the way out of sight: on the edge, in the gap under the
    /// card, and on the card where that gap is too low for it.
    pub(crate) fn toast_reserve(&self, offset: f32) -> f32 {
        if self.toast_goes_under() {
            return 0.0;
        }
        (1.0 - offset) * (self.window.height * self.scale - self.rest().y)
    }

    /// Whether the gap under the card is high enough for a toast. It has room
    /// for one line there: a second one would run up over the card.
    pub(crate) fn toast_goes_under(&self) -> bool {
        let card = self.rest();
        self.window.height * self.scale - (card.y + card.height) >= TOAST_HEIGHT
    }
}

impl Nokkvi {
    /// The Now Playing card Theater Mode draws in the bar's place; `None`
    /// outside it, where the player is a bar, and in a window too small for
    /// any card, which has the bar.
    pub(crate) fn theater_card(&self) -> Option<TheaterCard> {
        if !self.theater.active || self.player_style() != PlayerStyle::Card {
            return None;
        }
        let window = Size::new(self.window.width, self.window.height);
        let now = self.theater.split.drawn_at();
        let split = self
            .theater_split_places()
            .filter(|_| self.theater.split.shows(now))
            .map(|places| {
                let split = &self.theater.split;
                (places.cover, split.open, split.progress(now))
            });
        let whole = Rectangle::new(Point::ORIGIN, window);
        let card = TheaterCard::in_window(window, split);
        // By the window, split or not: the player never changes with a song.
        Self::cover_fits_card(whole * (1.0 / card.scale)).then_some(card)
    }

    /// Whether Theater Mode's chrome should be on screen at `now`: the one
    /// answer its step (`theater::tick`) and its frame demand read.
    pub(crate) fn theater_chrome_target(&self, now: Instant) -> bool {
        let held = self.open_menu.is_some()
            || match self.theater_card() {
                Some(_) => self.theater_card_held(now),
                None => self.theater.bar_hovered || self.theater.corner_hovered,
            };
        super::theater::chrome_target(&self.theater, now, held, self.theater_controls())
    }

    /// Whether something holds the card up besides the pointer's last move: a
    /// press that began on it (a seek or volume drag that left it), the
    /// pointer resting on it or on the exit icon, or a new song, a play or
    /// pause, a mode or the volume, which it shows for a moment by whatever
    /// route it came ([`Nokkvi::note_bar_changes`]) with the cursor left
    /// hidden.
    ///
    /// A pointer parked long ago is no aim at a card or an icon that slid in
    /// under it: it would keep every new song's card up for good. So would an
    /// icon a lower window has no room for, which goes without a leave:
    /// [`Nokkvi::hold_the_cards_keys`] lets it go.
    fn theater_card_held(&self, now: Instant) -> bool {
        self.card_hold.pressed
            || ((self.card_hold.over || self.theater.corner_hovered) && self.theater.pointer_aims)
            || self
                .lifted_bar
                .activity_until
                .is_some_and(|until| now < until)
    }

    /// The left button is up again. Theater Mode's card, held by a press that
    /// began on it, stays for a moment however long that was: what a seek or
    /// volume drag set shows only now.
    pub(crate) fn docked_card_released(&mut self) {
        let held = std::mem::take(&mut self.card_hold.pressed);
        if held && self.theater_card().is_some() {
            self.stamp_lifted_bar_activity();
        }
    }

    /// The wheel turned somewhere over Theater Mode. It keeps a card that is
    /// up where it is and brings none up: over the lyrics it scrolls them, and
    /// a card that slid in under the pointer would take the next notch for the
    /// volume. The bar comes up on it, as on any other activity.
    pub(crate) fn handle_theater_wheel(&mut self) {
        if self.theater_card().is_none() {
            self.stamp_theater_activity();
        } else if self.theater.chrome.is_shown() {
            self.stamp_lifted_bar_activity();
        }
    }

    /// A bare Up or Down in Theater Mode with the card: the volume, by a wheel
    /// notch. A TV remote has those two keys and no wheel, and there is no list
    /// for them there. `None` elsewhere, a modal on top included.
    pub(crate) fn theater_volume_key(&self, up: bool) -> Option<Task<Message>> {
        if self.theater_card().is_none() || self.top_modal().is_some() {
            return None;
        }
        let y = if up { 1.0 } else { -1.0 };
        let notch = iced::mouse::ScrollDelta::Lines { x: 0.0, y };
        Some(Task::done(Message::PlayerBar(
            PlayerBarMessage::ScrollVolume(crate::widgets::volume_slider::wheel_step(notch)),
        )))
    }
}
