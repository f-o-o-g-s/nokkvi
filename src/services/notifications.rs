//! Desktop notification service: the rating reminder, the rating and favorite
//! confirmations, and what plays (a song change, or the `now-playing` verb).
//!
//! Sends freedesktop notifications (`org.freedesktop.Notifications.Notify`),
//! all of them purely informational: the user rates in Nokkvi itself (hotkey /
//! click). Action buttons were dropped because notification daemons cap how
//! many they render (noctalia, for one, shows only two), so a 1–5 star button
//! row is not portable; a plain reminder behaves identically on every daemon.
//!
//! Unlike [`crate::services::mpris`] (whose `Player` is `!Send` and so needs a
//! dedicated thread), zbus's `Connection` is `Send`, so the service runs as a
//! pure-async Iced subscription on iced's tokio runtime — the same shape as
//! [`crate::services::navidrome_sse`]. The proxy is hand-rolled because zbus is
//! only a transitive dependency elsewhere; promoting it to a direct dep
//! (Cargo.toml) costs no new compiled code.
//!
//! The service always runs, because `nokkvi now-playing` is answered with every
//! notification setting off, but it connects to the session bus only for the
//! first notification it is asked for. A notification that fails is logged at
//! `warn` and dropped, and the next one connects afresh.
//!
//! Two notifications can be up at once, and each kind replaces its own: the
//! rating family shares one id, what plays has another, so a song change never
//! takes down a 30 s rating reminder. The ids belong to the daemon that handed
//! them out: a restarted daemon counts from 1 again, and replacing by a stale
//! id would take over another application's notification, so [`Bus`] forgets
//! both when the name changes hands.

#![cfg_attr(
    not(target_os = "linux"),
    allow(
        dead_code,
        reason = "freedesktop D-Bus notifications are only spawned on Linux"
    )
)]

use std::{borrow::Cow, path::PathBuf, time::Duration};

use iced::task::{Never, Sipper, sipper};
use image::GenericImageView;
use tokio::sync::mpsc;
use tracing::{debug, warn};
use zbus::zvariant::{SerializeDict, Type};

use crate::{services::mpris_art_writer::CoverFile, state::NowPlaying};

/// App icon name — matches the MPRIS `desktop_entry` and the installed
/// `.desktop` id, so the daemon shows the Nokkvi icon.
const NOTIFICATION_APP_ICON: &str = "org.nokkvi.nokkvi";
/// App name reported to the notification daemon.
const NOTIFICATION_APP_NAME: &str = "Nokkvi";
/// Summary line of the reminder.
const NOTIFICATION_SUMMARY: &str = "Rate this track";
/// Summary line of the rate-change confirmation. Distinct from the reminder so
/// the two notifications read differently even though they coalesce.
const NOTIFICATION_RATING_CHANGED_SUMMARY: &str = "Rating updated";
/// Summary line of the love-change confirmation. Distinct from the rate-change
/// summary so the two read differently even though they share the service.
const NOTIFICATION_LOVE_CHANGED_SUMMARY: &str = "Favorite updated";
/// How long (ms) the reminder stays up before the daemon auto-dismisses it.
/// Generous on purpose — the feature exists to catch a user who has drifted to
/// another task. Daemons may override this with their own policy.
const RATING_REMINDER_EXPIRE_MS: i32 = 30_000;
/// How long (ms) the rate-change confirmation stays up. Shorter than the
/// reminder: a confirmation is a transient acknowledgement, not a lingering
/// call to action.
const RATING_CHANGED_EXPIRE_MS: i32 = 5_000;
/// How long (ms) the love-change confirmation stays up. Same rationale as the
/// rate-change confirmation — a transient acknowledgement.
const LOVE_CHANGED_EXPIRE_MS: i32 = 5_000;
/// How long (ms) what plays stays up, like the confirmations.
const NOW_PLAYING_EXPIRE_MS: i32 = 5_000;
/// Longest side of the cover sent with a notification, in pixels. Daemons draw
/// it at 48 to 128 logical pixels.
const COVER_MAX_PX: u32 = 256;
/// How long one bus call may take. A hung daemon would otherwise hold every
/// later notification behind its answer.
const BUS_TIMEOUT: Duration = Duration::from_secs(5);
/// The notification daemon's well-known name.
const DAEMON_NAME: &str = "org.freedesktop.Notifications";

/// Hand-rolled proxy for the freedesktop notification spec. zbus generates the
/// `notify` call from this trait.
#[zbus::proxy(
    interface = "org.freedesktop.Notifications",
    default_service = "org.freedesktop.Notifications",
    default_path = "/org/freedesktop/Notifications"
)]
trait Notifications {
    #[expect(
        clippy::too_many_arguments,
        reason = "the D-Bus Notify method takes eight arguments"
    )]
    fn notify(
        &self,
        app_name: &str,
        replaces_id: u32,
        app_icon: &str,
        summary: &str,
        body: &str,
        actions: &[&str],
        hints: &Hints<'_>,
        expire_timeout: i32,
    ) -> zbus::Result<u32>;

    fn get_capabilities(&self) -> zbus::Result<Vec<String>>;
}

/// The hints of one notification, an `a{sv}` on the wire; an unset one is left
/// out.
#[derive(Debug, Default, SerializeDict, Type)]
#[zvariant(signature = "dict", rename_all = "kebab-case")]
struct Hints<'a> {
    /// Ties the notification to the installed `.desktop` file.
    desktop_entry: Option<&'a str>,
    /// Keeps it out of the notification history. Urgency stays normal: GNOME
    /// Shell never pops up a low-urgency notification (`messageTray.js`,
    /// `_onNotificationRequestBanner`).
    transient: Option<bool>,
    /// A song is already sounding.
    suppress_sound: Option<bool>,
    image_data: Option<ImageData>,
}

/// The spec's `image-data` hint, `(iiibiiay)`: raw pixels, so the daemon reads
/// no file. The cover's file is full size and goes when the next one lands.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, Type)]
struct ImageData {
    width: i32,
    height: i32,
    rowstride: i32,
    has_alpha: bool,
    bits_per_sample: i32,
    channels: i32,
    data: Vec<u8>,
}

/// Decode a cover and shrink it to [`COVER_MAX_PX`]. Transparency is kept where
/// the image has any; `None` for bytes that are no image.
fn cover_pixels(bytes: &[u8]) -> Option<ImageData> {
    let cover = image::load_from_memory(bytes)
        .inspect_err(|e| debug!(" [NOTIFY] Cover does not decode: {e}"))
        .ok()?;
    let cover = if cover.width().max(cover.height()) > COVER_MAX_PX {
        cover.thumbnail(COVER_MAX_PX, COVER_MAX_PX)
    } else {
        cover
    };
    let (width, height) = cover.dimensions();
    let has_alpha = cover.color().has_alpha();
    let (channels, data) = if has_alpha {
        (4, cover.into_rgba8().into_raw())
    } else {
        (3, cover.into_rgb8().into_raw())
    };
    // Both sides are at most COVER_MAX_PX, so every product fits.
    Some(ImageData {
        width: i32::try_from(width).ok()?,
        height: i32::try_from(height).ok()?,
        rowstride: i32::try_from(width * channels).ok()?,
        has_alpha,
        bits_per_sample: 8,
        channels: i32::try_from(channels).ok()?,
        data,
    })
}

/// Read and shrink the cover at `path` off the async threads. `None` (a file
/// that is gone by now, or no image) shows the app icon.
async fn load_cover(path: PathBuf) -> Option<ImageData> {
    let bytes = tokio::fs::read(&path)
        .await
        .inspect_err(|e| debug!(" [NOTIFY] Cover not readable: {e}"))
        .ok()?;
    tokio::task::spawn_blocking(move || cover_pixels(&bytes))
        .await
        .inspect_err(|e| warn!(" [NOTIFY] Cover decode ended early: {e}"))
        .ok()?
}

/// The heading over what plays.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum NowPlayingHeading {
    NowPlaying,
    Paused,
    NotPlaying,
}

impl NowPlayingHeading {
    const fn text(self) -> &'static str {
        match self {
            Self::NowPlaying => "Now Playing",
            Self::Paused => "Paused",
            Self::NotPlaying => "Not Playing",
        }
    }
}

/// Commands sent from the app to the notification service.
#[expect(
    clippy::enum_variant_names,
    reason = "the Show prefix pairs each command with its show_* connection method"
)]
#[derive(Debug, Clone)]
pub(crate) enum NotificationCommand {
    /// Show (or coalesce-replace) the rate-this-track reminder.
    ShowRatingReminder { title: String, artist: String },
    /// Show (or coalesce-replace) a confirmation of the new rating, fired when
    /// the user rates via a hotkey or the `nokkvi rate` IPC verb.
    ShowRatingChanged {
        title: String,
        artist: String,
        rating: u32,
    },
    /// Show (or coalesce-replace) a confirmation that a track was loved or
    /// unloved, fired when the user toggles love via the love hotkey or the
    /// `nokkvi love` IPC verb.
    ShowLoveChanged {
        title: String,
        artist: String,
        loved: bool,
    },
    /// Show (or replace) what plays. `None` under "Not Playing".
    ShowNowPlaying {
        heading: NowPlayingHeading,
        playing: Option<NowPlaying>,
    },
}

/// Handle used by the app to push reminders to the notification service.
///
/// Clone freely; sends are non-blocking. Held as `Option<_>` on the root state
/// and populated by [`NotificationEvent::Connected`].
#[derive(Debug, Clone)]
pub struct NotificationConnection {
    sender: mpsc::UnboundedSender<NotificationCommand>,
}

impl NotificationConnection {
    /// Queue a command for the notification service. A closed channel means
    /// the service has ended (shutdown), so it is dropped.
    fn send(&self, command: NotificationCommand) {
        if self.sender.send(command).is_err() {
            debug!("notification service gone; dropped a notification");
        }
    }

    /// Show (or coalesce-replace) the rate reminder for the given track.
    pub(crate) fn show_rating_reminder(&self, title: String, artist: String) {
        self.send(NotificationCommand::ShowRatingReminder { title, artist });
    }

    /// Show (or coalesce-replace) a confirmation of the new 0..=5 rating for
    /// the given track.
    pub(crate) fn show_rating_changed(&self, title: String, artist: String, rating: u32) {
        self.send(NotificationCommand::ShowRatingChanged {
            title,
            artist,
            rating,
        });
    }

    /// Show (or coalesce-replace) a confirmation that the given track was loved
    /// (`loved == true`) or unloved (`loved == false`).
    pub(crate) fn show_love_changed(&self, title: String, artist: String, loved: bool) {
        self.send(NotificationCommand::ShowLoveChanged {
            title,
            artist,
            loved,
        });
    }

    /// Show (or replace) what plays under `heading`.
    pub(crate) fn show_now_playing(&self, heading: NowPlayingHeading, playing: Option<NowPlaying>) {
        self.send(NotificationCommand::ShowNowPlaying { heading, playing });
    }

    /// A connection whose commands the test reads.
    #[cfg(test)]
    pub(crate) fn for_test() -> (Self, mpsc::UnboundedReceiver<NotificationCommand>) {
        let (sender, receiver) = mpsc::unbounded_channel();
        (Self { sender }, receiver)
    }
}

/// Events emitted from the notification service back to the app.
#[derive(Debug, Clone)]
pub enum NotificationEvent {
    /// Service connected; carries the handle for pushing reminders.
    Connected(NotificationConnection),
}

/// Build the reminder body from the track's title and artist.
fn reminder_body(title: &str, artist: &str) -> String {
    if artist.is_empty() {
        title.to_string()
    } else {
        format!("{title} · {artist}")
    }
}

/// Build the body for what plays: the title and the artist, and under a
/// station's track the station's name.
fn now_playing_body(playing: &NowPlaying) -> String {
    let track = reminder_body(&playing.title, &playing.artist);
    match &playing.station {
        Some(station) => format!("{track}\n{station}"),
        None => track,
    }
}

/// A body as a daemon that renders markup must be given it.
fn escape_markup(body: &str) -> Cow<'_, str> {
    if !body.contains(['&', '<', '>']) {
        return Cow::Borrowed(body);
    }
    Cow::Owned(
        body.replace('&', "&amp;")
            .replace('<', "&lt;")
            .replace('>', "&gt;"),
    )
}

/// Build the rate-change confirmation body from the track, its artist, and the
/// new 0..=5 rating. A `rating` of 0 means the rating was cleared, which reads
/// as "Rating cleared" rather than "0/5" so an away user does not mistake it
/// for a never-rated track. The non-zero form pairs a star glyph row with the
/// explicit `N/5` count: the glyphs give at-a-glance shape, the number stays
/// unambiguous on daemons that render ★/☆ alike and for screen readers.
fn rating_changed_body(title: &str, artist: &str, rating: u32) -> String {
    let tail = reminder_body(title, artist);
    if rating == 0 {
        return format!("☆☆☆☆☆ · Rating cleared · {tail}");
    }
    let filled = rating.min(5) as usize;
    let stars: String = "★".repeat(filled) + &"☆".repeat(5 - filled);
    format!("{stars} · {rating}/5 · {tail}")
}

/// Build the love-change confirmation body from the track, its artist, and the
/// new love state. Pairs a heart glyph with the explicit "Loved"/"Unloved"
/// word: the glyph gives at-a-glance shape, the word stays unambiguous on
/// daemons that render ♥/♡ alike and for screen readers.
fn love_changed_body(title: &str, artist: &str, loved: bool) -> String {
    let tail = reminder_body(title, artist);
    if loved {
        format!("♥ Loved · {tail}")
    } else {
        format!("♡ Unloved · {tail}")
    }
}

/// Which notification on screen a command replaces.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Slot {
    /// The rating reminder and the rating and favorite confirmations.
    Rating,
    /// What plays.
    NowPlaying,
}

/// One notification, ready but for its cover.
#[derive(Debug, PartialEq, Eq)]
struct Content {
    slot: Slot,
    summary: &'static str,
    body: String,
    expire_ms: i32,
    /// The cover's file.
    cover: Option<PathBuf>,
}

impl NotificationCommand {
    fn into_content(self) -> Content {
        let rating = |summary, body, expire_ms| Content {
            slot: Slot::Rating,
            summary,
            body,
            expire_ms,
            cover: None,
        };
        match self {
            Self::ShowRatingReminder { title, artist } => rating(
                NOTIFICATION_SUMMARY,
                reminder_body(&title, &artist),
                RATING_REMINDER_EXPIRE_MS,
            ),
            Self::ShowRatingChanged {
                title,
                artist,
                rating: stars,
            } => rating(
                NOTIFICATION_RATING_CHANGED_SUMMARY,
                rating_changed_body(&title, &artist, stars),
                RATING_CHANGED_EXPIRE_MS,
            ),
            Self::ShowLoveChanged {
                title,
                artist,
                loved,
            } => rating(
                NOTIFICATION_LOVE_CHANGED_SUMMARY,
                love_changed_body(&title, &artist, loved),
                LOVE_CHANGED_EXPIRE_MS,
            ),
            Self::ShowNowPlaying { heading, playing } => Content {
                slot: Slot::NowPlaying,
                summary: heading.text(),
                body: playing.as_ref().map(now_playing_body).unwrap_or_default(),
                expire_ms: NOW_PLAYING_EXPIRE_MS,
                cover: playing.and_then(|playing| match playing.cover {
                    CoverFile::Ready(path) => Some(path),
                    CoverFile::Loading | CoverFile::None => None,
                }),
            },
        }
    }
}

/// The session bus and what is known of the notification daemon on it.
struct Bus {
    daemon: NotificationsProxy<'static>,
    names: zbus::fdo::DBusProxy<'static>,
    /// The connection that owned the daemon's name last time.
    owner: Option<zbus::names::OwnedUniqueName>,
    /// Whether the daemon renders markup in a body.
    body_markup: bool,
    /// Id of the last notification of each slot, 0 for none.
    rating_id: u32,
    now_playing_id: u32,
}

impl Bus {
    async fn connect() -> zbus::Result<Self> {
        let connection = zbus::connection::Builder::session()?
            .method_timeout(BUS_TIMEOUT)
            .build()
            .await?;
        Ok(Self {
            daemon: NotificationsProxy::new(&connection).await?,
            names: zbus::fdo::DBusProxy::new(&connection).await?,
            owner: None,
            body_markup: false,
            rating_id: 0,
            now_playing_id: 0,
        })
    }

    /// Who owns the daemon's name; `None` while nobody does (a daemon the bus
    /// starts on the first call).
    async fn daemon_owner(&self) -> Option<zbus::names::OwnedUniqueName> {
        let name = zbus::names::BusName::try_from(DAEMON_NAME).ok()?;
        self.names.get_name_owner(name).await.ok()
    }

    /// Meet the daemon, when it is another one than last time: its
    /// capabilities are asked and the ids its predecessor handed out dropped.
    async fn meet_daemon(&mut self) -> zbus::Result<()> {
        let owner = self.daemon_owner().await;
        if owner.is_some() && owner == self.owner {
            return Ok(());
        }
        let capabilities = self.daemon.get_capabilities().await?;
        self.body_markup = capabilities.iter().any(|c| c == "body-markup");
        self.rating_id = 0;
        self.now_playing_id = 0;
        // Asked again: the call above may have started it.
        self.owner = self.daemon_owner().await;
        debug!(
            " [NOTIFY] Notification daemon: body markup {}",
            self.body_markup
        );
        Ok(())
    }

    async fn show(&mut self, content: Content) -> zbus::Result<()> {
        self.meet_daemon().await?;
        let image_data = match content.cover {
            Some(path) => load_cover(path).await,
            None => None,
        };
        let hints = match content.slot {
            Slot::Rating => Hints::default(),
            Slot::NowPlaying => Hints {
                desktop_entry: Some(NOTIFICATION_APP_ICON),
                transient: Some(true),
                suppress_sound: Some(true),
                image_data,
            },
        };
        let body = if self.body_markup {
            escape_markup(&content.body)
        } else {
            Cow::Borrowed(content.body.as_str())
        };
        let replaces_id = match content.slot {
            Slot::Rating => self.rating_id,
            Slot::NowPlaying => self.now_playing_id,
        };
        let id = self
            .daemon
            .notify(
                NOTIFICATION_APP_NAME,
                replaces_id,
                NOTIFICATION_APP_ICON,
                content.summary,
                &body,
                &[],
                &hints,
                content.expire_ms,
            )
            .await?;
        match content.slot {
            Slot::Rating => self.rating_id = id,
            Slot::NowPlaying => self.now_playing_id = id,
        }
        Ok(())
    }
}

/// Connect to the session bus, bounded like every call on it.
async fn connect() -> Option<Bus> {
    match tokio::time::timeout(BUS_TIMEOUT, Bus::connect()).await {
        Ok(Ok(bus)) => Some(bus),
        Ok(Err(e)) => {
            warn!(" [NOTIFY] No session bus; notification dropped: {e}");
            None
        }
        Err(_elapsed) => {
            warn!(" [NOTIFY] The session bus did not answer; notification dropped");
            None
        }
    }
}

/// Run the notification service as an Iced subscription.
pub(crate) fn run() -> impl Sipper<Never, NotificationEvent> {
    sipper(async |mut output| {
        let (cmd_tx, mut cmd_rx) = mpsc::unbounded_channel::<NotificationCommand>();
        output
            .send(NotificationEvent::Connected(NotificationConnection {
                sender: cmd_tx,
            }))
            .await;

        let mut bus: Option<Bus> = None;
        while let Some(command) = cmd_rx.recv().await {
            let mut live = match bus.take() {
                Some(live) => live,
                None => match connect().await {
                    Some(fresh) => fresh,
                    None => continue,
                },
            };
            match live.show(command.into_content()).await {
                Ok(()) => bus = Some(live),
                // Dropped with its connection; the next one connects afresh.
                Err(e) => warn!(" [NOTIFY] Notification failed: {e}"),
            }
        }

        debug!(" [NOTIFY] Command channel closed; service ending");
        std::future::pending::<Never>().await
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reminder_body_joins_title_and_artist() {
        assert_eq!(reminder_body("Song", "Artist"), "Song · Artist");
    }

    #[test]
    fn reminder_body_omits_separator_when_artist_blank() {
        assert_eq!(reminder_body("Song", ""), "Song");
    }

    #[test]
    fn rating_changed_body_renders_stars_and_count() {
        assert_eq!(
            rating_changed_body("Song", "Artist", 4),
            "★★★★☆ · 4/5 · Song · Artist"
        );
    }

    #[test]
    fn rating_changed_body_full_marks() {
        assert_eq!(
            rating_changed_body("Song", "Artist", 5),
            "★★★★★ · 5/5 · Song · Artist"
        );
    }

    #[test]
    fn rating_changed_body_cleared_reads_as_cleared_not_zero() {
        assert_eq!(
            rating_changed_body("Song", "Artist", 0),
            "☆☆☆☆☆ · Rating cleared · Song · Artist"
        );
    }

    #[test]
    fn rating_changed_body_omits_artist_when_blank() {
        // An artist item (rated via hotkey) carries an empty artist field.
        assert_eq!(
            rating_changed_body("Radiohead", "", 5),
            "★★★★★ · 5/5 · Radiohead"
        );
    }

    #[test]
    fn love_changed_body_loved_reads_as_loved() {
        assert_eq!(
            love_changed_body("Song", "Artist", true),
            "♥ Loved · Song · Artist"
        );
    }

    #[test]
    fn love_changed_body_unloved_reads_as_unloved() {
        assert_eq!(
            love_changed_body("Song", "Artist", false),
            "♡ Unloved · Song · Artist"
        );
    }

    #[test]
    fn love_changed_body_omits_artist_when_blank() {
        // An artist item (loved via hotkey) carries an empty artist field.
        assert_eq!(
            love_changed_body("Radiohead", "", true),
            "♥ Loved · Radiohead"
        );
    }

    fn playing(title: &str, artist: &str, station: Option<&str>) -> NowPlaying {
        NowPlaying {
            item: crate::state::PlayingItem::Song {
                entry_id: 1,
                song_id: "s".to_string(),
            },
            title: title.to_string(),
            artist: artist.to_string(),
            station: station.map(str::to_owned),
            cover: CoverFile::None,
        }
    }

    #[test]
    fn now_playing_body_is_title_and_artist_and_the_station_under_them() {
        assert_eq!(
            now_playing_body(&playing("Song", "Artist", None)),
            "Song · Artist"
        );
        assert_eq!(
            now_playing_body(&playing("Song", "Artist", Some("Radio"))),
            "Song · Artist\nRadio"
        );
        assert_eq!(now_playing_body(&playing("Radio", "", None)), "Radio");
    }

    #[test]
    fn what_plays_has_its_own_slot_and_heading() {
        let cover = PathBuf::from("/covers/a.jpg");
        let content = NotificationCommand::ShowNowPlaying {
            heading: NowPlayingHeading::NowPlaying,
            playing: Some(NowPlaying {
                cover: CoverFile::Ready(cover.clone()),
                ..playing("Song", "Artist", None)
            }),
        }
        .into_content();
        assert_eq!(
            content,
            Content {
                slot: Slot::NowPlaying,
                summary: "Now Playing",
                body: "Song · Artist".to_string(),
                expire_ms: NOW_PLAYING_EXPIRE_MS,
                cover: Some(cover),
            }
        );
        let reminder = NotificationCommand::ShowRatingReminder {
            title: "Song".to_string(),
            artist: "Artist".to_string(),
        }
        .into_content();
        assert_eq!(reminder.slot, Slot::Rating);
    }

    #[test]
    fn a_cover_still_on_its_way_shows_none() {
        for cover in [CoverFile::Loading, CoverFile::None] {
            let content = NotificationCommand::ShowNowPlaying {
                heading: NowPlayingHeading::Paused,
                playing: Some(NowPlaying {
                    cover,
                    ..playing("Song", "Artist", None)
                }),
            }
            .into_content();
            assert_eq!((content.summary, content.cover), ("Paused", None));
        }
    }

    #[test]
    fn nothing_playing_is_a_heading_alone() {
        let content = NotificationCommand::ShowNowPlaying {
            heading: NowPlayingHeading::NotPlaying,
            playing: None,
        }
        .into_content();
        assert_eq!(content.summary, "Not Playing");
        assert_eq!(content.body, "");
        assert_eq!(content.cover, None);
    }

    #[test]
    fn markup_is_escaped_whole() {
        assert_eq!(
            escape_markup("Simon & Garfunkel · <3 <b>x</b>"),
            "Simon &amp; Garfunkel · &lt;3 &lt;b&gt;x&lt;/b&gt;"
        );
        assert!(matches!(escape_markup("Plain"), Cow::Borrowed("Plain")));
    }

    /// A PNG of `width` x `height` with `color` in every pixel.
    fn png(image: &image::DynamicImage) -> Vec<u8> {
        let mut bytes = std::io::Cursor::new(Vec::new());
        image.write_to(&mut bytes, image::ImageFormat::Png).unwrap();
        bytes.into_inner()
    }

    #[test]
    fn a_large_cover_is_shrunk_and_keeps_its_shape() {
        let wide = image::RgbImage::from_pixel(1000, 500, image::Rgb([10, 20, 30]));
        let pixels = cover_pixels(&png(&wide.into())).unwrap();
        assert_eq!((pixels.width, pixels.height), (256, 128));
        assert_eq!((pixels.channels, pixels.has_alpha), (3, false));
        assert_eq!(pixels.bits_per_sample, 8);
        // Rows are packed: no padding between them.
        assert_eq!(pixels.rowstride, 256 * 3);
        assert_eq!(pixels.data.len(), 256 * 128 * 3);
        assert_eq!(&pixels.data[..3], &[10, 20, 30]);
    }

    #[test]
    fn a_small_cover_is_sent_as_it_is() {
        let small = image::RgbImage::from_pixel(90, 91, image::Rgb([1, 2, 3]));
        let pixels = cover_pixels(&png(&small.into())).unwrap();
        assert_eq!((pixels.width, pixels.height), (90, 91));
        assert_eq!(pixels.rowstride, 270);
        assert_eq!(pixels.data.len(), 90 * 91 * 3);
    }

    #[test]
    fn a_transparent_cover_keeps_its_alpha() {
        let clear = image::RgbaImage::from_pixel(64, 64, image::Rgba([9, 8, 7, 0]));
        let pixels = cover_pixels(&png(&clear.into())).unwrap();
        assert_eq!((pixels.channels, pixels.has_alpha), (4, true));
        assert_eq!(pixels.rowstride, 64 * 4);
        assert_eq!(pixels.data.len(), 64 * 64 * 4);
        assert_eq!(&pixels.data[..4], &[9, 8, 7, 0]);
    }

    #[test]
    fn bytes_that_are_no_image_are_no_cover() {
        assert_eq!(cover_pixels(b"<html>not found</html>"), None);
        assert_eq!(cover_pixels(b""), None);
    }

    /// What goes over the wire, read back as a daemon reads it.
    #[test]
    fn hints_are_a_dict_of_variants_with_the_specs_names() {
        use std::collections::HashMap;

        use zbus::zvariant::{LE, OwnedValue, serialized::Context, to_bytes};

        let context = Context::new_dbus(LE, 0);
        let read = |hints: &Hints<'_>| -> HashMap<String, OwnedValue> {
            let bytes = to_bytes(context, hints).unwrap();
            bytes.deserialize().unwrap().0
        };
        assert!(read(&Hints::default()).is_empty(), "unset hints stay out");

        let hints = read(&Hints {
            desktop_entry: Some(NOTIFICATION_APP_ICON),
            transient: Some(true),
            suppress_sound: Some(true),
            image_data: Some(ImageData {
                width: 1,
                height: 2,
                rowstride: 3,
                has_alpha: false,
                bits_per_sample: 8,
                channels: 3,
                data: vec![1, 2, 3, 4, 5, 6],
            }),
        });
        let signature = |name: &str| hints.get(name).unwrap().value_signature().to_string();
        assert_eq!(signature("desktop-entry"), "s");
        assert_eq!(signature("transient"), "b");
        assert_eq!(signature("suppress-sound"), "b");
        assert_eq!(signature("image-data"), "(iiibiiay)");
        assert_eq!(hints.len(), 4);
        assert_eq!(<Hints<'_> as Type>::SIGNATURE.to_string(), "a{sv}");
    }
}
