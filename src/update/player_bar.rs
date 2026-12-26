//! PlayerBar component message handler

use iced::Task;

use crate::{
    Nokkvi,
    app_message::{Message, NavigationMessage, PlaybackMessage},
    widgets::PlayerBarMessage,
};

impl Nokkvi {
    pub(crate) fn handle_player_bar(&mut self, msg: PlayerBarMessage) -> Task<Message> {
        match msg {
            PlayerBarMessage::Play => Task::done(Message::Playback(PlaybackMessage::Play)),
            PlayerBarMessage::Pause => Task::done(Message::Playback(PlaybackMessage::Pause)),
            // No inline Stop button — Stop stays reachable via MPRIS + `nokkvi stop`.
            PlayerBarMessage::NextTrack => {
                Task::done(Message::Playback(PlaybackMessage::NextTrack))
            }
            PlayerBarMessage::PrevTrack => {
                Task::done(Message::Playback(PlaybackMessage::PrevTrack))
            }
            // In place, so the bar the release leaves behind already has the
            // new clock: a drag's end stops drawing the cursor's place in the
            // same step.
            PlayerBarMessage::Seek(pos) => self.handle_seek(pos),
            PlayerBarMessage::VolumeChanged(vol) => {
                Task::done(Message::Playback(PlaybackMessage::VolumeChanged(vol)))
            }
            PlayerBarMessage::VolumeCommitted(vol) => {
                Task::done(Message::Playback(PlaybackMessage::VolumeCommitted(vol)))
            }
            // The settle after this message holds the card's keys, or lets
            // them go (`hold_the_cards_keys`).
            PlayerBarMessage::CardHovered(over) => {
                self.card_hold.over = over;
                Task::none()
            }
            PlayerBarMessage::ToggleRandom => {
                Task::done(Message::Playback(PlaybackMessage::ToggleRandom))
            }
            PlayerBarMessage::ToggleRepeat => {
                Task::done(Message::Playback(PlaybackMessage::ToggleRepeat))
            }
            PlayerBarMessage::ToggleConsume => {
                Task::done(Message::Playback(PlaybackMessage::ToggleConsume))
            }
            PlayerBarMessage::TogglePrivateMode => {
                Task::done(Message::Playback(PlaybackMessage::TogglePrivateMode))
            }
            PlayerBarMessage::ToggleAutoplay => {
                Task::done(Message::Playback(PlaybackMessage::ToggleAutoplay))
            }
            PlayerBarMessage::ToggleEq => {
                Task::done(Message::EqModal(crate::widgets::EqModalMessage::Toggle))
            }
            PlayerBarMessage::ToggleSoundEffects => {
                Task::done(Message::Playback(PlaybackMessage::ToggleSoundEffects))
            }
            PlayerBarMessage::SfxVolumeChanged(vol) => {
                Task::done(Message::Playback(PlaybackMessage::SfxVolumeChanged(vol)))
            }
            PlayerBarMessage::CycleVisualization => {
                Task::done(Message::Playback(PlaybackMessage::CycleVisualization))
            }
            PlayerBarMessage::ToggleCrossfade => {
                Task::done(Message::Playback(PlaybackMessage::ToggleCrossfade))
            }
            PlayerBarMessage::ToggleBitPerfect => {
                Task::done(Message::Playback(PlaybackMessage::ToggleBitPerfect))
            }
            // Handled in place, deliberately NOT through the Crossfade
            // re-dispatch hop: that extra Task indirection is inert in
            // test_app and adds nothing here.
            PlayerBarMessage::ToggleLyrics => self.toggle_lyrics(),
            PlayerBarMessage::ScrollVolume(delta) => Task::done(
                scroll_volume_to_committed_message(self.settings.volume, delta),
            ),
            PlayerBarMessage::ScrollSfxVolume(delta) => Task::done(scroll_sfx_volume_to_message(
                self.settings.sfx_volume,
                delta,
            )),
            PlayerBarMessage::OpenSettings => Task::done(Message::Navigation(
                NavigationMessage::SwitchView(crate::View::Settings),
            )),
            PlayerBarMessage::OpenPlayerStyle => self.show_player_style_row(),
            PlayerBarMessage::GoToQueue => Task::done(Message::Navigation(
                NavigationMessage::SwitchView(crate::View::Queue),
            )),
            PlayerBarMessage::StripClicked => Task::done(Message::StripClicked),
            PlayerBarMessage::StripContextAction(entry) => {
                Task::done(Message::StripContextAction(entry))
            }
            // Handled in place, like `ToggleLyrics`.
            PlayerBarMessage::RateSong(song_id, star) => self.handle_rate_from_card(song_id, star),
            PlayerBarMessage::ToggleLightMode => Task::done(Message::ToggleLightMode),
            // In place, or the close a press sends first would land after the
            // open it sends next, and shut that menu too.
            PlayerBarMessage::SetOpenMenu(next) => self.handle_set_open_menu(next),
            // Opened in place, like `ToggleLyrics`: the re-dispatch hop adds
            // nothing.
            PlayerBarMessage::SwitchAccount => self
                .handle_account_picker(crate::widgets::account_picker::AccountPickerMessage::Open),
            PlayerBarMessage::EditLayout => self.handle_toggle_layout_editor(),
            PlayerBarMessage::About => Task::done(Message::AboutModal(
                crate::widgets::about_modal::AboutModalMessage::Open,
            )),
            PlayerBarMessage::CloseToTray => self.handle_close_to_tray(),
            PlayerBarMessage::Quit => Task::done(Message::QuitApp),
        }
    }
}

/// Map a wheel-scroll delta to the `Message` it should dispatch.
///
/// Wheel scroll over the player bar is a discrete user gesture, not a drag —
/// route through `VolumeCommitted` so each notch force-persists and never
/// gets truncated by the 500 ms `VolumeChanged` throttle. Extracted as a
/// free function so tests can pin the routing variant and the clamp
/// arithmetic without driving the Iced `Task` runtime.
pub(crate) fn scroll_volume_to_committed_message(current_volume: f32, delta: f32) -> Message {
    let new_vol = (current_volume + delta).clamp(0.0, 1.0);
    Message::Playback(PlaybackMessage::VolumeCommitted(new_vol))
}

/// Map an SFX wheel-scroll delta to a `SfxVolumeChanged` message.
///
/// `handle_sfx_volume_changed` is unthrottled (no analog of the music
/// slider's 500 ms `VolumeChanged` throttle), so each notch is itself
/// the committed event — no separate `SfxVolumeCommitted` variant is
/// needed. The free-function form mirrors the music routing so unit
/// tests can pin the clamp arithmetic without driving the iced runtime.
pub(crate) fn scroll_sfx_volume_to_message(current_volume: f32, delta: f32) -> Message {
    let new_vol = (current_volume + delta).clamp(0.0, 1.0);
    Message::Playback(PlaybackMessage::SfxVolumeChanged(new_vol))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn extract_volume(msg: Message) -> f32 {
        match msg {
            Message::Playback(PlaybackMessage::VolumeCommitted(v)) => v,
            other => panic!("expected Message::Playback(VolumeCommitted), got {other:?}"),
        }
    }

    fn extract_sfx_volume(msg: Message) -> f32 {
        match msg {
            Message::Playback(PlaybackMessage::SfxVolumeChanged(v)) => v,
            other => panic!("expected Message::Playback(SfxVolumeChanged), got {other:?}"),
        }
    }

    #[test]
    fn scroll_sfx_volume_routes_to_sfx_volume_changed() {
        // SFX has no throttle, so SfxVolumeChanged IS the commit path —
        // each wheel notch dispatches straight there. The mapper exists
        // so the slider widget can publish a delta instead of an absolute
        // value, avoiding the stale-base bug.
        let v = extract_sfx_volume(scroll_sfx_volume_to_message(0.30, 0.05));
        assert!((v - 0.35).abs() < f32::EPSILON);
    }

    #[test]
    fn scroll_sfx_volume_clamps_at_upper_bound() {
        let v = extract_sfx_volume(scroll_sfx_volume_to_message(0.98, 0.05));
        assert!((v - 1.0).abs() < f32::EPSILON);
    }

    #[test]
    fn scroll_sfx_volume_clamps_at_lower_bound() {
        let v = extract_sfx_volume(scroll_sfx_volume_to_message(0.02, -0.05));
        assert!(v.abs() < f32::EPSILON);
    }

    #[test]
    fn scroll_volume_routes_to_volume_committed() {
        // Pin the bug-fix invariant: wheel scrolls MUST dispatch
        // VolumeCommitted (force-persist) rather than VolumeChanged
        // (throttled). A regression here re-introduces the 500ms
        // truncation bug for wheel events.
        let msg = scroll_volume_to_committed_message(0.30, 0.05);
        let v = extract_volume(msg);
        assert!((v - 0.35).abs() < f32::EPSILON);
    }

    #[test]
    fn scroll_volume_clamps_at_upper_bound() {
        let v = extract_volume(scroll_volume_to_committed_message(0.98, 0.05));
        assert!((v - 1.0).abs() < f32::EPSILON);
    }

    #[test]
    fn scroll_volume_clamps_at_lower_bound() {
        let v = extract_volume(scroll_volume_to_committed_message(0.02, -0.05));
        assert!(v.abs() < f32::EPSILON);
    }
}
