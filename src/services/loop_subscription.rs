//! Iced subscription that converts the backend's "the same song starts
//! again" events into `ScrobbleMessage::SongStartedAgain` messages.
//!
//! `PlaybackController` sends the song ID on an `UnboundedSender<String>`
//! whenever a song starts again with no song change in between: from its
//! completion task for a lap (a track ends and the same song plays again:
//! repeat-one, a one-song queue under Repeat, the same song on the next
//! queue row), and from its play paths for a start by hand
//! (`PlaybackController::signal_started_again`). At login time, the UI takes the
//! corresponding receiver via `AppService::take_loop_receiver()` and registers it
//! here. The `run()` function is then used as an iced subscription that yields
//! `Message::Scrobble(ScrobbleMessage::SongStartedAgain(song_id))` events.
//!
//! Only one receiver is active at a time. Logging out replaces it via
//! `register_receiver`, triggering a fresh subscription identity.

use iced::task::{Never, Sipper};
use tokio::sync::mpsc::UnboundedReceiver;

use super::subscription_slot::SubscriptionSlot;

static SLOT: SubscriptionSlot<String> = SubscriptionSlot::new("LOOP_SUB");

/// Register a loop receiver at login time. Replaces any previously registered
/// receiver. Called once from `handle_login_result` after a successful login.
pub(crate) fn register_receiver(rx: UnboundedReceiver<String>) {
    SLOT.register(rx);
}

/// Run the subscription as an iced subscription. Yields one `String`
/// (song ID) per lap or start by hand. Stalls on channel close (app exit).
pub(crate) fn run() -> impl Sipper<Never, String> {
    SLOT.run()
}
