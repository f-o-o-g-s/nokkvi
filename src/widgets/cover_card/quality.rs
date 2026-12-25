//! What the card says of the sound itself: one quiet line with the codec, the
//! bitrate and the bit-perfect badge where the card has the room, and the same
//! in full on the times' tooltips on every card.
//!
//! The words are the metadata strip's (`format_info`, `track_info_strip`), and
//! so is the setting (Format Info). A strip that shows them already keeps them
//! off the card and out of its tooltips (`track_info_strip::FormatPlace`).

use iced::widget::text::{Ellipsis, Wrapping};

use super::*;
use crate::widgets::{
    format_info::format_audio_info_split, player_bar::OutputStatus,
    track_info_strip::bit_perfect_badge,
};

const LINE_SIZE: f32 = 11.0;
const BADGE_SIZE: f32 = 10.0;
/// Between the line and its badge.
const BADGE_GAP: f32 = 8.0;

/// The longest the line usually gets, part by part. What is shown is picked by
/// these and never by the song's own text, so nothing on the line comes and
/// goes from one song to the next.
const CODEC: &str = "FLAC 192.0kHz";
const CODEC_AND_RATE: &str = "FLAC 192.0kHz · 5644kbps";
const BADGE: &str = "RESAMPLED→192k";

/// How much of the line a card has the room for.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub(super) enum Shows {
    Codec,
    CodecAndRate,
    /// ... and the badge, last: it goes on every change of the sample rate
    /// until the output device is read again, and at the free end nothing
    /// moves for it.
    All,
}

fn badge_font() -> iced::Font {
    theme::weighted_ui_font(Weight::Bold)
}

fn line_face() -> TextFace {
    TextFace::new(LINE_SIZE, theme::ui_font())
}

fn badge_face() -> TextFace {
    TextFace::new(BADGE_SIZE, badge_font())
}

impl Shows {
    /// What fits in `room` px; `None` where not even the codec does.
    pub(super) fn in_room(room: f32) -> Option<Self> {
        let line = |text| text_width(text, line_face());
        let badge = || BADGE_GAP + text_width(BADGE, badge_face());
        if room < line(CODEC) {
            None
        } else if room < line(CODEC_AND_RATE) {
            Some(Self::Codec)
        } else if room < line(CODEC_AND_RATE) + badge() {
            Some(Self::CodecAndRate)
        } else {
            Some(Self::All)
        }
    }
}

/// The playing song's codec and sample rate, and its bitrate.
fn format_of(bar: &PlayerBarViewData) -> Option<(String, Option<String>)> {
    format_audio_info_split(
        &bar.format_suffix,
        bar.sample_rate as f32 / 1000.0,
        bar.bitrate,
    )
}

/// The line, as much of it as `shows`; nothing while no song plays.
pub(super) fn line(
    bar: &PlayerBarViewData,
    shows: Shows,
    ink: Ink,
) -> Option<Element<'static, PlayerBarMessage>> {
    let (codec, rate) = format_of(bar)?;
    let line = joined(codec, rate.filter(|_| shows >= Shows::CodecAndRate));
    // The app that holds the device is the tooltip's.
    let badge = bit_perfect_badge(bar.bit_perfect_status, None)
        .filter(|_| shows == Shows::All)
        .map(|(label, _)| {
            text(label)
                .size(BADGE_SIZE)
                .font(badge_font())
                .color(ink.small)
                .wrapping(Wrapping::None)
        });
    let line = text(line)
        .size(LINE_SIZE)
        .font(theme::ui_font())
        .color(ink.small)
        .wrapping(Wrapping::None)
        .ellipsis(Ellipsis::End);
    Some(
        container(
            iced::widget::Row::<Element<'static, _>>::new()
                .push(line.boxed())
                .extend(badge.map(|badge| badge.boxed()))
                .spacing(BADGE_GAP)
                .align_y(Alignment::Center),
        )
        .center_y(Length::Fill)
        .boxed(),
    )
}

/// Whether the line drawn as much as `shown` in `room` px has all of the
/// song's own. [`Shows`] goes by the longest it usually gets, so a rarer one
/// (a bitrate of five figures) may end in an ellipsis there.
pub(super) fn is_whole(bar: &PlayerBarViewData, shown: Option<Shows>, room: f32) -> bool {
    let Some(shown) = shown.filter(|shown| *shown >= Shows::CodecAndRate) else {
        return false;
    };
    let Some((codec, rate)) = format_of(bar) else {
        return true;
    };
    let line = text_width(&joined(codec, rate), line_face());
    let badge = bit_perfect_badge(bar.bit_perfect_status, None)
        .filter(|_| shown == Shows::All)
        .map_or(0.0, |(label, _)| {
            BADGE_GAP + text_width(label.as_ref(), badge_face())
        });
    line + badge <= room
}

/// The codec and sample rate, and the bitrate after them where there is one.
fn joined(codec: String, rate: Option<String>) -> String {
    match rate {
        Some(rate) => format!("{codec} · {rate}"),
        None => codec,
    }
}

/// The elapsed time's tooltip, what the window does not already say: the line
/// unless the card has it `whole`, and with `status` what the output device makes
/// of Bit-Perfect, in the strip's words. `None` with nothing to say, and while
/// a strip on screen says both.
pub(super) fn elapsed_tip(
    bar: &PlayerBarViewData,
    place: FormatPlace,
    whole: bool,
    status: bool,
) -> Option<String> {
    if place == FormatPlace::Strip {
        return None;
    }
    let line = format_of(bar)
        .filter(|_| !whole)
        .map(|(codec, rate)| joined(codec, rate));
    let words = OutputStatus::of(bar)
        .filter(|_| status)
        .map(|status| status.words);
    match (line, words) {
        (Some(line), Some(words)) => Some(format!("{line}\n{words}")),
        (Some(said), None) | (None, Some(said)) => Some(said),
        (None, None) => None,
    }
}

/// The remaining time's tooltip: the song's length.
pub(super) fn remaining_tip(bar: &PlayerBarViewData) -> Option<String> {
    (bar.playback_duration > 0 && !bar.is_radio).then(|| {
        format!(
            "Length: {}",
            widgets::player_bar::clock(bar.playback_duration)
        )
    })
}
