//! Seek arbitration: one seek in flight, everything else merged behind it.
//!
//! A seek is expensive — the controller holds the engine lock across a 20 ms
//! settle, a blocking decoder seek and a prebuffer, and the 10 Hz tick needs
//! that same lock. A held Seek Forward key repeats ~25 times a second, so
//! letting every press dispatch its own task would pile up decoder seeks
//! against a clock that cannot move between them.
//!
//! [`SeekState`] keeps exactly one request outstanding and folds the rest into
//! a single `queued` request, which is dispatched when the outstanding one
//! lands. Relative requests add up, so nothing a user pressed is lost.
//!
//! It also says who has the app's clock meanwhile. A seek to a known place
//! takes 30 to 150 ms, or as long as the server does when the music there is
//! not loaded yet (the engine is locked while it reads, so no tick gets
//! through either). So the clock goes to [`SeekState::target`] in the update
//! that asks for it and rests there; the playback ticks get it back when the
//! seek lands, or when the song it was aimed at is gone. A landing nobody
//! waits for any more ([`SeekState::awaited`]) then moves nothing.

/// One seek request, in seconds.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum SeekRequest {
    /// Seek to this position, measured from the start of the track.
    Absolute(f32),
    /// Move this far from wherever the engine currently is. Negative rewinds.
    Relative(f32),
}

impl SeekRequest {
    /// Whether dispatching this request would move nothing. A zero relative
    /// offset still costs a full decoder seek and stream rebuild in the
    /// engine, so it is dropped rather than sent.
    fn is_noop(self) -> bool {
        matches!(self, SeekRequest::Relative(delta) if delta == 0.0)
    }

    /// The place this request names; a step names none until it lands.
    fn place(self) -> Option<f32> {
        match self {
            SeekRequest::Absolute(pos) => Some(pos),
            SeekRequest::Relative(_) => None,
        }
    }
}

/// Seek arbitration state. The Seek Step the keys jump by is
/// `settings.seek_step_secs`.
#[derive(Debug, Default)]
pub struct SeekState {
    /// A seek has been dispatched and no `SeekApplied` has come back yet.
    in_flight: bool,
    /// Everything requested while `in_flight`, merged into one request.
    queued: Option<SeekRequest>,
    /// See [`Self::awaited`].
    awaited: Option<SeekRequest>,
    /// Bumped whenever a seek is dispatched and again when one lands. A
    /// `PlaybackStateUpdate` carries the epoch its tick read the engine under,
    /// so an update built before (or during) a seek is recognisable as stale
    /// and dropped instead of dragging the clock back.
    pub epoch: super::StaleDropGen,
}

impl SeekState {
    /// Whether a dispatched seek is still outstanding.
    pub fn in_flight(&self) -> bool {
        self.in_flight
    }

    /// The seek the playhead waits for: the last place asked for, whether it
    /// is out or still waiting, else the step that is out. `None` with
    /// nothing out, and once playback has left the song a seek was aimed at,
    /// however long its answer takes.
    pub fn awaited(&self) -> Option<SeekRequest> {
        self.awaited
    }

    /// The place the clock rests at until the seek there lands. `None` leaves
    /// the clock to the ticks (a step's landing is not known ahead).
    pub fn target(&self) -> Option<f32> {
        self.awaited.and_then(SeekRequest::place)
    }

    /// Give the clock back to the ticks with the seeks left as they are: the
    /// same song started again from its top.
    pub fn release_clock(&mut self) {
        self.awaited = None;
    }

    /// Another song plays: the places asked for were in the one before, so
    /// one still waiting is dropped with it. Steps still waiting stay (a
    /// held key goes on across the boundary). Returns whether the clock was
    /// resting at such a place.
    pub fn song_changed(&mut self) -> bool {
        self.queued = self.queued.filter(|req| req.place().is_none());
        let held = self.target().is_some();
        self.release_clock();
        held
    }

    /// Playback stopped: nothing still waiting goes out, a place or a step,
    /// or it would move the song the next Play starts. Returns whether the
    /// clock was resting at a place.
    pub fn stopped(&mut self) -> bool {
        self.queued = None;
        self.song_changed()
    }

    /// Whether a request is waiting behind the outstanding one.
    #[cfg(test)]
    pub fn queued(&self) -> Option<SeekRequest> {
        self.queued
    }

    /// Register a new request. Returns the request to dispatch NOW, or `None`
    /// when it was merged into `queued` (or would move nothing).
    ///
    /// Returning `Some` marks a seek outstanding, so the caller must actually
    /// dispatch it — otherwise `in_flight` sticks and every later seek queues
    /// behind a task that will never answer.
    pub fn request(&mut self, req: SeekRequest) -> Option<SeekRequest> {
        if self.in_flight {
            self.queued = merge(self.queued, req);
            if let Some(place @ SeekRequest::Absolute(_)) = self.queued {
                self.awaited = Some(place);
            }
            return None;
        }
        if req.is_noop() {
            return None;
        }
        self.in_flight = true;
        self.awaited = Some(req);
        Some(req)
    }

    /// Record that the outstanding seek landed. Returns the queued request,
    /// which the caller must dispatch (it is already marked outstanding).
    pub fn applied(&mut self) -> Option<SeekRequest> {
        self.awaited = self.queued.take();
        self.in_flight = self.awaited.is_some();
        self.awaited
    }

    /// Drop everything outstanding on logout / session expiry. The dispatched
    /// task is not cancelled, so the epoch bump is what keeps its late
    /// `SeekApplied` from writing a dead session's position.
    pub fn reset_for_session(&mut self) {
        self.in_flight = false;
        self.queued = None;
        self.awaited = None;
        self.epoch.bump();
    }
}

/// Fold `incoming` into whatever is already queued.
///
/// - An **absolute** request replaces whatever was queued: it names a
///   position, so anything queued ahead of it is moot.
/// - A **relative** onto a relative adds, which is what makes a held key
///   accumulate instead of landing as one jump.
/// - A **relative** onto a queued absolute shifts that target, floored at 0.
///
/// A merge that cancels out (relative sum of zero) clears the queue rather
/// than dispatching a seek that moves nothing.
fn merge(queued: Option<SeekRequest>, incoming: SeekRequest) -> Option<SeekRequest> {
    let merged = match (queued, incoming) {
        (_, SeekRequest::Absolute(pos)) => SeekRequest::Absolute(pos),
        (None, req) => req,
        (Some(SeekRequest::Relative(queued)), SeekRequest::Relative(delta)) => {
            SeekRequest::Relative(queued + delta)
        }
        (Some(SeekRequest::Absolute(pos)), SeekRequest::Relative(delta)) => {
            SeekRequest::Absolute((pos + delta).max(0.0))
        }
    };
    (!merged.is_noop()).then_some(merged)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Put a seek in flight so the next `request` has something to merge into.
    fn in_flight() -> SeekState {
        let mut state = SeekState::default();
        assert_eq!(
            state.request(SeekRequest::Relative(5.0)),
            Some(SeekRequest::Relative(5.0))
        );
        assert!(state.in_flight());
        state
    }

    #[test]
    fn first_request_dispatches_immediately() {
        let mut state = SeekState::default();
        assert_eq!(
            state.request(SeekRequest::Absolute(42.0)),
            Some(SeekRequest::Absolute(42.0))
        );
        assert!(state.in_flight());
        assert_eq!(state.queued(), None);
    }

    #[test]
    fn a_relative_onto_a_relative_adds() {
        let mut state = in_flight();
        assert_eq!(state.request(SeekRequest::Relative(5.0)), None);
        assert_eq!(state.request(SeekRequest::Relative(5.0)), None);
        assert_eq!(state.queued(), Some(SeekRequest::Relative(10.0)));
    }

    #[test]
    fn an_absolute_replaces_whatever_is_queued() {
        let mut state = in_flight();
        assert_eq!(state.request(SeekRequest::Relative(5.0)), None);
        assert_eq!(state.request(SeekRequest::Absolute(90.0)), None);
        assert_eq!(state.queued(), Some(SeekRequest::Absolute(90.0)));
    }

    #[test]
    fn a_relative_onto_a_queued_absolute_shifts_it() {
        let mut state = in_flight();
        assert_eq!(state.request(SeekRequest::Absolute(90.0)), None);
        assert_eq!(state.request(SeekRequest::Relative(-5.0)), None);
        assert_eq!(state.queued(), Some(SeekRequest::Absolute(85.0)));
    }

    #[test]
    fn a_relative_can_only_shift_a_queued_absolute_down_to_zero() {
        let mut state = in_flight();
        assert_eq!(state.request(SeekRequest::Absolute(2.0)), None);
        assert_eq!(state.request(SeekRequest::Relative(-30.0)), None);
        assert_eq!(state.queued(), Some(SeekRequest::Absolute(0.0)));
    }

    #[test]
    fn a_relative_sum_of_zero_still_clears() {
        let mut state = in_flight();
        assert_eq!(state.request(SeekRequest::Relative(5.0)), None);
        assert_eq!(state.request(SeekRequest::Relative(-5.0)), None);
        assert_eq!(state.queued(), None, "the queued pair cancelled out");
        assert_eq!(state.applied(), None);
        assert!(!state.in_flight(), "nothing may stay outstanding");
    }

    #[test]
    fn applied_hands_back_the_queued_request_still_outstanding() {
        let mut state = in_flight();
        assert_eq!(state.request(SeekRequest::Relative(7.0)), None);
        assert_eq!(state.applied(), Some(SeekRequest::Relative(7.0)));
        assert!(
            state.in_flight(),
            "the handed-back request is dispatched by the caller, so it counts as outstanding"
        );
        assert_eq!(state.queued(), None);
    }

    #[test]
    fn applied_with_nothing_queued_clears_in_flight() {
        let mut state = in_flight();
        assert_eq!(state.applied(), None);
        assert!(!state.in_flight());
    }

    #[test]
    fn a_zero_relative_request_dispatches_nothing() {
        let mut state = SeekState::default();
        assert_eq!(state.request(SeekRequest::Relative(0.0)), None);
        assert!(
            !state.in_flight(),
            "a request that moves nothing must not mark a seek outstanding"
        );
    }

    #[test]
    fn an_absolute_seek_holds_the_clock_until_it_lands() {
        let mut state = SeekState::default();
        let _ = state.request(SeekRequest::Absolute(42.5));
        assert_eq!(state.target(), Some(42.5));
        assert_eq!(state.applied(), None);
        assert_eq!(state.target(), None);
        // A step names no place, and is waited for all the same.
        let _ = state.request(SeekRequest::Relative(5.0));
        assert_eq!(state.target(), None);
        assert_eq!(state.awaited(), Some(SeekRequest::Relative(5.0)));
        assert_eq!(state.applied(), None);
        assert_eq!(state.awaited(), None);
    }

    #[test]
    fn the_clock_stands_at_the_last_place_asked_for() {
        let mut state = SeekState::default();
        let _ = state.request(SeekRequest::Absolute(30.0));
        let _ = state.request(SeekRequest::Absolute(90.5));
        assert_eq!(state.target(), Some(90.5));
        let _ = state.request(SeekRequest::Relative(-5.0));
        assert_eq!(state.target(), Some(85.5), "a step onto a waiting place");
        assert_eq!(state.applied(), Some(SeekRequest::Absolute(85.5)));
        assert_eq!(state.target(), Some(85.5), "on its way now");
        assert_eq!(state.applied(), None);
        assert_eq!(state.target(), None);

        // Behind a step still out, a place holds the clock too.
        let mut state = in_flight();
        let _ = state.request(SeekRequest::Absolute(90.5));
        assert_eq!(state.target(), Some(90.5));
    }

    #[test]
    fn a_step_waiting_behind_a_place_leaves_the_clock_there() {
        let mut state = SeekState::default();
        let _ = state.request(SeekRequest::Absolute(30.0));
        let _ = state.request(SeekRequest::Relative(5.0));
        assert_eq!(state.target(), Some(30.0));
        assert_eq!(state.applied(), Some(SeekRequest::Relative(5.0)));
        assert_eq!(state.target(), None);
    }

    #[test]
    fn a_song_change_drops_the_places_asked_for_and_keeps_the_steps() {
        let mut state = SeekState::default();
        assert!(!state.song_changed(), "nothing held the clock");
        let _ = state.request(SeekRequest::Absolute(30.0));
        let _ = state.request(SeekRequest::Absolute(90.5));
        assert!(state.song_changed());
        assert_eq!(state.target(), None);
        assert_eq!(state.queued(), None);
        assert!(state.in_flight(), "its answer is still to come");

        // A key held across the boundary goes on in the next song.
        let mut state = in_flight();
        let _ = state.request(SeekRequest::Relative(5.0));
        assert!(!state.song_changed());
        assert_eq!(state.awaited(), None, "that was the last song's step");
        assert_eq!(state.queued(), Some(SeekRequest::Relative(5.0)));
        let _ = state.applied();
        assert_eq!(state.awaited(), Some(SeekRequest::Relative(5.0)));
    }

    #[test]
    fn a_stop_drops_everything_waiting() {
        for waiting in [SeekRequest::Absolute(90.5), SeekRequest::Relative(5.0)] {
            let mut state = SeekState::default();
            let _ = state.request(SeekRequest::Absolute(30.0));
            let _ = state.request(waiting);
            assert!(state.stopped(), "{waiting:?}: the clock was held");
            assert_eq!(state.awaited(), None, "{waiting:?}");
            assert!(
                state.in_flight(),
                "{waiting:?}: its answer is still to come"
            );
            assert_eq!(state.applied(), None, "{waiting:?}");
        }
    }

    #[test]
    fn a_released_clock_leaves_the_seeks_alone() {
        let mut state = SeekState::default();
        let _ = state.request(SeekRequest::Absolute(30.0));
        let _ = state.request(SeekRequest::Absolute(90.5));
        state.release_clock();
        assert_eq!(state.target(), None);
        assert_eq!(state.queued(), Some(SeekRequest::Absolute(90.5)));
        assert!(state.in_flight());
    }

    #[test]
    fn reset_for_session_clears_the_cluster_and_bumps_the_epoch() {
        let mut state = in_flight();
        assert_eq!(state.request(SeekRequest::Absolute(5.0)), None);
        let epoch = state.epoch.current();
        state.reset_for_session();
        assert!(!state.in_flight());
        assert_eq!(state.queued(), None);
        assert_eq!(state.awaited(), None);
        assert_eq!(state.epoch.current(), epoch.wrapping_add(1));
    }
}
