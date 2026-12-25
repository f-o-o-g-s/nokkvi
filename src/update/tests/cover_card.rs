//! The Now Playing card's handlers (ui-cover-card.md "Tests"): where it sits
//! and when it shows (`mod card`), and its own menu (`mod card_menu`). The
//! lifted bar's tests and most of the helpers both files build on are in
//! `bar_over_cover.rs`; its menu tests build on `card::card_app` from here.

use nokkvi_data::types::pane_layout::PanelKind;

use super::bar_over_cover::*;
use crate::{
    View,
    app_message::LayoutMessage,
    update::bar_over_cover::{BarHost, BarPlace},
};

// ============================================================================
// The Now Playing card (Over the Cover's Card style)
// ============================================================================

pub(super) mod card {
    use std::time::{Duration, Instant};

    use iced::Point;
    use nokkvi_data::types::player_settings::{
        CoverCardPosition, CoverCardSurface, CoverPaneFit, OverCoverStyle,
    };

    use super::*;
    use crate::{
        app_message::{CrossPaneDragMessage, Message, OpenMenu},
        state::{HIDE_DELAY, SLIDE_DURATION},
        update::{
            bar_over_cover::{CARD_MIN_COVER_WIDTH, CardPlace, LEAVE_DELAY, TOAST_BAND, tick},
            cover_card::GROUND_FADE,
        },
        widgets::cover_card::card_rect,
    };

    const EPS: Duration = Duration::from_millis(5);
    /// The shipped Card Surface.
    const TINTED: CoverCardSurface = CoverCardSurface::Tinted;

    /// [`super::app`] in the Card style, the shipped one.
    pub(in crate::update::tests) fn card_app(view: View, spec: &str, over: bool) -> crate::Nokkvi {
        styled_app(view, spec, over, OverCoverStyle::Card)
    }

    /// [`card_app`] focused, every hold released, the card down at rest.
    fn quiet(view: View, spec: &str) -> crate::Nokkvi {
        super::auto_hide::quiet(OverCoverStyle::Card, view, spec)
    }

    /// The card up at rest.
    fn shown(app: &mut crate::Nokkvi) {
        app.lifted_bar.chrome = crate::state::ChromeMotion::Shown {
            since: Instant::now() - SLIDE_DURATION * 4,
            from: 1.0,
        };
    }

    fn place(app: &crate::Nokkvi) -> CardPlace {
        app.cover_card_place().expect("a card")
    }

    #[test]
    fn the_card_sits_on_the_cover_that_hosts_the_bar_and_the_bar_style_draws_none() {
        let _guard = BarGuard::take();
        assert_eq!(
            crate::test_helpers::test_app()
                .settings
                .player_bar_over_cover_style,
            OverCoverStyle::Card,
            "Card is the shipped style"
        );
        let mut app = card_app(View::Albums, NOW_PLAYING_BESIDE, true);
        let place = place(&app);
        let host = place.host.expect("on a cover");
        assert_eq!(
            BarPlace::OverCover(host),
            host_pane(&app, PanelKind::NowPlaying)
        );
        assert_eq!(place.position, CoverCardPosition::Bottom);

        app.settings.player_bar_over_cover_style = OverCoverStyle::Bar;
        assert_eq!(app.cover_card_place(), None);
    }

    /// Tinted draws Theme over a cover that is not the playing one
    /// (`cover_card_ground` reads this): the playing cover's colour over
    /// the view's album would be another album's.
    #[test]
    fn a_card_over_the_views_album_knows_it_is_not_the_playing_cover() {
        let _guard = BarGuard::take();
        let app = card_app(View::Albums, "row(60, main, browsing-art)", true);
        let place = place(&app);
        assert_eq!(place.position, CoverCardPosition::Top);
        assert!(!app.host_shows_playing_cover(place.host.expect("a cover")));

        let app = card_app(View::Albums, NOW_PLAYING_BESIDE, true);
        assert!(app.host_shows_playing_cover(super::card::place(&app).host.expect("a cover")));
    }

    #[test]
    fn with_the_setting_off_there_is_no_card() {
        let _guard = BarGuard::take();
        let app = card_app(View::Albums, NOW_PLAYING_BESIDE, false);
        assert_eq!(app.cover_card_place(), None);
        assert_eq!(app.cover_card_rect(Instant::now()), None);
    }

    #[test]
    fn a_native_cover_puts_the_card_on_its_centred_square_and_a_crop_on_the_whole_pane() {
        let _guard = BarGuard::take();
        crate::theme::set_cover_pane_fit(CoverPaneFit::Native);
        // A wide, short pane: its Native cover is a square as tall as it.
        let app = card_app(View::Albums, "col(60, main, now-playing)", true);
        let place = place(&app);
        let pane = app.lifted_bar_host_rect(place.host.expect("a cover"));
        assert!(pane.width > pane.height);
        assert_eq!(place.area.width, pane.height);
        assert_eq!(place.area.height, pane.height);
        assert!((place.area.center_x() - pane.center_x()).abs() < 0.5);

        crate::theme::set_cover_pane_fit(CoverPaneFit::Crop);
        let app = card_app(View::Albums, "col(60, main, now-playing)", true);
        let place = super::card::place(&app);
        assert_eq!(
            place.area,
            app.lifted_bar_host_rect(place.host.expect("a cover"))
        );
    }

    /// Browsing Art following a view draws the view's album at Cover Pane
    /// Fit, whatever Cover Art says of the playing cover, so the card takes
    /// that shape: under Hide Everywhere it took the playing cover's Fill and
    /// spanned the pane over the band beside a Native square.
    #[test]
    fn browsing_art_on_a_view_puts_the_card_on_the_views_cover() {
        let _guard = BarGuard::take();
        let cover_art = crate::theme::artwork_cover();
        crate::theme::set_artwork_cover(
            nokkvi_data::types::player_settings::ArtworkCover::HideEverywhere,
        );
        crate::theme::set_cover_pane_fit(CoverPaneFit::Native);
        let app = card_app(View::Albums, "col(60, main, browsing-art)", true);
        let subject = app.artwork_pane_subject();
        let place = app.cover_card_place();
        crate::theme::set_artwork_cover(cover_art);
        assert_eq!(subject, Some(crate::state::ArtSubject::View(View::Albums)));
        let place = place.expect("a card");
        let pane = app.lifted_bar_host_rect(place.host.expect("a cover"));
        assert!(pane.width > pane.height);
        assert_eq!(place.area.width, pane.height, "the album's square");
        assert!((place.area.center_x() - pane.center_x()).abs() < 0.5);
    }

    // ── Where it goes ───────────────────────────────────────────────────

    /// The card is narrower than the bar and sits on the cover: a cover pane
    /// too narrow for the bar hosts the card, one under
    /// `CARD_MIN_COVER_WIDTH` floats it, and so does a cover too short for
    /// the card and its gutters.
    #[test]
    fn the_card_takes_covers_by_its_own_size_and_floats_off_the_rest() {
        let _guard = BarGuard::take();
        crate::theme::set_cover_pane_fit(CoverPaneFit::Native);
        // ~480 px: too narrow for the bar, room for the card.
        let spec = "row(75, main, now-playing)";
        assert_eq!(
            app(View::Albums, spec, true).bar_place(),
            BarPlace::Floating
        );
        let app = card_app(View::Albums, spec, true);
        assert_eq!(app.bar_place(), host_pane(&app, PanelKind::NowPlaying));

        // ~250 px: under the card's floor.
        let app = card_app(View::Albums, "row(87, main, now-playing)", true);
        let pane = app.layout.pane_of(PanelKind::NowPlaying).expect("held");
        assert!(app.pane_body_rect(pane).width < CARD_MIN_COVER_WIDTH);
        assert_eq!(app.bar_place(), BarPlace::Floating);
        let place = super::card::place(&app);
        assert_eq!(place.host, None);
        assert_eq!(place.area, app.floating_bar_rect());
        assert_eq!(place.position, CoverCardPosition::Bottom);

        // A wide pane 150 px tall: its square is shorter than the card and
        // its gutters (the bar would sit on its Crop cover).
        let mut app = card_app(View::Albums, "col(86, main, now-playing)", true);
        let _ = app.handle_window_resized(1920.0, 1080.0);
        let _ = app.settle_pane_layout();
        let pane = app.layout.pane_of(PanelKind::NowPlaying).expect("held");
        let body = app.pane_body_rect(pane);
        assert!(body.height < 200.0, "{body:?}");
        assert_eq!(app.bar_place(), BarPlace::Floating);
    }

    /// With the setting off, the menus' door in names the cover the style in
    /// force would take once it is on: the card's rule for the Card style
    /// (a ~480 px cover the bar passes over).
    #[test]
    fn with_the_setting_off_the_door_in_follows_the_style() {
        let _guard = BarGuard::take();
        crate::theme::set_cover_pane_fit(CoverPaneFit::Native);
        let spec = "row(75, main, now-playing)";
        let app = card_app(View::Albums, spec, false);
        assert_eq!(app.bar_place(), BarPlace::Docked);
        assert!(app.panel_could_host_bar(PanelKind::NowPlaying));
        assert_eq!(
            card_app(View::Albums, spec, true).bar_place(),
            host_pane(&app, PanelKind::NowPlaying)
        );
        // The Bar style keeps the bar's rule.
        assert!(!super::app(View::Albums, spec, false).panel_could_host_bar(PanelKind::NowPlaying));
    }

    /// A short wide cover (a strip along the window's bottom) hosts the
    /// compact card with tighter gutters, inside the cover, where the full
    /// card with its usual gutters would have floated over the strip and
    /// the list above it.
    #[test]
    fn a_short_wide_cover_hosts_the_compact_card_inside_it() {
        let _guard = BarGuard::take();
        crate::theme::set_cover_pane_fit(CoverPaneFit::Stretch);
        let mut app = quiet(View::Albums, "col(84, main, now-playing)");
        let cover = place(&app).area;
        assert!(cover.height < 200.0 && cover.width > 1000.0, "{cover:?}");
        assert_eq!(app.bar_place(), host_pane(&app, PanelKind::NowPlaying));
        shown(&mut app);
        let card = app.lifted_bar_rect(Instant::now()).expect("drawn");
        assert!(
            (card.height - 132.0).abs() < 0.01,
            "the compact rows: {card:?}"
        );
        assert!(card.y > cover.y && card.y + card.height < cover.y + cover.height);
    }

    /// The card always names the song: one that changes by itself brings it
    /// up wherever the strip is drawn (the bar's rule reads the strip).
    #[test]
    fn a_new_song_brings_the_card_up_wherever_the_strip_is() {
        use nokkvi_data::types::player_settings::TrackInfoDisplay;
        let _guard = BarGuard::take();
        let mut app = quiet(View::Albums, NOW_PLAYING_BESIDE);
        crate::theme::set_track_info_display(TrackInfoDisplay::TopBar);
        assert!(!crate::theme::lifted_bar_names_song());
        app.scrobble.tracked_song_id = Some("first".into());
        app.note_bar_changes();
        assert!(!app.lifted_bar_target(Instant::now()), "the first song");
        app.scrobble.tracked_song_id = Some("second".into());
        app.note_bar_changes();
        assert!(app.lifted_bar_target(Instant::now()), "a new song");
    }

    // ── The Tinted ground's read ────────────────────────────────────────

    /// `app` playing station `id`, its logo's mini (and large) cached.
    pub(in crate::update::tests) fn playing_station(
        app: &mut crate::Nokkvi,
        id: &str,
        large: bool,
    ) -> String {
        use iced::widget::image::Handle;
        app.active_playback =
            crate::state::ActivePlayback::Radio(crate::state::RadioPlaybackState {
                station: nokkvi_data::types::radio_station::RadioStation {
                    id: id.into(),
                    name: id.into(),
                    stream_url: "http://example.invalid/stream".into(),
                    home_page_url: None,
                    cover_art: None,
                },
                icy_artist: None,
                icy_title: None,
                icy_url: None,
            });
        let pixel = || Handle::from_rgba(1, 1, vec![200, 40, 40, 255]);
        if !app.artwork.radio_art.contains(&id.to_string()) {
            app.artwork.radio_art.put(id.into(), pixel());
        }
        if large {
            app.artwork.radio_large_art.put(id.into(), pixel());
        }
        format!("radio:{id}")
    }

    fn mini_id(app: &crate::Nokkvi, id: &str) -> iced::advanced::image::Id {
        app.artwork
            .radio_art
            .peek(&id.to_string())
            .expect("cached")
            .id()
    }

    fn read(owner: &str, source_id: iced::advanced::image::Id) -> crate::state::CoverCardTint {
        crate::state::CoverCardTint {
            owner: owner.into(),
            source_id,
            tint: Some((iced::Color::BLACK, iced::Color::WHITE)),
            arrived: Instant::now(),
        }
    }

    /// The card takes the tone its text reads on: Nord has no light colours,
    /// so in light mode too its card is the dark one.
    #[test]
    fn a_tinted_card_goes_by_its_text_and_not_by_the_mode() {
        use crate::widgets::cover_card::CardGround;
        struct Look(bool);
        impl Drop for Look {
            fn drop(&mut self) {
                crate::theme::set_light_mode(self.0);
                crate::theme::reload_theme();
            }
        }
        let _guard = BarGuard::take();
        let _look = Look(crate::theme::is_light_mode());
        let mut app = quiet(View::Albums, NOW_PLAYING_BESIDE);
        app.settings.player_bar_card_surface = TINTED;
        let owner = playing_station(&mut app, "s", false);
        let mini = mini_id(&app, "s");
        app.handle_cover_card_tint_ready(read(&owner, mini));
        crate::theme::set_light_mode(true);
        for (theme, tone) in [
            ("nord", iced::Color::BLACK),
            ("everforest", iced::Color::WHITE),
        ] {
            crate::theme::wear_builtin_theme(theme);
            let CardGround::Tinted { color, .. } = app.cover_card_ground(None) else {
                panic!("{theme}: the tint is read");
            };
            assert_eq!(color, tone, "{theme} in light mode");
        }
    }

    /// One read per cover: the mini is read, and the large landing after it
    /// starts no second read (a second reading could move the colour
    /// mid-song, with no fade).
    #[test]
    fn the_large_cover_landing_after_the_mini_starts_no_second_read() {
        let _guard = BarGuard::take();
        let mut app = quiet(View::Albums, NOW_PLAYING_BESIDE);
        let owner = playing_station(&mut app, "s", false);
        assert!(app.cover_card_tint_task().is_some(), "the mini is read");
        let mini = mini_id(&app, "s");
        assert_eq!(
            app.artwork.cover_card_tint_pending,
            Some((owner.clone(), mini))
        );
        assert!(app.cover_card_tint_task().is_none(), "one read at a time");
        app.handle_cover_card_tint_ready(read(&owner, mini));
        assert!(app.cover_card_tint().is_some_and(|t| t.tint.is_some()));
        assert_eq!(app.artwork.cover_card_tint_pending, None);
        playing_station(&mut app, "s", true);
        assert!(
            app.cover_card_tint_task().is_none(),
            "the large is not read again"
        );
    }

    /// A read for a song skipped past (here, skipped to and back from) clears
    /// the guard but never takes the slot from the playing cover's colour.
    #[test]
    fn a_late_read_for_a_cover_no_longer_playing_leaves_the_slot_alone() {
        let _guard = BarGuard::take();
        let mut app = quiet(View::Albums, NOW_PLAYING_BESIDE);
        let a = playing_station(&mut app, "a", false);
        let a_mini = mini_id(&app, "a");
        let b = playing_station(&mut app, "b", false);
        let b_mini = mini_id(&app, "b");
        app.handle_cover_card_tint_ready(read(&b, b_mini));
        app.artwork.cover_card_tint_pending = Some((a.clone(), a_mini));
        app.handle_cover_card_tint_ready(read(&a, a_mini));
        assert_eq!(app.artwork.cover_card_tint_pending, None);
        assert_eq!(app.cover_card_tint().map(|t| t.owner.clone()), Some(b));
    }

    /// Where the dynamic accent has read the cover, the card takes its
    /// palette: no second read.
    #[test]
    fn the_accents_reading_of_the_cover_is_the_cards() {
        let _guard = BarGuard::take();
        let mut app = quiet(View::Albums, NOW_PLAYING_BESIDE);
        let owner = playing_station(&mut app, "s", false);
        let mini = mini_id(&app, "s");
        let palette = crate::theme::CoverPalette::from_colors(
            vec![crate::theme::AccentSeed::from_color(
                iced::Color::from_rgb8(30, 60, 220),
            )],
            0.5,
        );
        app.dynamic_accent.seeds.put(owner, (mini, palette));
        assert!(app.cover_card_tint_task().is_none());
        assert!(
            app.cover_card_tint()
                .is_some_and(|t| t.tint.is_some() && t.source_id == mini)
        );
    }

    // ── The small cover, on every surface ───────────────────────────────

    /// Every Card Surface.
    const SURFACES: [CoverCardSurface; 3] = [
        CoverCardSurface::Tinted,
        CoverCardSurface::Frosted,
        CoverCardSurface::Theme,
    ];

    /// The card is one size in one place whatever it is drawn on, over a wide
    /// cover, a narrow one and a short one, floating, and in a pane of its
    /// own: a new Card Surface changes its ground and nothing else.
    #[test]
    fn the_card_is_the_same_size_on_every_surface() {
        let _guard = BarGuard::take();
        for (spec, over) in [
            (NOW_PLAYING_BESIDE, true),
            ("row(75, main, now-playing)", true),
            ("col(84, main, now-playing)", true),
            ("row(87, main, now-playing)", true),
            ("row(70, main, now-playing-card)", false),
            ("col(78, main, now-playing-card)", false),
        ] {
            let mut app = card_app(View::Albums, spec, over);
            let drawn = SURFACES.map(|surface| {
                app.settings.player_bar_card_surface = surface;
                let site = app.card_site().expect("a card");
                (site.room(), app.cover_card_place().map(|p| p.rest()))
            });
            assert_eq!(drawn[0], drawn[1], "{spec}");
            assert_eq!(drawn[2], drawn[1], "{spec}");
        }
    }

    /// The small cover comes up, sharpens and fades the same way on every
    /// surface: from the thumbnail first, then from the full-size cover
    /// alone, and a new song's fades in over the one before it.
    #[test]
    fn every_surface_draws_the_playing_cover_small() {
        let _guard = BarGuard::take();
        for surface in SURFACES {
            // Browsing Art follows Albums: no cover there is the playing one.
            for (spec, over) in [
                (NOW_PLAYING_BESIDE, true),
                ("row(60, main, browsing-art)", true),
                ("row(70, main, now-playing-card)", false),
            ] {
                let mut app = card_app(View::Albums, spec, over);
                app.settings.player_bar_card_surface = surface;
                playing_station(&mut app, "a", false);
                assert!(app.playing_cover_drawn_full_size(), "{surface} {spec}");
                land_frost(&mut app);
                let now = Instant::now();
                assert!(app.cover_card_fading(now), "{surface} {spec}");
                assert!(
                    !app.cover_card_fading(now + GROUND_FADE),
                    "{surface} {spec}"
                );
                playing_station(&mut app, "a", true);
                land_frost(&mut app);
                assert_eq!(frost_marks(&app), (false, true), "{surface} {spec}");

                let b = playing_station(&mut app, "b", true);
                land_frost(&mut app);
                assert_eq!(frost_owner(&app), Some(b), "{surface} {spec}");
                let drawn = app.cover_card_cover(Instant::now());
                assert!(
                    drawn.under.is_some() && drawn.over.is_some(),
                    "{surface} {spec}: the last cover stays under the new one"
                );
            }
        }
    }

    // ── The Frosted surface ─────────────────────────────────────────────

    /// [`quiet`] on `surface`.
    fn on(surface: CoverCardSurface, spec: &str) -> crate::Nokkvi {
        let mut app = quiet(View::Albums, spec);
        app.settings.player_bar_card_surface = surface;
        app
    }

    /// [`quiet`] on the Frosted surface.
    fn frosted(spec: &str) -> crate::Nokkvi {
        on(CoverCardSurface::Frosted, spec)
    }

    /// The pictures' job on its way, finished: pictures marked as made from the
    /// thumbnail or from the full-size cover ([`frost_marks`]), no ground
    /// where it makes the small cover alone.
    fn finish_frost(app: &crate::Nokkvi) -> crate::state::CoverCardFrostRead {
        use iced::widget::image::Handle;
        let (source, work) = app
            .artwork
            .cover_card_frost_pending
            .clone()
            .expect("a job on its way");
        let mark = u8::from(source.large);
        let picture = || Some(Handle::from_rgba(1, 1, vec![mark, mark, mark, 255]));
        crate::state::CoverCardFrostRead {
            source,
            ground: picture().filter(|_| work != crate::state::FrostWork::Tile),
            tile: picture(),
            work,
        }
    }

    /// The pane the layout shows the Now Playing card in.
    pub(in crate::update::tests) fn card_pane(
        app: &crate::Nokkvi,
    ) -> iced::widget::pane_grid::Pane {
        app.layout
            .pane_of(PanelKind::NowPlayingCard)
            .expect("a card pane")
    }

    /// Start the playing cover's frost job and land what it makes.
    fn land_frost(app: &mut crate::Nokkvi) {
        assert!(app.cover_card_frost_task().is_some(), "a frost job");
        let read = finish_frost(app);
        app.handle_cover_card_frost_ready(read);
    }

    /// What the slot draws: whether its ground and its small cover come from
    /// the full-size cover.
    fn frost_marks(app: &crate::Nokkvi) -> (bool, bool) {
        use iced::widget::image::Handle;
        let mark = |handle: &Handle| match handle {
            Handle::Rgba { pixels, .. } => pixels[0] == 1,
            Handle::Path(..) | Handle::Bytes(..) => panic!("an RGBA picture"),
        };
        let pictures = app
            .artwork
            .cover_card_frost
            .as_ref()
            .and_then(|frost| frost.pictures.as_ref())
            .expect("pictures");
        (mark(&pictures.ground), mark(&pictures.tile))
    }

    fn frost_owner(app: &crate::Nokkvi) -> Option<String> {
        app.artwork
            .cover_card_frost
            .as_ref()
            .and_then(|frost| frost.source.as_ref())
            .map(|source| source.owner.clone())
    }

    /// The thumbnail's pictures go up first; the full-size cover landing
    /// after it sharpens the small cover, keeps the ground and starts no
    /// second fade, and then nothing is left to do.
    #[test]
    fn the_full_size_cover_sharpens_the_small_cover_alone() {
        let _guard = BarGuard::take();
        let mut app = frosted(NOW_PLAYING_BESIDE);
        playing_station(&mut app, "s", false);
        assert!(app.cover_card_frost_task().is_some(), "the thumbnail");
        assert!(app.cover_card_frost_task().is_none(), "one job at a time");
        let read = finish_frost(&app);
        app.handle_cover_card_frost_ready(read);
        assert_eq!(app.artwork.cover_card_frost_pending, None);
        assert_eq!(frost_marks(&app), (false, false));
        let arrived = app.artwork.cover_card_frost.as_ref().map(|f| f.arrived);
        assert!(app.cover_card_frost_task().is_none(), "made once");

        playing_station(&mut app, "s", true);
        assert!(app.cover_card_frost_task().is_some(), "the full size");
        let read = finish_frost(&app);
        app.handle_cover_card_frost_ready(read);
        assert_eq!(frost_marks(&app), (false, true));
        assert_eq!(
            app.artwork.cover_card_frost.as_ref().map(|f| f.arrived),
            arrived
        );
        assert!(app.cover_card_frost_task().is_none(), "nothing is sharper");
    }

    /// The thumbnail's job finishing after the full-size cover's never puts
    /// the blurry picture back (the bug class v0.36.1 fixed twice).
    #[test]
    fn a_late_thumbnail_never_replaces_the_full_size_cover() {
        let _guard = BarGuard::take();
        let mut app = frosted(NOW_PLAYING_BESIDE);
        playing_station(&mut app, "s", false);
        assert!(app.cover_card_frost_task().is_some());
        let mini = finish_frost(&app);
        playing_station(&mut app, "s", true);
        assert!(app.cover_card_frost_task().is_some(), "a sharper source");
        let large = finish_frost(&app);
        app.handle_cover_card_frost_ready(large);
        assert_eq!(frost_marks(&app), (true, true));
        app.handle_cover_card_frost_ready(mini);
        assert_eq!(frost_marks(&app), (true, true));
        assert!(app.cover_card_frost_task().is_none());
    }

    /// A job that made the small cover alone (the full-size cover landing
    /// after the thumbnail) and lands after a skip to another song and back
    /// takes nothing: it has no ground, so stored over the other song's
    /// pictures it left the card with none for the rest of the song. It does
    /// not clear the guard of the full job for that cover either.
    #[test]
    fn a_late_small_cover_alone_never_takes_the_slot_from_another_cover() {
        let _guard = BarGuard::take();
        let mut app = frosted(NOW_PLAYING_BESIDE);
        let a = playing_station(&mut app, "a", false);
        land_frost(&mut app);
        playing_station(&mut app, "a", true);
        assert!(
            app.cover_card_frost_task().is_some(),
            "the small cover alone"
        );
        let late = finish_frost(&app);
        assert!(late.work == crate::state::FrostWork::Tile && late.ground.is_none());

        let b = playing_station(&mut app, "b", true);
        assert!(app.cover_card_frost_task().is_some());
        let read = finish_frost(&app);
        app.handle_cover_card_frost_ready(read);
        assert_eq!(frost_owner(&app), Some(b.clone()));

        playing_station(&mut app, "a", false);
        assert!(app.cover_card_frost_task().is_some(), "both pictures of a");
        app.handle_cover_card_frost_ready(late);
        assert_eq!(frost_owner(&app), Some(b), "the late job took nothing");
        assert!(
            app.artwork.cover_card_frost_pending.is_some(),
            "the full job's guard stays"
        );
        assert!(app.cover_card_frost_task().is_none(), "one job at a time");
        let read = finish_frost(&app);
        app.handle_cover_card_frost_ready(read);
        assert_eq!(frost_owner(&app), Some(a));
        assert_eq!(frost_marks(&app), (true, true));
    }

    /// A job for a song skipped past clears the guard and takes nothing; the
    /// cover drawn before stays under the new one while that fades in.
    #[test]
    fn the_last_covers_frost_stays_until_the_playing_ones_lands() {
        let _guard = BarGuard::take();
        let mut app = frosted(NOW_PLAYING_BESIDE);
        let a = playing_station(&mut app, "a", true);
        let _ = app.cover_card_frost_task();
        let read_a = finish_frost(&app);
        app.handle_cover_card_frost_ready(read_a.clone());
        let b = playing_station(&mut app, "b", true);
        assert!(app.cover_card_frost_task().is_some());
        assert_eq!(frost_owner(&app), Some(a), "still the last cover's");
        let read_b = finish_frost(&app);
        app.handle_cover_card_frost_ready(read_a);
        assert!(app.artwork.cover_card_frost_pending.is_some());
        app.handle_cover_card_frost_ready(read_b);
        assert_eq!(frost_owner(&app), Some(b));
        assert!(
            app.artwork
                .cover_card_frost
                .as_ref()
                .is_some_and(|frost| frost.under.is_some())
        );
        assert!(app.cover_card_fading(Instant::now()), "it fades in");
    }

    /// A song with no cover does not keep the last song's: it goes once the
    /// accent's hold has run out, and not before.
    #[test]
    fn the_last_covers_frost_goes_when_no_new_one_comes() {
        let _guard = BarGuard::take();
        let mut app = frosted(NOW_PLAYING_BESIDE);
        let a = playing_station(&mut app, "a", true);
        land_frost(&mut app);
        playing_station(&mut app, "b", false);
        app.artwork.radio_art.pop(&"b".to_string());
        for _ in 0..crate::state::ACCENT_HOLD_TICKS {
            assert!(app.cover_card_frost_task().is_none(), "nothing cached");
        }
        assert_eq!(frost_owner(&app), Some(a));
        assert!(!app.cover_card_fading(Instant::now() + GROUND_FADE));
        let _ = app.cover_card_frost_task();
        assert_eq!(frost_owner(&app), None);
        // It fades out to the glyph as it faded in, and is then gone.
        let now = Instant::now();
        assert!(app.cover_card_fading(now));
        let leaving = app.cover_card_cover(now);
        assert!(leaving.under.is_some() && leaving.over.is_none());
        let gone = app.cover_card_cover(now + GROUND_FADE);
        assert!(gone.under.is_none() && gone.over.is_none());
        assert!(!app.cover_card_fading(now + GROUND_FADE));

        // Back to the song it was made for: made again, not taken for a cover
        // with no picture in it.
        playing_station(&mut app, "a", true);
        assert!(app.cover_card_frost_task().is_some());
    }

    /// A song that changed while the bar was docked leaves none of the last
    /// song's cover behind: lifted again, the card never shows it beside the
    /// new title.
    #[test]
    fn the_cover_coming_back_is_never_the_last_songs() {
        let _guard = BarGuard::take();
        for surface in SURFACES {
            let mut app = on(surface, NOW_PLAYING_BESIDE);
            let a = playing_station(&mut app, "a", true);
            land_frost(&mut app);
            app.settings.player_bar_over_cover = false;
            let _ = app.cover_card_ground_task();
            assert_eq!(frost_owner(&app), Some(a), "the same song: kept");
            playing_station(&mut app, "b", true);
            let _ = app.cover_card_ground_task();
            assert_eq!(app.artwork.cover_card_frost_pending, None, "{surface}");
            app.settings.player_bar_over_cover = true;
            let drawn = app.cover_card_cover(Instant::now());
            assert!(drawn.under.is_none() && drawn.over.is_none(), "{surface}");
        }
    }

    /// A song that changed on a card too narrow for its small cover has its
    /// own cover ready when the card gets wider, not the last song's.
    #[test]
    fn a_card_made_wider_shows_the_playing_songs_cover() {
        let _guard = BarGuard::take();
        for surface in SURFACES {
            let mut app = on(surface, NOW_PLAYING_BESIDE);
            playing_station(&mut app, "a", true);
            land_frost(&mut app);
            let _ = app.handle_window_resized(1100.0, 1080.0);
            let _ = app.settle_pane_layout();
            assert!(!app.card_small_cover_on_screen(), "{surface}: too narrow");
            let b = playing_station(&mut app, "b", true);
            land_frost(&mut app);
            let _ = app.handle_window_resized(1920.0, 1080.0);
            let _ = app.settle_pane_layout();
            assert!(app.card_small_cover_on_screen(), "{surface}");
            assert_eq!(frost_owner(&app), Some(b), "{surface}");
            assert!(app.cover_card_cover(Instant::now()).over.is_some());
        }
    }

    /// A new Card Surface keeps the pictures it has: the small cover neither
    /// goes nor fades in again, and Frosted has its ground at once.
    #[test]
    fn a_new_card_surface_keeps_the_pictures() {
        let _guard = BarGuard::take();
        let mut app = on(CoverCardSurface::Tinted, NOW_PLAYING_BESIDE);
        playing_station(&mut app, "s", true);
        land_frost(&mut app);
        let settled = Instant::now() + GROUND_FADE;
        for surface in [
            CoverCardSurface::Frosted,
            CoverCardSurface::Theme,
            CoverCardSurface::Tinted,
        ] {
            app.settings.player_bar_card_surface = surface;
            assert!(app.cover_card_frost_task().is_none(), "{surface}");
            assert!(!app.cover_card_fading(settled), "{surface}");
            assert!(app.cover_card_cover(settled).over.is_some(), "{surface}");
        }
    }

    /// The ground is dimmed for one text colour: a theme with another makes
    /// it again. A cover that does not decode is not read again.
    #[test]
    fn the_frost_is_made_once_per_cover_and_text_colour() {
        let _guard = BarGuard::take();
        let mut app = frosted(NOW_PLAYING_BESIDE);
        playing_station(&mut app, "s", true);
        let _ = app.cover_card_frost_task();
        let mut read = finish_frost(&app);
        app.handle_cover_card_frost_ready(read.clone());
        assert!(app.cover_card_frost_task().is_none());
        let source = app.artwork.cover_card_frost.as_mut();
        if let Some(source) = source.and_then(|frost| frost.source.as_mut()) {
            source.ink = iced::Color::from_rgb(0.5, 0.1, 0.9);
        }
        assert!(app.cover_card_frost_task().is_some(), "another text colour");

        app.artwork.cover_card_frost = None;
        (read.ground, read.tile) = (None, None);
        app.handle_cover_card_frost_ready(read);
        assert!(app.cover_card_frost_task().is_none(), "no picture in it");
    }

    /// A pane dragged tall stacks the card, whose cover is then drawn several
    /// times larger on a tall ground: both are made again for that shape, in
    /// place, and a job for the shape before it takes nothing.
    #[test]
    fn a_pane_dragged_tall_takes_pictures_of_that_shape() {
        use crate::widgets::cover_frost::CardShape;
        let _guard = BarGuard::take();
        let mut app = card_app(View::Albums, "row(70, main, now-playing-card)", false);
        app.settings.player_bar_card_surface = CoverCardSurface::Frosted;
        playing_station(&mut app, "s", true);
        let pending = |app: &crate::Nokkvi| {
            let source = app.artwork.cover_card_frost_pending.as_ref();
            source.map(|(source, _)| source.shape)
        };
        assert!(app.cover_card_frost_task().is_some());
        assert_eq!(pending(&app), Some(CardShape::Tall));
        let tall = finish_frost(&app);
        app.handle_cover_card_frost_ready(tall.clone());
        let arrived = app.artwork.cover_card_frost.as_ref().map(|f| f.arrived);
        assert!(app.cover_card_frost_task().is_none(), "made once");

        app.window.height = 300.0;
        assert!(app.cover_card_frost_task().is_some(), "another shape");
        assert_eq!(pending(&app), Some(CardShape::Wide));
        let wide = finish_frost(&app);
        app.handle_cover_card_frost_ready(wide);
        let frost = app.artwork.cover_card_frost.as_ref().expect("drawn");
        assert_eq!(Some(frost.arrived), arrived, "no second fade");
        assert!(app.cover_card_frost_task().is_none());
        app.handle_cover_card_frost_ready(tall);
        let frost = app.artwork.cover_card_frost.as_ref().expect("drawn");
        assert_eq!(
            frost.source.as_ref().map(|s| s.shape),
            Some(CardShape::Wide),
            "a late job for the tall pane"
        );
    }

    /// A pane card with its cover beside the rows takes the ground nearest
    /// its proportions: the wide card's three columns a strip, a card twice as
    /// wide as tall the wide one, a card about as tall as it is wide a square
    /// one (the wide ground stretched that tall came out in
    /// vertical streaks), and a pane taller than wide stacks.
    #[test]
    fn a_pane_card_takes_the_ground_nearest_its_proportions() {
        use crate::widgets::cover_frost::CardShape;
        let _guard = BarGuard::take();
        for (spec, shape) in [
            ("col(78, main, now-playing-card)", CardShape::Strip),
            ("col(60, main, now-playing-card)", CardShape::Wide),
            ("row(55, main, now-playing-card)", CardShape::Square),
            ("row(70, main, now-playing-card)", CardShape::Tall),
        ] {
            let mut app = card_app(View::Albums, spec, false);
            app.settings.player_bar_card_surface = CoverCardSurface::Frosted;
            (app.window.width, app.window.height) = (1587.0, 712.0);
            playing_station(&mut app, "s", true);
            assert!(app.cover_card_frost_task().is_some(), "{spec}");
            let pending = app.artwork.cover_card_frost_pending.as_ref();
            assert_eq!(
                pending.map(|(source, _)| source.shape),
                Some(shape),
                "{spec}"
            );
        }
    }

    /// The Square / Wide step is read on the card's own proportions, inside
    /// its pane's margin: the ground is squeezed to the card, not to the pane.
    /// Swept through the heights where the two sit on either side of 1.9:1.
    #[test]
    fn a_card_panes_ground_shape_follows_the_card_not_its_pane() {
        use crate::{
            update::bar_over_cover::CardSite,
            widgets::{
                cover_card::{CardRoom, PaneForm},
                cover_frost::CardShape,
            },
        };
        let _guard = BarGuard::take();
        let mut app = card_app(View::Albums, "row(55, main, now-playing-card)", false);
        app.settings.player_bar_card_surface = CoverCardSurface::Frosted;
        playing_station(&mut app, "s", true);
        let mut apart = 0;
        for height in 300..712_u16 {
            (app.window.width, app.window.height) = (1587.0, f32::from(height));
            let Some(site @ CardSite::Pane(_)) = app.card_site() else {
                continue;
            };
            let body = app.card_pane_body().expect("the card's pane");
            let CardRoom::Pane {
                size,
                form: PaneForm::Beside,
            } = site.room()
            else {
                continue;
            };
            let card = CardShape::beside_in(size);
            apart += usize::from(card != CardShape::beside_in(body.size()));
            let _ = app.cover_card_frost_task();
            let pending = app.artwork.cover_card_frost_pending.as_ref();
            assert_eq!(
                pending.map(|(source, _)| source.shape),
                Some(card),
                "{body:?}"
            );
        }
        assert!(
            apart > 0,
            "the sweep crosses where the pane and its card part"
        );
    }

    /// The full-size cover is asked for once per cover wherever the card is
    /// drawn, whatever its surface, and nothing runs for the Bar style or a
    /// docked bar.
    #[test]
    fn the_card_asks_for_the_full_size_cover_once() {
        let _guard = BarGuard::take();
        for surface in SURFACES {
            // Browsing Art follows Albums: nothing else there loads the cover.
            let mut app = on(surface, "row(60, main, browsing-art)");
            let owner = playing_station(&mut app, "s", false);
            assert!(app.playing_cover_drawn_full_size(), "{surface}");
            let _ = app.cover_card_ground_task();
            let asked = app.artwork.cover_card_large_asked.clone();
            assert_eq!(asked.as_ref().map(|(o, _)| o), Some(&owner), "{surface}");
            // Asked once: the next tick asks nothing for the same cover.
            assert!(app.cover_card_large_task().is_none(), "asked again");
            assert_eq!(app.artwork.cover_card_large_asked, asked);

            type Leave = fn(&mut crate::Nokkvi);
            let ways: [Leave; 2] = [
                |app| app.settings.player_bar_over_cover_style = OverCoverStyle::Bar,
                |app| app.settings.player_bar_over_cover = false,
            ];
            for leave in ways {
                let mut app = on(surface, "row(60, main, browsing-art)");
                playing_station(&mut app, "s", false);
                leave(&mut app);
                let _ = app.settle_pane_layout();
                assert!(!app.playing_cover_drawn_full_size(), "{surface}");
                let _ = app.cover_card_ground_task();
                assert_eq!(app.artwork.cover_card_frost_pending, None, "{surface}");
                assert_eq!(app.artwork.cover_card_large_asked, None, "{surface}");
            }
        }
    }

    /// A card too narrow for its small cover (under a 498 px cover) asks for no
    /// full-size cover, which would be fetched once per song for nothing. Its
    /// pictures are made all the same, from what is cached: Frosted draws the
    /// ground, and a card made wider has its small cover at once, with no
    /// placeholder first. Wider, it asks for the full-size cover.
    #[test]
    fn a_card_with_no_small_cover_asks_for_no_full_size_cover() {
        let _guard = BarGuard::take();
        for surface in SURFACES {
            // Browsing Art follows Albums: nothing else there loads the cover.
            let mut app = on(surface, "row(60, main, browsing-art)");
            playing_station(&mut app, "s", false);
            let _ = app.handle_window_resized(1100.0, 900.0);
            let _ = app.settle_pane_layout();
            let cover = place(&app).area.width;
            assert!(cover < 498.0, "a {cover} px cover");
            assert!(!app.playing_cover_drawn_full_size(), "{surface}");
            let _ = app.cover_card_ground_task();
            assert_eq!(app.artwork.cover_card_large_asked, None, "{surface}");
            let pending = app.artwork.cover_card_frost_pending.as_ref();
            let (source, _) = pending.expect("pictures for a card made wider");
            assert!(!source.large, "{surface}: from the thumbnail");
            let read = finish_frost(&app);
            app.handle_cover_card_frost_ready(read);

            let _ = app.handle_window_resized(1920.0, 1080.0);
            let _ = app.settle_pane_layout();
            let whole = Instant::now() + std::time::Duration::from_secs(1);
            assert!(
                app.cover_card_cover(whole).over.is_some(),
                "{surface}: the small cover is there in the first wide frame"
            );
            assert!(app.playing_cover_drawn_full_size(), "{surface}");
            let _ = app.cover_card_ground_task();
            assert!(app.artwork.cover_card_large_asked.is_some(), "{surface}");
        }
    }

    /// The layout editor withholding the card gives it no size to ask: its
    /// pictures are still made, on every surface, so they are there when the
    /// pane is put down.
    #[test]
    fn a_withheld_card_still_makes_its_pictures() {
        let _guard = BarGuard::take();
        for surface in SURFACES {
            let mut app = on(surface, NOW_PLAYING_BESIDE);
            playing_station(&mut app, "s", true);
            let _ = app.update(Message::Layout(LayoutMessage::ToggleEdit));
            let _ = app.settle_pane_layout();
            app.layout.choosing_panel = app.layout.pane_of(PanelKind::NowPlaying);
            assert_eq!(app.card_site(), None, "{surface}");
            assert!(app.cover_card_frost_task().is_some(), "{surface}");
        }
    }

    /// A surface picked from the card's own menu, with the pointer on the
    /// card, leaves it held, wherever on the card the pointer is: the card
    /// stays where it was.
    #[test]
    fn a_new_card_surface_keeps_the_pointer_on_the_card() {
        let _guard = BarGuard::take();
        let mut app = on(CoverCardSurface::Tinted, NOW_PLAYING_BESIDE);
        shown(&mut app);
        let _ = app.settle_pane_layout();
        let card = app.lifted_bar_rect(Instant::now()).expect("drawn");
        assert_eq!(card, place(&app).rest());
        app.lifted_bar_pointer(Point::new(card.x + 2.0, card.y + 2.0));
        assert!(app.lifted_bar.bar_hovered);
        for surface in SURFACES {
            app.settings.player_bar_card_surface = surface;
            let _ = app.settle_pane_layout();
            assert_eq!(app.lifted_bar_rect(Instant::now()), Some(card), "{surface}");
            assert!(app.lifted_bar.bar_hovered, "{surface}");
        }
    }

    // ── The card in a pane of its own ───────────────────────────────────

    /// The card keeps its margin where its pane ends at the window, a docked
    /// bar or its own tabs or title bar, and none where another pane is
    /// beyond the edge: the gap between the two is the space there. With both
    /// the owner's card had 7 px over it and 3 px on its other sides.
    #[test]
    fn a_card_pane_keeps_no_margin_beside_another_pane() {
        use crate::widgets::cover_card::PANE_MARGIN as M;
        let _guard = BarGuard::take();
        // Top, right, bottom, left.
        for (spec, wanted) in [
            // The owner's narrow and wide layouts.
            (
                "col(48.2, queue, col(-24px, browsing-art, now-playing-card, line), line)",
                [0.0, M, M, M],
            ),
            (
                "row(37, col(60, browsing-art, now-playing-card), main)",
                [0.0, 0.0, M, M],
            ),
            ("row(50, main, now-playing-card)", [M, M, M, 0.0]),
            // The gap under it is the outer split's.
            (
                "col(50, row(50, now-playing-card, main), browsing-art)",
                [M, 0.0, 0.0, M],
            ),
            // Its tabs are over it, not the gap.
            (
                "col(50, main, tabs(*now-playing-card, lyrics))",
                [M, M, M, M],
            ),
        ] {
            let mut app = card_app(View::Albums, spec, false);
            app.window.height = 1000.0;
            let margins = |app: &crate::Nokkvi| {
                let body = app.pane_body_rect(card_pane(app));
                let card = app.card_pane_rect().expect("the card in its pane");
                [
                    card.y - body.y,
                    body.x + body.width - card.x - card.width,
                    body.y + body.height - card.y - card.height,
                    card.x - body.x,
                ]
            };
            assert_eq!(margins(&app), wanted, "{spec}");
            app.layout.editing = true;
            let [_, right, bottom, left] = wanted;
            assert_eq!(
                margins(&app),
                [M, right, bottom, left],
                "{spec}: the editor's title bar is over it"
            );
        }
        // The least pane is the least card and the margin it has there.
        let mut app = card_app(View::Albums, "col(-24px, main, now-playing-card)", false);
        let _ = app.update(Message::WindowResized(1200.0, 900.0));
        assert_eq!(
            app.pane_body_rect(card_pane(&app)).height,
            crate::widgets::cover_card::PANE_MIN_CARD.height + M
        );
    }

    /// The card as a pane's panel is the player bar: no bar is docked, the
    /// card fills its pane, and its ground is read there with Over the Cover
    /// off. Theater Mode has the bar, a pane or none.
    #[test]
    fn a_card_pane_takes_the_docked_bars_place() {
        use nokkvi_data::types::pane_layout::Chrome;

        use crate::update::layout::ChromePlace;
        let _guard = BarGuard::take();
        let mut app = card_app(View::Albums, "col(70, main, now-playing-card)", false);
        app.settings.player_bar_card_surface = CoverCardSurface::Frosted;
        let pane = card_pane(&app);
        assert_eq!(app.bar_place(), BarPlace::Docked);
        assert_eq!(
            app.chrome_place(Chrome::PlayerBar),
            ChromePlace::Panel(pane)
        );
        assert_eq!(app.card_pane_body(), Some(app.pane_body_rect(pane)));
        let (bar, body) = (app.chrome_rect(Chrome::PlayerBar), app.pane_body_rect(pane));
        assert_eq!((bar.x, bar.width), (body.x, body.width), "across the pane");
        assert_eq!(
            (bar.y, bar.y + bar.height),
            (body.y - crate::state::PANE_SPACING, body.y + body.height),
            "its rows fill it: what rides on it stands on the gap above"
        );
        playing_station(&mut app, "s", false);
        assert!(app.playing_cover_drawn_full_size(), "for its small cover");
        assert!(app.cover_card_frost_task().is_some());
        app.settings.player_bar_card_surface = CoverCardSurface::Tinted;
        assert!(app.cover_card_tint_task().is_some());

        app.theater.active = true;
        assert_eq!(app.card_pane_body(), None, "Theater Mode has its own bar");
    }

    /// The toasts and the bottom band ride on the card's rows in its pane,
    /// as on the player bar in its own: the card's ground fills the pane, and
    /// riding on its top edge put a toast over the top navigation (a pane
    /// the window's height tall) or, with the sidebar, out of the window.
    #[test]
    fn the_toasts_ride_on_a_card_panes_rows() {
        let _guard = BarGuard::take();
        for surface in [CoverCardSurface::Frosted, TINTED] {
            let mut app = card_app(View::Albums, "row(70, main, now-playing-card)", false);
            app.settings.player_bar_card_surface = surface;
            let pane = card_pane(&app);
            let body = app.pane_body_rect(pane);
            let reserve = app.bottom_chrome_reserve();
            assert!(
                reserve < app.window.height - body.y - body.height / 4.0,
                "{surface:?}: {reserve} of a {} px window",
                app.window.height
            );
            assert!(reserve > 0.0, "{surface:?}");
        }
    }

    /// The bottom band stands on the rows of a tall card pane too: with a
    /// high Visualizer Height it was taller than the room above them and hung
    /// down over the title and the seek bar.
    #[test]
    fn the_bottom_band_ends_at_a_card_panes_rows() {
        let _guard = BarGuard::take();
        for main in [40, 60, 76] {
            let spec = format!("col({main}, main, now-playing-card)");
            let app = card_app(View::Albums, &spec, false);
            let room = app.window.height - app.bottom_band_reserve();
            assert!(room > 0.0, "{main}");
            for percent in [0.2, 0.6, 0.9] {
                let height = app.bottom_band_height(percent);
                assert!(height <= room, "{main}, {percent}: {height} of {room} px");
            }
        }
    }

    /// A card behind a tab keeps its pane as wide as it needs, as the
    /// heights take the tallest tab: bringing the card's tab up (a click,
    /// Ctrl+Tab) never pushes the panes past the window, where they stop
    /// being drawn and the tab strip with them.
    #[test]
    fn a_card_behind_a_tab_keeps_its_panes_width() {
        let _guard = BarGuard::take();
        let mut app = card_app(
            View::Albums,
            "row(50, main, tabs(*lyrics, now-playing-card))",
            false,
        );
        let pane = card_pane(&app);
        let mut fitted = 0;
        for width in (300..=640).step_by(4) {
            let _ = app.handle_window_resized(width as f32, 800.0);
            let _ = app.layout.show_tab(pane, PanelKind::Lyrics);
            if !app.layout_fits() {
                continue;
            }
            fitted += 1;
            assert!(app.layout.show_tab(pane, PanelKind::NowPlayingCard));
            assert!(app.layout_fits(), "the card's tab up at {width} px");
        }
        assert!(fitted > 0, "some width fits");
    }

    /// The song's menu opened on a card in a pane stays open: the settle
    /// closes it only where no card is drawn.
    #[test]
    fn a_card_panes_song_menu_stays_open() {
        let _guard = BarGuard::take();
        for (spec, stays) in [
            ("col(70, main, now-playing-card)", true),
            ("col(70, main, queue)", false),
        ] {
            let mut app = card_app(View::Albums, spec, false);
            app.open_menu = Some(OpenMenu::Context {
                id: crate::app_message::ContextMenuId::CoverCardSong,
                position: Point::ORIGIN,
            });
            let _ = app.settle_pane_layout();
            assert_eq!(app.open_menu.is_some(), stays, "{spec}");
        }
    }

    /// A Now Playing Card pane keeps the card beside any cover in the layout,
    /// with Over the Cover on, in either style: the user put the card there,
    /// and it left for the cover and the pane gave its room to the cover's
    /// (the owner, 2026-12-17: a Browsing Art or a Visualizer pane beside it
    /// "merged" with the card). A Player Bar pane still steps aside.
    #[test]
    fn a_card_pane_keeps_the_card_beside_a_cover() {
        let _guard = BarGuard::take();
        for cover in ["now-playing", "browsing-art", "visualizer", "lyrics"] {
            for style in [OverCoverStyle::Card, OverCoverStyle::Bar] {
                let spec = format!("col(50, now-playing-card, row(50, main, {cover}))");
                let app = styled_app(View::Queue, &spec, true, style);
                let pane = card_pane(&app);
                assert!(!app.grid_bar_lifted(), "{spec} {style:?}");
                assert_eq!(app.bar_place(), BarPlace::Docked, "{spec} {style:?}");
                assert!(app.cover_card_place().is_none(), "{spec} {style:?}");
                assert!(!app.bar_pane_steps_aside(pane), "{spec} {style:?}");
                assert!(app.card_pane_body().is_some(), "{spec} {style:?}");
            }
        }
        let app = card_app(View::Albums, "col(70, main, now-playing-card)", true);
        assert!(app.card_pane_body().is_some(), "no cover at all");
        // The Player Bar pane is where the bar docks: it still lifts.
        let app = card_app(
            View::Albums,
            "col(70, row(60, main, now-playing), player-bar)",
            true,
        );
        let pane = app.layout.pane_of(PanelKind::PlayerBar).expect("a pane");
        assert!(app.cover_card_place().is_some(), "on the cover");
        assert!(app.bar_pane_steps_aside(pane));
    }

    /// Its menu lists what shapes it there, and its reset puts back that.
    #[test]
    fn a_card_panes_menu_lists_its_surface_corners_mode_keys_stars_and_seek_style() {
        use crate::update::pane_settings::PaneSetting as S;
        let _guard = BarGuard::take();
        let app = card_app(View::Albums, "col(70, main, now-playing-card)", false);
        let listed = app.pane_menu_settings(PanelKind::NowPlayingCard);
        assert_eq!(
            listed[..5],
            [
                S::BarStyle,
                S::CardSurface,
                S::CardCorners,
                S::CardModeKeys,
                S::CardRating
            ]
        );
        assert!(matches!(
            listed[5..],
            [
                S::VisualizerPlacement,
                S::SeekbarStyle | S::MiniSeekbarStyle
            ]
        ));
        assert_eq!(app.pane_reset_settings(PanelKind::NowPlayingCard), listed);
    }

    /// Settings lists Card Surface while the layout holds a card pane with
    /// Over the Cover off, also when the layout changes with Settings open.
    #[test]
    fn settings_lists_the_card_surface_for_a_card_pane() {
        use crate::views::settings::items::SettingsEntry;
        let listed = |app: &crate::Nokkvi| {
            app.settings_page.cached_entries.iter().any(|entry| {
                matches!(entry, SettingsEntry::Item(row)
                    if row.key.as_ref() == "general.player_bar_card_surface")
            })
        };
        let _guard = BarGuard::take();
        let mut app = card_app(View::Settings, "col(70, main, queue)", false);
        app.screen = crate::Screen::Home;
        app.settings_page.active_category = crate::views::settings::SettingsTab::Interface;
        app.settings_page.config_dirty = true;
        app.refresh_settings_entries_if_dirty();
        let _ = app.settle_pane_layout();
        assert!(!listed(&app), "no card in the layout");
        for (spec, shown) in [
            ("col(70, main, now-playing-card)", true),
            ("col(70, main, queue)", false),
            ("col(70, main, tabs(*queue, now-playing-card))", true),
        ] {
            let layout = nokkvi_data::types::pane_layout::PaneLayout::parse(spec).expect(spec);
            app.layout.set_layout(&layout);
            let _ = app.settle_pane_layout();
            assert_eq!(listed(&app), shown, "{spec}");
        }
    }

    /// Floating, the card sits at the bottom centre of the content column,
    /// out of sight until the catch strip brings it up.
    #[test]
    fn a_floating_card_sits_bottom_centre_and_comes_up_from_the_catch_strip() {
        let _guard = BarGuard::take();
        let mut app = quiet(View::Queue, "row(60, main, tabs(*albums, now-playing))");
        assert_eq!(app.bar_place(), BarPlace::Floating);
        let area = app.floating_bar_rect();
        let rest = card_rect(area, CoverCardPosition::Bottom);
        assert!((rest.center_x() - area.center_x()).abs() < 0.5);
        assert!(rest.y + rest.height < area.y + area.height);
        // Down: nothing of it shows.
        let card = app.cover_card_rect(Instant::now()).expect("drawn");
        assert_eq!(card.height, 0.0);
        // Over the list, nothing; at the bottom edge it comes up.
        app.lifted_bar_pointer(area.center());
        assert!(!app.lifted_bar_target(Instant::now()));
        app.lifted_bar_pointer(Point::new(area.center_x(), area.y + area.height - 2.0));
        let now = Instant::now();
        assert!(app.lifted_bar_target(now));
        assert!(!app.lifted_bar_target(now + LEAVE_DELAY + EPS));
        // Up, it is where it rests, and the pointer on it holds it.
        shown(&mut app);
        assert_eq!(app.cover_card_rect(Instant::now()), Some(rest));
        app.lifted_bar_pointer(rest.center());
        assert!(app.lifted_bar.bar_hovered);
        assert!(app.lifted_bar_target(Instant::now() + HIDE_DELAY * 4));
    }

    // ── The card's rect is the bar's ────────────────────────────────────

    /// The card, not a strip as wide as its cover, is what the pointer
    /// holds: beside the card, where the bar would have been, is the cover.
    #[test]
    fn the_pointer_on_the_card_holds_it_and_beside_it_does_not() {
        let _guard = BarGuard::take();
        let mut app = quiet(View::Albums, NOW_PLAYING_BESIDE);
        let place = place(&app);
        shown(&mut app);
        let card = app.lifted_bar_rect(Instant::now()).expect("drawn");
        assert_eq!(card, card_rect(place.area, CoverCardPosition::Bottom));
        assert!(card.width < place.area.width);
        app.lifted_bar_pointer(card.center());
        assert!(app.lifted_bar.bar_hovered);
        assert!(app.lifted_bar_target(Instant::now() + HIDE_DELAY * 4));
        // Level with the card, in the margin beside it.
        app.lifted_bar_pointer(Point::new(place.area.x + 4.0, card.center_y()));
        assert!(!app.lifted_bar.bar_hovered);
        // Under it, in its gutter.
        app.lifted_bar_pointer(Point::new(card.center_x(), card.y + card.height + 4.0));
        assert!(!app.lifted_bar.bar_hovered);
    }

    #[test]
    fn a_card_rising_under_a_stopped_pointer_is_hovered() {
        let _guard = BarGuard::take();
        let mut app = quiet(View::Albums, NOW_PLAYING_BESIDE);
        let rest = card_rect(place(&app).area, CoverCardPosition::Bottom);
        app.lifted_bar_pointer(rest.center());
        assert!(!app.lifted_bar.bar_hovered, "down: not on it yet");
        let now = Instant::now();
        tick(&mut app, now);
        tick(&mut app, now + SLIDE_DURATION * 2);
        assert!(app.lifted_bar.bar_hovered);
    }

    /// A Native cover is a square in its pane: the band of pane around it
    /// is not the cover, and does not bring the card up.
    #[test]
    fn the_cover_not_the_pane_around_it_brings_the_card_up() {
        let _guard = BarGuard::take();
        crate::theme::set_cover_pane_fit(CoverPaneFit::Native);
        let mut app = quiet(View::Albums, NOW_PLAYING_BESIDE);
        let place = place(&app);
        let pane = app.lifted_bar_host_rect(place.host.expect("a cover"));
        assert!(pane.height > place.area.height + 40.0, "a tall pane");
        app.lifted_bar_pointer(Point::new(pane.center_x(), pane.y + 10.0));
        assert!(!app.lifted_bar_target(Instant::now()));
        app.lifted_bar_pointer(place.area.center());
        assert!(app.lifted_bar_target(Instant::now()));
    }

    /// A seek or volume drag never loses the card: the slider captures the
    /// moves, so no hover hold sees them, and the pointer may leave the
    /// card, the cover or the window before the release.
    #[test]
    fn a_press_on_the_card_holds_it_until_the_release() {
        let _guard = BarGuard::take();
        let mut app = quiet(View::Albums, NOW_PLAYING_BESIDE);
        shown(&mut app);
        let card = app.lifted_bar_rect(Instant::now()).expect("drawn");
        app.lifted_bar_pointer(card.center());
        let _ = app.update(Message::CrossPaneDrag(CrossPaneDragMessage::Pressed));
        assert!(app.lifted_bar.card_pressed);
        // The drag leaves the window: the hover goes, the press holds.
        app.lifted_bar_pointer_left();
        let later = Instant::now() + HIDE_DELAY * 4;
        assert!(app.lifted_bar_target(later));
        let _ = app.update(Message::CrossPaneDrag(CrossPaneDragMessage::Released));
        assert!(!app.lifted_bar.card_pressed);
        assert!(!app.lifted_bar_target(later));

        // A press on the cover beside the card holds nothing.
        app.lifted_bar_pointer(Point::new(card.x - 8.0, card.center_y()));
        let _ = app.update(Message::CrossPaneDrag(CrossPaneDragMessage::Pressed));
        assert!(!app.lifted_bar.card_pressed);
        // Nor does one on a card still down, and it lets go of a press the
        // card missed the release of.
        let mut app = quiet(View::Albums, NOW_PLAYING_BESIDE);
        app.lifted_bar.card_pressed = true;
        app.lifted_bar_pointer(card.center());
        app.lifted_bar_pressed();
        assert!(!app.lifted_bar.card_pressed);
        // Docking forgets a press held on the card.
        let mut app = quiet(View::Albums, NOW_PLAYING_BESIDE);
        app.lifted_bar.card_pressed = true;
        app.settings.player_bar_over_cover = false;
        let _ = app.settle_pane_layout();
        assert!(!app.lifted_bar.card_pressed);
    }

    /// The Bar style keeps its behaviour: a press is no hold there.
    #[test]
    fn a_press_on_the_bar_style_holds_nothing() {
        let _guard = BarGuard::take();
        let mut app = super::app(View::Albums, NOW_PLAYING_BESIDE, true);
        app.window.focused = true;
        shown(&mut app);
        let bar = app.lifted_bar_rect(Instant::now()).expect("drawn");
        app.lifted_bar_pointer(bar.center());
        app.lifted_bar_pressed();
        assert!(!app.lifted_bar.card_pressed);
    }

    /// A slider or the Classic seek handle captures the moves while it
    /// drags, so the cursor stream never says the pointer left the card or
    /// the bar: the release tests the hover where the drag ended. It stayed
    /// up on the hover from before the press until the hand next moved.
    #[test]
    fn a_captured_drag_tests_the_hover_at_its_release() {
        let _guard = BarGuard::take();
        for style in [OverCoverStyle::Card, OverCoverStyle::Bar] {
            let fresh = || {
                let mut app = super::auto_hide::quiet(style, View::Albums, NOW_PLAYING_BESIDE);
                shown(&mut app);
                let bar = app.lifted_bar_rect(Instant::now()).expect("drawn");
                let _ = app.update(Message::CrossPaneDrag(CrossPaneDragMessage::Moved(
                    bar.center(),
                )));
                assert!(app.lifted_bar.bar_hovered, "{style:?}: on it");
                let _ = app.update(Message::CrossPaneDrag(CrossPaneDragMessage::Pressed));
                (app, bar)
            };
            let release = |app: &mut crate::Nokkvi, at: Point| {
                let _ = app.update(Message::CursorMovedCaptured(at));
                let _ = app.update(Message::CrossPaneDrag(CrossPaneDragMessage::Released));
            };

            // Dragged below the window: up through the drag, resting after.
            let (mut app, bar) = fresh();
            let _ = app.update(Message::CursorMovedCaptured(Point::new(
                bar.center_x(),
                bar.y - 40.0,
            )));
            assert!(
                app.lifted_bar_target(Instant::now() + HIDE_DELAY * 4),
                "{style:?}: the drag keeps it up"
            );
            release(&mut app, Point::new(bar.center_x(), 1080.0 + 100.0));
            assert!(!app.lifted_bar.bar_hovered, "{style:?}");
            assert!(
                !app.lifted_bar_target(Instant::now() + LEAVE_DELAY + EPS),
                "{style:?}: off the cover, it goes as the pointer leaving it"
            );

            // Released on the cover off the bar: it rests after the delay.
            let (mut app, bar) = fresh();
            let (host, _) = app.lifted_bar_box().expect("lifted");
            let cover = app.cover_card_place().map_or(host, |place| place.area);
            release(&mut app, Point::new(cover.x + 4.0, cover.y + 4.0));
            assert!(!bar.contains(Point::new(cover.x + 4.0, cover.y + 4.0)));
            assert!(!app.lifted_bar.bar_hovered, "{style:?}");
            let released = Instant::now();
            assert!(app.lifted_bar_target(released + LEAVE_DELAY + EPS));
            assert!(
                !app.lifted_bar_target(released + HIDE_DELAY + EPS),
                "{style:?}: a pointer resting on the cover lets it go"
            );

            // Released back on it: the pointer holds it.
            let (mut app, bar) = fresh();
            release(&mut app, bar.center());
            assert!(app.lifted_bar.bar_hovered, "{style:?}");
            assert!(app.lifted_bar_target(Instant::now() + HIDE_DELAY * 4));
        }

        // A click with no captured move tests nothing: a press on the cover
        // under a pointer long at rest brings no card up.
        let mut app = quiet(View::Albums, NOW_PLAYING_BESIDE);
        app.lifted_bar.pointer = Some(place(&app).area.center());
        let _ = app.update(Message::CrossPaneDrag(CrossPaneDragMessage::Pressed));
        let _ = app.update(Message::CrossPaneDrag(CrossPaneDragMessage::Released));
        assert!(!app.lifted_bar_target(Instant::now()));
    }

    /// The heart is the playing song's: none with nothing queued or on a
    /// station, where a click stars nothing (it toasted "No track is
    /// currently playing").
    #[test]
    fn the_cards_heart_is_there_only_for_a_song() {
        let _guard = BarGuard::take();
        let mut app = card_app(View::Albums, NOW_PLAYING_BESIDE, true);
        let starred = |app: &crate::Nokkvi| app.cover_card_song().map(|song| song.starred);
        assert_eq!(starred(&app), None, "nothing queued");
        app.scrobble.tracked_song_id = Some("song-1".into());
        assert_eq!(starred(&app), Some(false), "a song");
        app.active_playback =
            crate::state::ActivePlayback::Radio(crate::state::RadioPlaybackState {
                station: nokkvi_data::types::radio_station::RadioStation {
                    id: "r1".into(),
                    name: "KEXP".into(),
                    stream_url: "http://example.invalid/kexp".into(),
                    home_page_url: None,
                    cover_art: None,
                },
                icy_artist: None,
                icy_title: None,
                icy_url: None,
            });
        assert_eq!(starred(&app), None, "a station, a queue song behind it");
    }

    #[test]
    fn losing_focus_lets_a_pressed_card_go() {
        let _guard = BarGuard::take();
        let mut app = quiet(View::Albums, NOW_PLAYING_BESIDE);
        shown(&mut app);
        let card = app.lifted_bar_rect(Instant::now()).expect("drawn");
        app.lifted_bar_pointer(card.center());
        app.lifted_bar_pressed();
        app.lifted_bar_unfocused();
        assert!(!app.lifted_bar.card_pressed);
    }

    // ── The theater corner and the toasts ───────────────────────────────

    /// The icon moves only where the card at rest would cover it: a cover
    /// wider than the card's cap leaves the corner free.
    #[test]
    fn the_theater_corner_moves_only_where_the_card_covers_it() {
        let _guard = BarGuard::take();
        crate::theme::set_cover_pane_fit(CoverPaneFit::Stretch);
        let np = PanelKind::NowPlaying;
        // A 768 px cover: the 616 px card leaves 76 px each side.
        let mut app = quiet(View::Albums, NOW_PLAYING_BESIDE);
        assert!(place(&app).area.width > 700.0);
        assert_eq!(app.theater_corner_rise_on(np), Some(0.0), "down");
        shown(&mut app);
        assert_eq!(app.theater_corner_rise_on(np), Some(0.0), "up");

        // A 480 px cover: the card reaches the corner.
        let mut app = quiet(View::Albums, "row(75, main, now-playing)");
        let cover = place(&app).area;
        assert!(cover.width < 500.0);
        assert_eq!(app.theater_corner_rise_on(np), None, "down: goes with it");
        shown(&mut app);
        let card = app.lifted_bar_rect(Instant::now()).expect("drawn");
        let rise = app.theater_corner_rise_on(np).expect("up: above it");
        assert!((rise - (cover.y + cover.height - card.y)).abs() < 0.5);
    }

    /// A short cover whose card covers the corner leaves no room above the
    /// card for the icon: it goes while the card shows, rather than being
    /// squeezed to nothing.
    #[test]
    fn the_theater_corner_goes_where_no_room_is_left_above_the_card() {
        let _guard = BarGuard::take();
        crate::theme::set_cover_pane_fit(CoverPaneFit::Stretch);
        let np = PanelKind::NowPlaying;
        let mut app = quiet(View::Albums, "row(84, main, col(84, empty, now-playing))");
        let cover = place(&app).area;
        assert!(cover.width < 400.0 && cover.height < 200.0, "{cover:?}");
        assert_eq!(app.bar_place(), host_pane(&app, np));
        shown(&mut app);
        assert_eq!(app.theater_corner_rise_on(np), None);
    }

    /// Mid-slide, the toast follows the card only where the card at rest
    /// reaches the band: on a big cover the sliding card passes through the
    /// band without carrying the toast up and dropping it.
    #[test]
    fn a_sliding_card_carries_the_toast_only_where_it_rests_in_the_band() {
        let _guard = BarGuard::take();
        crate::theme::set_cover_pane_fit(CoverPaneFit::Stretch);
        let mid = |app: &mut crate::Nokkvi| {
            app.lifted_bar.chrome = crate::state::ChromeMotion::Shown {
                since: Instant::now() - SLIDE_DURATION / 8,
                from: 1.0,
            };
        };
        let mut app = quiet(View::Albums, NOW_PLAYING_BESIDE);
        mid(&mut app);
        let card = app.lifted_bar_rect(Instant::now()).expect("drawn");
        assert!(card.height > 0.0, "{card:?}");
        assert!(
            card.y + card.height > app.window.height - TOAST_BAND,
            "in the band: {card:?}"
        );
        assert_eq!(app.lifted_bar_on_window_bottom(), 0.0);

        let mut app = quiet(View::Albums, "row(75, main, now-playing)");
        mid(&mut app);
        // The card slides on between two looks at the clock.
        let covered = |app: &crate::Nokkvi| {
            let card = app.lifted_bar_rect(Instant::now()).expect("drawn");
            app.window.height - card.y
        };
        let before = covered(&app);
        let carried = app.lifted_bar_on_window_bottom();
        let after = covered(&app);
        let low = before.min(after) - 0.5;
        let high = before.max(after) + 0.5;
        assert!(low < carried && carried < high, "{low} {carried} {high}");
    }

    /// A toast rides on the card only where the card reaches the band the
    /// toast takes along the window's bottom; on a big cover the card's
    /// gutter leaves the toast its place under it.
    #[test]
    fn a_toast_sits_on_the_card_only_where_it_reaches_the_bottom_band() {
        let _guard = BarGuard::take();
        crate::theme::set_cover_pane_fit(CoverPaneFit::Stretch);
        // The 768 px cover's 38 px gutter clears the band.
        let mut app = quiet(View::Albums, NOW_PLAYING_BESIDE);
        shown(&mut app);
        let card = app.lifted_bar_rect(Instant::now()).expect("drawn");
        assert!(card.y + card.height < app.window.height - TOAST_BAND);
        assert_eq!(app.lifted_bar_on_window_bottom(), 0.0);

        // A 480 px cover's 24 px gutter does not: the toast sits on the card.
        let mut app = quiet(View::Albums, "row(75, main, now-playing)");
        assert_eq!(app.lifted_bar_on_window_bottom(), 0.0, "down");
        shown(&mut app);
        let card = app.lifted_bar_rect(Instant::now()).expect("drawn");
        assert!(card.y + card.height > app.window.height - TOAST_BAND);
        assert!((app.lifted_bar_on_window_bottom() - (app.window.height - card.y)).abs() < 0.5);

        // Nor does a card hanging from the top of a tall cover (a Top card
        // on a short cover along the floor does: `mod card`'s Card
        // Position tests).
        let mut app = quiet(View::Albums, "row(75, main, browsing-art)");
        shown(&mut app);
        assert_eq!(place(&app).position, CoverCardPosition::Top);
        assert_eq!(app.lifted_bar_on_window_bottom(), 0.0);
    }

    /// Nor does a card beside the toast: on a short window the card on the
    /// classic Queue column reaches the band, but the toast spans the list
    /// beside the column, with nothing under it to ride on.
    #[test]
    fn a_toast_beside_the_card_stays_on_the_window_bottom() {
        let _guard = BarGuard::take();
        let mut app = quiet(View::Queue, "main");
        let _ = app.handle_window_resized(1920.0, 540.0);
        let _ = app.settle_pane_layout();
        assert_eq!(app.bar_place(), BarPlace::OverCover(BarHost::QueueArtwork));
        shown(&mut app);
        let rest = card_rect(place(&app).area, CoverCardPosition::Bottom);
        assert!(
            rest.y + rest.height > app.window.height - TOAST_BAND,
            "in the band: {rest:?}"
        );
        let span = app.bottom_chrome_span();
        assert!(span.left + span.width <= rest.x, "{span:?} {rest:?}");
        assert_eq!(app.lifted_bar_on_window_bottom(), 0.0);
    }

    // ── The editor ──────────────────────────────────────────────────────

    #[test]
    fn the_editor_previews_the_card_and_withholds_it_with_the_bar() {
        let _guard = BarGuard::take();
        let mut app = quiet(View::Albums, NOW_PLAYING_BESIDE);
        let _ = app.update(Message::Layout(LayoutMessage::ToggleEdit));
        let _ = app.settle_pane_layout();
        assert!(app.layout.editing);
        assert!(app.cover_card_place().is_some(), "the preview");
        assert!(app.lifted_bar_target(Instant::now() + HIDE_DELAY * 4));
        // A pane held by its title bar: withheld, as the bar is.
        let pane = app.layout.pane_of(PanelKind::NowPlaying).expect("held");
        app.layout.choosing_panel = Some(pane);
        assert!(app.bar_withheld());
        assert_eq!(app.cover_card_place(), None);
        assert_eq!(app.cover_card_rect(Instant::now()), None);
    }

    // ── Card Position ───────────────────────────────────────────────────

    /// [`quiet`] with the card at `position`.
    fn at(position: CoverCardPosition, view: View, spec: &str) -> crate::Nokkvi {
        let mut app = quiet(view, spec);
        app.settings.player_bar_card_position = position;
        let _ = app.settle_pane_layout();
        // The new position's reveal, which these tests do not ask about.
        app.lifted_bar.release();
        app
    }

    /// A new Card Position, from any route (Settings, the card's menu, whose
    /// pick closes it, a hand edit of config.toml), moves the card at once
    /// and shows it where it went: detected in the settle.
    #[test]
    fn a_new_card_position_shows_the_card_where_it_went() {
        let _guard = BarGuard::take();
        let mut app = quiet(View::Albums, NOW_PLAYING_BESIDE);
        let _ = app.settle_pane_layout();
        assert!(!app.lifted_bar_target(Instant::now()), "at rest, down");
        // The pointer was on the card where it sat: nothing says it is on
        // the card in its new place.
        app.lifted_bar.bar_hovered = true;
        app.settings.player_bar_card_position = CoverCardPosition::Middle;
        let _ = app.settle_pane_layout();
        assert!(!app.lifted_bar.bar_hovered, "a new place forgets the hover");
        let now = Instant::now();
        assert!(app.lifted_bar_target(now), "shown where it went");
        assert!(!app.lifted_bar_target(now + HIDE_DELAY + EPS));
        // The same position again shows nothing: with the reveal let go, a
        // settle that showed it again would hold it up now.
        app.lifted_bar.release();
        let _ = app.settle_pane_layout();
        assert!(!app.lifted_bar_target(Instant::now()), "the same position");
    }

    /// Only a change between two positions a card sat at on a cover shows
    /// it: under the Bar style (no card) or floating (no position) a change
    /// shows nothing, and nothing is recorded floating.
    #[test]
    fn a_position_changed_where_no_card_sits_on_a_cover_shows_nothing() {
        let _guard = BarGuard::take();
        let mut app =
            super::auto_hide::quiet(OverCoverStyle::Bar, View::Albums, NOW_PLAYING_BESIDE);
        let _ = app.settle_pane_layout();
        app.settings.player_bar_card_position = CoverCardPosition::Top;
        let _ = app.settle_pane_layout();
        assert!(!app.lifted_bar_target(Instant::now()), "the Bar style");

        let mut app = quiet(View::Queue, "row(60, main, tabs(*albums, now-playing))");
        assert_eq!(app.bar_place(), BarPlace::Floating);
        let _ = app.settle_pane_layout();
        app.settings.player_bar_card_position = CoverCardPosition::Top;
        let _ = app.settle_pane_layout();
        assert!(!app.lifted_bar_target(Instant::now()), "floating");
        assert_eq!(app.lifted_bar.last_card_position, None);
    }

    /// The setting moves the card on its cover: along the top edge, across
    /// the middle (clipped to its own slot), along the bottom edge.
    #[test]
    fn the_card_position_places_the_card_on_its_cover() {
        let _guard = BarGuard::take();
        crate::theme::set_cover_pane_fit(CoverPaneFit::Stretch);
        for position in [
            CoverCardPosition::Top,
            CoverCardPosition::Middle,
            CoverCardPosition::Bottom,
        ] {
            let mut app = at(position, View::Albums, NOW_PLAYING_BESIDE);
            let place = place(&app);
            assert_eq!(place.position, position);
            let rest = card_rect(place.area, position);
            shown(&mut app);
            assert_eq!(
                app.cover_card_rect(Instant::now()),
                Some(rest),
                "{position:?}"
            );
            match position {
                CoverCardPosition::Top => assert!(rest.y < place.area.center_y()),
                CoverCardPosition::Middle => {
                    assert!((rest.center_y() - place.area.center_y()).abs() < 0.5);
                    assert!(place.clip.height < place.area.height, "its own slot");
                    assert!(place.clip.contains(rest.center()));
                }
                CoverCardPosition::Bottom => assert!(rest.y > place.area.center_y()),
            }
            if position != CoverCardPosition::Middle {
                assert_eq!(place.clip, place.area);
            }
        }
    }

    /// Browsing Art following a view keeps its pill and links at the bottom:
    /// Bottom hangs from the top edge there, Top and Middle stay put.
    #[test]
    fn browsing_art_on_a_view_hangs_only_a_bottom_card_from_the_top() {
        let _guard = BarGuard::take();
        let spec = "row(60, main, browsing-art)";
        for (setting, in_force) in [
            (CoverCardPosition::Top, CoverCardPosition::Top),
            (CoverCardPosition::Middle, CoverCardPosition::Middle),
            (CoverCardPosition::Bottom, CoverCardPosition::Top),
        ] {
            let app = at(setting, View::Albums, spec);
            assert_eq!(place(&app).position, in_force, "{setting:?}");
            // The ⋯ of a card along the top opens below it, hung there by
            // the setting or by the flip, or it opens up over the tabs.
            assert_eq!(
                place(&app).at_top(),
                in_force == CoverCardPosition::Top,
                "{setting:?}"
            );
        }
    }

    /// A floating card keeps to the bottom of the content column: at the
    /// top it would sit on the view's header and search field.
    #[test]
    fn a_floating_card_keeps_to_the_bottom_whatever_the_position() {
        let _guard = BarGuard::take();
        for position in [CoverCardPosition::Top, CoverCardPosition::Middle] {
            let app = at(
                position,
                View::Queue,
                "row(60, main, tabs(*albums, now-playing))",
            );
            assert_eq!(app.bar_place(), BarPlace::Floating);
            let place = place(&app);
            assert_eq!(place.position, CoverCardPosition::Bottom);
            assert_eq!(place.clip, place.area);
        }
    }

    /// Mid-slide the middle card shows only inside its slot, and the parts
    /// of the slide past its resting place claim no parked pointer: the
    /// stopped-pointer re-test reads where it rests.
    #[test]
    fn a_middle_card_rising_past_a_parked_pointer_does_not_claim_it() {
        let _guard = BarGuard::take();
        crate::theme::set_cover_pane_fit(CoverPaneFit::Stretch);
        let mut app = at(CoverCardPosition::Middle, View::Albums, NOW_PLAYING_BESIDE);
        let place = place(&app);
        let rest = card_rect(place.area, CoverCardPosition::Middle);
        // Under the card's resting place, inside its slot.
        let below = Point::new(rest.center_x(), rest.y + rest.height + 8.0);
        assert!(place.clip.contains(below));
        app.lifted_bar_pointer(below);
        let now = Instant::now();
        tick(&mut app, now);
        let mid = (1..8)
            .map(|step| now + SLIDE_DURATION * step / 8)
            .find(|at| {
                app.cover_card_rect(*at)
                    .is_some_and(|card| card.contains(below))
            })
            .expect("the rising card passes over the pointer");
        let card = app.cover_card_rect(mid).expect("drawn");
        assert!(card.y >= place.clip.y && card.y + card.height <= place.clip.y + place.clip.height);
        tick(&mut app, mid);
        assert!(!app.lifted_bar.bar_hovered, "it only passed over it");
        tick(&mut app, now + SLIDE_DURATION * 2);
        assert!(!app.lifted_bar.bar_hovered, "at rest it is not under it");
        // On the resting card, the rise claims it.
        let mut app = at(CoverCardPosition::Middle, View::Albums, NOW_PLAYING_BESIDE);
        app.lifted_bar_pointer(rest.center());
        let now = Instant::now();
        tick(&mut app, now);
        tick(&mut app, now + SLIDE_DURATION * 2);
        assert!(app.lifted_bar.bar_hovered);
    }

    /// The icon in the cover's bottom-right corner stays there under a Top
    /// or Middle card that does not cover it, down or up.
    #[test]
    fn a_top_or_middle_card_leaves_the_theater_corner_alone() {
        let _guard = BarGuard::take();
        crate::theme::set_cover_pane_fit(CoverPaneFit::Stretch);
        let np = PanelKind::NowPlaying;
        for position in [CoverCardPosition::Top, CoverCardPosition::Middle] {
            // A 480 px cover: a Bottom card there reaches the corner.
            let mut app = at(position, View::Albums, "row(75, main, now-playing)");
            assert_eq!(
                app.theater_corner_rise_on(np),
                Some(0.0),
                "{position:?} down"
            );
            shown(&mut app);
            assert_eq!(app.theater_corner_rise_on(np), Some(0.0), "{position:?} up");
        }
    }

    /// Toasts ride on a card only where it rests in the band: a Top or
    /// Middle card on a tall cover never carries them.
    #[test]
    fn a_top_or_middle_card_on_a_tall_cover_leaves_the_toast_on_the_floor() {
        let _guard = BarGuard::take();
        crate::theme::set_cover_pane_fit(CoverPaneFit::Stretch);
        for position in [CoverCardPosition::Top, CoverCardPosition::Middle] {
            let mut app = at(position, View::Albums, "row(75, main, now-playing)");
            shown(&mut app);
            assert_eq!(app.lifted_bar_on_window_bottom(), 0.0, "{position:?}");
        }
    }

    /// A short, narrow cover along the window's bottom, in its corner.
    const SHORT_CORNER: &str = "row(84, main, col(84, empty, now-playing))";

    /// On a short, narrow cover a Top or Middle card covers the icon too,
    /// and leaves no room above itself: the icon goes, down and up.
    #[test]
    fn a_top_or_middle_card_covering_the_theater_corner_takes_it_away() {
        use crate::widgets::theater_corner::{CORNER_BUTTON_SIZE, CORNER_INSET};
        let _guard = BarGuard::take();
        crate::theme::set_cover_pane_fit(CoverPaneFit::Stretch);
        let np = PanelKind::NowPlaying;
        for position in [CoverCardPosition::Top, CoverCardPosition::Middle] {
            let mut app = at(position, View::Albums, SHORT_CORNER);
            let cover = place(&app).area;
            let rest = card_rect(cover, position);
            let corner = CORNER_INSET + CORNER_BUTTON_SIZE;
            assert!(
                rest.y + rest.height > cover.y + cover.height - corner
                    && rest.x + rest.width > cover.x + cover.width - corner,
                "{position:?} covers the icon: {rest:?} on {cover:?}"
            );
            assert_eq!(app.theater_corner_rise_on(np), None, "{position:?} down");
            shown(&mut app);
            assert_eq!(app.theater_corner_rise_on(np), None, "{position:?} up");
        }
    }

    /// A Top card on a short cover along the floor rests in the band, so
    /// the toast sits on its top. It leaves through the cover's top, where
    /// its shown part sticks: the toast keeps to its resting top meanwhile,
    /// rather than climbing to the cover's top and dropping.
    #[test]
    fn a_top_card_in_the_band_keeps_the_toast_at_its_resting_top() {
        let _guard = BarGuard::take();
        crate::theme::set_cover_pane_fit(CoverPaneFit::Stretch);
        let mut app = at(CoverCardPosition::Top, View::Albums, SHORT_CORNER);
        let cover = place(&app).area;
        let rest = card_rect(cover, CoverCardPosition::Top);
        assert!(
            rest.y + rest.height > app.window.height - TOAST_BAND,
            "in the band: {rest:?}"
        );
        shown(&mut app);
        let on_rest = app.window.height - rest.y;
        assert!((app.lifted_bar_on_window_bottom() - on_rest).abs() < 0.5);
        // Mid-slide: the shown part starts at the cover's top.
        app.lifted_bar.chrome = crate::state::ChromeMotion::Shown {
            since: Instant::now() - SLIDE_DURATION / 8,
            from: 1.0,
        };
        let card = app.lifted_bar_rect(Instant::now()).expect("drawn");
        assert!(
            card.height > 0.0 && (card.y - cover.y).abs() < 0.5,
            "{card:?} on {cover:?}"
        );
        assert!((app.lifted_bar_on_window_bottom() - on_rest).abs() < 0.5);
    }

    // ── Its menus ───────────────────────────────────────────────────────

    #[test]
    fn its_menus_hold_it() {
        let _guard = BarGuard::take();
        let mut app = quiet(View::Albums, NOW_PLAYING_BESIDE);
        let later = Instant::now() + HIDE_DELAY * 2;
        app.open_menu = Some(OpenMenu::PlayerModes);
        assert!(app.lifted_bar_target(later), "the ellipsis");
        // The app menu is the card's where no navigation draws it.
        let nav = crate::theme::nav_layout();
        crate::theme::set_nav_layout(nokkvi_data::types::player_settings::NavLayout::None);
        app.open_menu = Some(OpenMenu::Hamburger);
        let held = app.lifted_bar_target(later);
        crate::theme::set_nav_layout(nav);
        assert!(held, "the app menu");
    }
}

// ============================================================================
// The card's own menu
// ============================================================================

mod card_menu {
    use std::time::Instant;

    use iced::Point;
    use nokkvi_data::types::player_settings::{
        CoverCardKeys, CoverCardSurface, OverCoverStyle, SeekbarStyle, TrackInfoDisplay,
    };

    use super::*;
    use crate::{
        app_message::{ContextMenuId, Message, OpenMenu},
        state::{HIDE_DELAY, SLIDE_DURATION},
        update::pane_settings::{PaneSetting, PaneSettingValue},
        widgets::context_menu::join_panel_groups,
    };

    fn lines(menu: Vec<Vec<crate::widgets::context_menu::PanelMenuEntry<Message>>>) -> Vec<String> {
        super::super::pane_settings::lines(&join_panel_groups(menu))
    }

    fn text(rows: &[&str]) -> Vec<String> {
        rows.iter().map(|row| (*row).to_string()).collect()
    }

    /// `labels` as check rows, `on` ticked.
    fn choices(labels: &[&str], on: &str) -> Vec<String> {
        labels
            .iter()
            .map(|label| {
                let mark = if *label == on { "[x]" } else { "[ ]" };
                format!("{mark} {label}")
            })
            .collect()
    }

    /// The settings that shape the card, the seek style the card draws (the
    /// mini player's own in its style), and a reset: none of the docked
    /// bar's own (its style, its mode buttons, Show Active Mode Buttons: the
    /// card has Card Mode Keys).
    #[test]
    fn it_lists_the_settings_that_shape_the_card_and_nothing_else() {
        let _guard = BarGuard::take();
        let seek = (
            crate::theme::seekbar_style(),
            crate::theme::mini_player_seekbar_style(),
        );
        crate::theme::set_strip_or_mini(TrackInfoDisplay::Off);
        crate::theme::set_seekbar_style(SeekbarStyle::Waveform);
        crate::theme::set_mini_player_seekbar_style(SeekbarStyle::Cells);
        let app = super::card::card_app(View::Albums, NOW_PLAYING_BESIDE, true);
        let standard = (lines(app.cover_card_menu()), app.cover_card_menu_settings());
        crate::theme::set_strip_or_mini(TrackInfoDisplay::MiniPlayer);
        let mini = (lines(app.cover_card_menu()), app.cover_card_menu_settings());
        crate::theme::set_seekbar_style(seek.0);
        crate::theme::set_mini_player_seekbar_style(seek.1);

        let head = text(&[
            "# Over the Cover",
            "[x] Player",
            "---",
            "# Over the Cover Style",
            "[x] Card",
            "[ ] Bar",
            "---",
            "# Card Surface",
            "[x] Tinted",
            "[ ] Frosted",
            "[ ] Theme",
            "---",
            "# Card Corners",
            "[x] Match App",
            "[ ] Square",
            "[ ] Round",
            "---",
            "# Card Position",
            "[ ] Top",
            "[ ] Middle",
            "[x] Bottom",
            "---",
            "# Card Mode Keys",
            "[x] All",
            "[ ] Only Active",
            "[ ] None",
            "---",
            "[x] Rating Stars",
            "[x] Auto-Hide",
            "---",
            "# Visualizer Placement",
            "[x] Over Cover",
            "[ ] Bottom Band",
            "[ ] Now Playing Card",
            "---",
            "# Seekbar Style",
        ]);
        let want = |on: &str| -> Vec<String> {
            [
                head.clone(),
                choices(SeekbarStyle::LABELS, on),
                text(&["---", "Reset to Defaults"]),
            ]
            .concat()
        };
        assert_eq!(standard.0, want("Waveform"));
        assert_eq!(mini.0, want("Cells"), "the mini player's own style");
        use PaneSetting as S;
        let listed = |seek| {
            vec![
                S::BarOverCover,
                S::BarOverCoverStyle,
                S::CardSurface,
                S::CardCorners,
                S::CardPosition,
                S::CardModeKeys,
                S::CardRating,
                S::BarOverCoverAutoHide,
                S::VisualizerPlacement,
                seek,
            ]
        };
        assert_eq!(standard.1, listed(S::SeekbarStyle));
        assert_eq!(mini.1, listed(S::MiniSeekbarStyle));
    }

    /// Its Reset to Defaults is its own and writes exactly what the menu
    /// lists, nothing of the bar's (the one list owns both).
    #[test]
    fn its_reset_puts_back_exactly_what_it_lists() {
        use PaneSettingValue::{Choice, Toggle};
        let _guard = BarGuard::take();
        let seek = crate::theme::seekbar_style();
        crate::theme::set_strip_or_mini(TrackInfoDisplay::Off);
        crate::theme::set_seekbar_style(SeekbarStyle::Waveform);
        let mut app = super::card::card_app(View::Albums, NOW_PLAYING_BESIDE, true);
        app.settings.player_bar_card_surface = CoverCardSurface::Frosted;
        app.settings.player_bar_card_corners =
            nokkvi_data::types::player_settings::CoverCardCorners::Round;
        app.settings.player_bar_card_position =
            nokkvi_data::types::player_settings::CoverCardPosition::Middle;
        app.settings.player_bar_over_cover_auto_hide = false;
        app.settings.player_bar_card_rating = false;
        app.settings.player_bar_card_keys = CoverCardKeys::None;
        // The bar's own, which the card menu does not list.
        app.settings.player_bar_show_active_modes = true;
        app.settings.player_bar_menu_modes = vec!["repeat".to_string()];
        let writes = app.cover_card_reset_writes();
        let menu = app.cover_card_menu();
        crate::theme::set_seekbar_style(seek);

        assert_eq!(
            writes,
            [
                (PaneSetting::BarOverCover, Toggle(false)),
                (PaneSetting::CardSurface, Choice("Theme")),
                (PaneSetting::CardCorners, Choice("Square")),
                (PaneSetting::CardPosition, Choice("Bottom")),
                (PaneSetting::CardModeKeys, Choice("All")),
                (PaneSetting::CardRating, Toggle(true)),
                (PaneSetting::BarOverCoverAutoHide, Toggle(true)),
                (PaneSetting::SeekbarStyle, Choice("Classic")),
            ]
        );
        let reset = menu
            .last()
            .and_then(|group| group.first())
            .expect("a reset");
        assert!(matches!(
            reset.message,
            Message::Layout(crate::app_message::LayoutMessage::ResetCoverCardSettings)
        ));
        // The bar's own menu still resets the bar's.
        assert!(
            app.pane_menu_settings(PanelKind::PlayerBar)
                .contains(&PaneSetting::BarShowActiveModes)
        );
    }

    /// The card's menu and its song row's menu hold it up, as the bar's
    /// menus hold the bar; the top strip's song menu beside it does not, and
    /// unfocus closes them.
    #[test]
    fn its_menus_hold_it_and_unfocus_closes_them() {
        let _guard = BarGuard::take();
        crate::theme::set_track_info_display(TrackInfoDisplay::TopBar);
        let mut app = super::card::card_app(View::Albums, NOW_PLAYING_BESIDE, true);
        app.window.focused = true;
        app.lifted_bar.release();
        let later = Instant::now() + HIDE_DELAY * 2 + SLIDE_DURATION;
        let at = |id| OpenMenu::Context {
            id,
            position: Point::ORIGIN,
        };
        for id in [ContextMenuId::CoverCard, ContextMenuId::CoverCardSong] {
            app.open_menu = Some(at(id.clone()));
            assert!(app.bar_menu_open(), "{id:?}");
            assert!(app.lifted_bar_target(later), "{id:?}");
        }
        app.open_menu = Some(at(ContextMenuId::Strip));
        assert!(!app.bar_menu_open(), "the top strip's");
        app.open_menu = Some(at(ContextMenuId::CoverCard));
        let _ = app.update(Message::WindowUnfocused);
        assert_eq!(app.open_menu, None);
    }

    /// A menu from the card or the bar closes when the bar docks or lifts:
    /// nothing draws it where the bar went, so nothing could dismiss it, and
    /// it came back with the card and held it up (Ctrl+E on the classic
    /// Queue docks the bar; Ctrl+E again lifts it).
    #[test]
    fn a_dock_or_a_lift_closes_the_menus_from_the_bar() {
        use crate::app_message::SplitViewMessage;
        let _guard = BarGuard::take();
        let toggle = || Message::SplitView(SplitViewMessage::ToggleBrowsingPanel);
        let at = |id| OpenMenu::Context {
            id,
            position: Point::ORIGIN,
        };
        for menu in [
            at(ContextMenuId::CoverCard),
            at(ContextMenuId::CoverCardSong),
            OpenMenu::PlayerModes,
        ] {
            let mut app = super::card::card_app(View::Queue, "main", true);
            assert_eq!(app.bar_place(), BarPlace::OverCover(BarHost::QueueArtwork));
            app.open_menu = Some(menu.clone());
            let _ = app.update(toggle());
            assert_eq!(app.bar_place(), BarPlace::Docked, "{menu:?}");
            assert_eq!(app.open_menu, None, "{menu:?}: docked");
        }
        // The docked bar's menu, then the split closes: the bar lifts.
        let mut app = super::card::card_app(View::Queue, "main", true);
        let _ = app.update(toggle());
        app.open_menu = Some(OpenMenu::PlayerModes);
        let _ = app.update(toggle());
        assert_eq!(app.bar_place(), BarPlace::OverCover(BarHost::QueueArtwork));
        assert_eq!(app.open_menu, None, "lifted");
        // The strip's menu from a lifted Standard bar, which carries the strip
        // only while lifted (Track Info off): asked once the bar had docked,
        // the menu read as no bar's and stayed, with nothing to dismiss it.
        crate::theme::set_strip_or_mini(TrackInfoDisplay::Off);
        let mut app = super::app(View::Queue, "main", true);
        assert_eq!(app.bar_place(), BarPlace::OverCover(BarHost::QueueArtwork));
        assert!(
            crate::theme::player_bar_strip_edge().is_some(),
            "lifted, it names the song"
        );
        app.open_menu = Some(at(ContextMenuId::Strip));
        let _ = app.update(toggle());
        assert_eq!(app.bar_place(), BarPlace::Docked);
        assert!(
            crate::theme::player_bar_strip_edge().is_none(),
            "docked, no strip"
        );
        assert_eq!(app.open_menu, None, "the strip's menu");
    }

    /// The card's menus close once no card is placed while the bar stays
    /// lifted (a config.toml reload turning the style to Bar): nothing draws
    /// them, and `bar_menu_open` held the bar up. The bar's own menus stay:
    /// the bar draws them.
    #[test]
    fn the_cards_menus_close_once_no_card_is_placed() {
        let _guard = BarGuard::take();
        let at = |id| OpenMenu::Context {
            id,
            position: Point::ORIGIN,
        };
        for id in [ContextMenuId::CoverCard, ContextMenuId::CoverCardSong] {
            let mut app = super::card::card_app(View::Albums, NOW_PLAYING_BESIDE, true);
            app.open_menu = Some(at(id.clone()));
            app.settings.player_bar_over_cover_style = OverCoverStyle::Bar;
            let _ = app.settle_pane_layout();
            assert!(
                matches!(app.bar_place(), BarPlace::OverCover(_)),
                "{id:?}: still lifted"
            );
            assert_eq!(app.open_menu, None, "{id:?}");
        }
        let mut app = super::card::card_app(View::Albums, NOW_PLAYING_BESIDE, true);
        app.open_menu = Some(OpenMenu::PlayerModes);
        app.settings.player_bar_over_cover_style = OverCoverStyle::Bar;
        let _ = app.settle_pane_layout();
        assert_eq!(app.open_menu, Some(OpenMenu::PlayerModes), "the bar's ⋯");
    }

    /// The card's three dots go once every mode has a key, and their menu with
    /// them: nothing draws it then, so nothing could dismiss it, and it held
    /// the card up. The bar's own mode settings have no say in it.
    #[test]
    fn the_modes_menu_closes_with_the_cards_three_dots() {
        let _guard = BarGuard::take();
        for spec in [NOW_PLAYING_BESIDE, "row(62, main, now-playing-card)"] {
            let mut app = super::card::card_app(View::Albums, spec, true);
            assert!(app.card_site().is_some(), "{spec}");
            for keys in [CoverCardKeys::OnlyActive, CoverCardKeys::None] {
                app.settings.player_bar_card_keys = keys;
                app.settings.player_bar_menu_modes = Vec::new();
                app.open_menu = Some(OpenMenu::PlayerModes);
                let _ = app.settle_pane_layout();
                assert_eq!(app.open_menu, Some(OpenMenu::PlayerModes), "{spec}");
            }
            app.settings.player_bar_card_keys = CoverCardKeys::All;
            app.settings.player_bar_menu_modes = vec!["eq".to_owned()];
            let _ = app.settle_pane_layout();
            assert_eq!(app.open_menu, None, "{spec}: every mode has a key");
        }
    }

    /// The song's menu closes once a station plays: the card's song row, and
    /// the strip the lifted bar carries, have no menu for a station, so
    /// nothing drew it or could dismiss it, and it held the card or bar up.
    /// The card's own menu stays: the card draws it for a station too.
    #[test]
    fn the_songs_menu_closes_once_a_station_plays() {
        let _guard = BarGuard::take();
        let station = || {
            crate::state::ActivePlayback::Radio(crate::state::RadioPlaybackState {
                station: nokkvi_data::types::radio_station::RadioStation {
                    id: "r1".into(),
                    name: "KEXP".into(),
                    stream_url: "http://example.invalid/kexp".into(),
                    home_page_url: None,
                    cover_art: None,
                },
                icy_artist: None,
                icy_title: None,
                icy_url: None,
            })
        };
        let at = |id| OpenMenu::Context {
            id,
            position: Point::ORIGIN,
        };
        let mut app = super::card::card_app(View::Albums, NOW_PLAYING_BESIDE, true);
        app.open_menu = Some(at(ContextMenuId::CoverCardSong));
        app.active_playback = station();
        let _ = app.settle_pane_layout();
        assert_eq!(app.open_menu, None, "the song's menu");
        let mut app = super::card::card_app(View::Albums, NOW_PLAYING_BESIDE, true);
        app.open_menu = Some(at(ContextMenuId::CoverCard));
        app.active_playback = station();
        let _ = app.settle_pane_layout();
        assert_eq!(
            app.open_menu,
            Some(at(ContextMenuId::CoverCard)),
            "the card's own"
        );
        // The strip's song menu from the lifted Bar style (Track Info off: the
        // lifted bar carries the strip): no strip draws a menu for a station.
        crate::theme::set_strip_or_mini(TrackInfoDisplay::Off);
        let mut app = super::app(View::Albums, NOW_PLAYING_BESIDE, true);
        assert_eq!(app.layout.player_dock, crate::theme::PlayerDock::Lifted);
        app.open_menu = Some(at(ContextMenuId::Strip));
        assert!(app.bar_menu_open(), "it holds the bar");
        app.active_playback = station();
        let _ = app.settle_pane_layout();
        assert_eq!(app.open_menu, None, "the strip's song menu");
        // With the setting off, as before it existed.
        let mut app = super::app(View::Albums, NOW_PLAYING_BESIDE, false);
        app.open_menu = Some(at(ContextMenuId::Strip));
        app.active_playback = station();
        let _ = app.settle_pane_layout();
        assert_eq!(
            app.open_menu,
            Some(at(ContextMenuId::Strip)),
            "the setting off"
        );
    }

    /// Auto-Hide sits right after the style wherever the style is listed
    /// (the bar's menu, the cover it sits on, the classic Queue column), for
    /// both styles; Card Surface stays on the card's own menu.
    #[test]
    fn auto_hide_follows_the_style_wherever_it_is_listed() {
        let _guard = BarGuard::take();
        let rows = |app: &crate::Nokkvi, panel| lines(app.pane_setting_menu(panel));
        let after_style = |rows: &[String]| -> Vec<String> {
            rows.iter()
                .skip_while(|row| row.as_str() != "# Over the Cover Style")
                .skip_while(|row| row.as_str() != "---")
                .take(2)
                .cloned()
                .collect()
        };
        for style in [OverCoverStyle::Card, OverCoverStyle::Bar] {
            let mut app = styled_app(View::Albums, NOW_PLAYING_BESIDE, true, style);
            for panel in [PanelKind::PlayerBar, PanelKind::NowPlaying] {
                let rows = rows(&app, panel);
                assert_eq!(
                    after_style(&rows),
                    ["---", "[x] Auto-Hide"],
                    "{style:?} {panel:?}"
                );
                for card_only in ["# Card Surface", "# Card Position"] {
                    assert!(
                        !rows.contains(&card_only.to_string()),
                        "{card_only} {panel:?}"
                    );
                }
            }
            app.settings.player_bar_over_cover_auto_hide = false;
            assert!(rows(&app, PanelKind::PlayerBar).contains(&"[ ] Auto-Hide".to_string()));
        }
        // Off, the style changes nothing on screen, nor does Auto-Hide.
        let app = styled_app(
            View::Albums,
            NOW_PLAYING_BESIDE,
            false,
            OverCoverStyle::Card,
        );
        for panel in [PanelKind::PlayerBar, PanelKind::NowPlaying] {
            let rows = rows(&app, panel);
            assert!(
                !rows.iter().any(|row| row.contains("Auto-Hide")),
                "{panel:?}"
            );
        }
        // The classic Queue column, in the same words.
        let column =
            crate::update::pane_settings::bar_over_cover_auto_hide_rows(false, |_| Message::NoOp);
        assert_eq!(
            super::super::pane_settings::lines(&column),
            ["[ ] Auto-Hide"]
        );
    }
}

/// Card Corners reaches the drawn card and its small cover, inside the pane's
/// margin: the window is drawn, not only measured.
#[tokio::test]
async fn card_corners_reaches_the_drawn_card() {
    use iced::advanced::{
        Layout, Renderer as _, Widget as _,
        renderer::{Headless, Style},
    };
    use nokkvi_data::types::player_settings::{CoverCardCorners, RoundedMode};
    let mut renderer = crate::test_helpers::software_renderer().await;
    let _guard = super::bar_over_cover::BarGuard::take();
    let window = iced::Size::new(1200.0, 900.0);
    let mut draw = |corners: CoverCardCorners| {
        let mut app = card::card_app(
            crate::View::Albums,
            "row(50, main, now-playing-card)",
            false,
        );
        app.settings.player_bar_card_corners = corners;
        let _ = app.update(crate::app_message::Message::WindowResized(
            window.width,
            window.height,
        ));
        let rect = app.card_pane_rect().expect("the card in its pane");
        let mut view = app.view(iced::window::Id::unique());
        let tree = crate::test_helpers::mount(&renderer, &mut view, window);
        renderer.reset(iced::Rectangle::with_size(window));
        view.draw(
            &tree,
            &mut renderer,
            &iced::Theme::Dark,
            &Style {
                text_color: iced::Color::WHITE,
            },
            Layout::new(tree.size),
            iced::mouse::Cursor::Unavailable,
            &iced::Rectangle::with_size(window),
        );
        let shot = renderer.screenshot(iced::Size::new(1200, 900), 1.0, iced::Color::BLACK);
        let at = |x: f32, y: f32| {
            let i = (y as usize * 1200 + x as usize) * 4;
            [shot[i], shot[i + 1], shot[i + 2]]
        };
        // Outside the card's left edge is the seam, inside it the card.
        let mid = rect.y + 40.0;
        assert_ne!(
            at(rect.x - 2.0, mid),
            at(rect.x + 3.0, mid),
            "the card starts at its rect"
        );
        assert_eq!(at(rect.x + 3.0, mid), at(rect.x + 8.0, mid));
        let differ = (0..rect.width as usize)
            .flat_map(|x| (0..rect.height as usize).map(move |y| (x, y)))
            .map(|(x, y)| at(rect.x + x as f32, rect.y + y as f32))
            .collect::<Vec<_>>();
        (rect, differ)
    };
    let prior = crate::theme::rounded_mode();
    for mode in [RoundedMode::Off, RoundedMode::On] {
        crate::theme::set_rounded_mode(mode);
        let (rect, square) = draw(CoverCardCorners::Square);
        let (_, round) = draw(CoverCardCorners::Round);
        crate::theme::set_rounded_mode(prior);
        let h = rect.height as usize;
        let changed: Vec<_> = square
            .iter()
            .zip(&round)
            .enumerate()
            .filter(|(_, (a, b))| a != b)
            .map(|(i, _)| (i / h, i % h))
            .collect();
        let w = rect.width as usize;
        let on_card = |&(x, y): &(usize, usize)| (x < 24 || x + 24 > w) && (y < 24 || y + 24 > h);
        assert!(
            changed.iter().any(on_card),
            "{mode:?}: the card's own corners"
        );
        assert!(
            changed.iter().filter(|p| !on_card(p)).count() > 100,
            "{mode:?}: the small cover"
        );
    }
}

/// The margin beside bars and a sidebar docked on the card's own pane.
#[test]
fn a_card_pane_keeps_its_margin_beside_what_is_docked_on_it() {
    use crate::widgets::cover_card::PANE_MARGIN as M;
    let _guard = super::bar_over_cover::BarGuard::take();
    let prior = crate::theme::nav_layout();
    for (side, spec, wanted) in [
        (
            false,
            "col(50, main, over(now-playing-card, nav))",
            [M, M, M, M],
        ),
        (
            false,
            "col(50, under(now-playing-card, nav), main)",
            [M, M, M, M],
        ),
        (
            true,
            "row(50, main, left(now-playing-card, side-nav))",
            [M, M, M, M],
        ),
        (true, "row(50, now-playing-card, main)", [M, 0.0, M, M]),
    ] {
        crate::theme::set_nav_layout(if side {
            nokkvi_data::types::player_settings::NavLayout::Side
        } else {
            nokkvi_data::types::player_settings::NavLayout::Top
        });
        let mut app = card::card_app(crate::View::Albums, spec, false);
        let _ = app.update(crate::app_message::Message::WindowResized(1200.0, 900.0));
        let body = app.card_pane_body();
        let card = app.card_pane_rect();
        crate::theme::set_nav_layout(prior);
        let (body, card) = (body.expect(spec), card.expect(spec));
        assert_eq!(
            [
                card.y - body.y,
                body.x + body.width - card.x - card.width,
                body.y + body.height - card.y - card.height,
                card.x - body.x
            ],
            wanted,
            "{spec}"
        );
    }
}

/// The card's margin is in everything that is sized by the card: its pane's
/// least size, with the editor's title bar too, what rides on its rows and
/// the scale it is drawn at.
#[test]
fn what_is_sized_by_the_card_counts_its_margin() {
    use crate::{
        app_message::Message,
        widgets::cover_card::{DOCK_GAP, PANE_MARGIN as M, PANE_MIN_CARD, in_pane, rows_in_pane},
    };
    let _guard = BarGuard::take();
    let wide = |spec: &str, editing: bool| {
        let mut app = card::card_app(View::Albums, spec, false);
        app.layout.editing = editing;
        let _ = app.update(Message::WindowResized(1200.0, 900.0));
        app
    };
    // The gap is at its right, the window at its left.
    let app = wide("row(24px, now-playing-card, main)", false);
    let body = app.card_pane_body().expect("its pane");
    assert_eq!(body.width, PANE_MIN_CARD.width + M);
    // Under the editor its title bar is over the card, and the margin back.
    let app = wide("col(-24px, main, now-playing-card)", true);
    let card = app.card_pane_rect().expect("the card");
    assert_eq!(card.height, PANE_MIN_CARD.height);

    let app = wide("row(37, now-playing-card, main)", false);
    let card = app.card_pane_rect().expect("the card");
    let rows = rows_in_pane(card.size());
    assert!(rows.spare > 100.0, "a tall pane");
    // The top navigation is over it, so its margin there is a gap or its own.
    let above = if card.y > app.pane_body_rect(card::card_pane(&app)).y {
        M
    } else {
        DOCK_GAP
    };
    let bar = app.chrome_rect(nokkvi_data::types::pane_layout::Chrome::PlayerBar);
    assert_eq!(
        (bar.y, bar.height),
        (
            card.y + rows.spare - above,
            above + 2.0 * rows.padding + rows.height + M
        )
    );
    assert_eq!(app.player_bar_scale(), in_pane(card.size()).1);
}

/// The visualizer placed in the card (`VisualizerPlacement::NowPlayingCard`).
mod visualizer_in_the_card {
    use std::time::{Duration, Instant};

    use nokkvi_data::types::{pane_layout::PanelKind, player_settings::VisualizationMode};

    use super::*;
    use crate::{
        state::{ChromeMotion, SLIDE_DURATION},
        update::pane_settings::{PaneSetting as S, PaneSettingValue},
        visualizer_config::{PictureVisualizerPlacement, VisualizerPlacement},
        widgets::visualizer::{VisualizationMode as Drawn, VisualizerSlots},
    };

    const CARD_PANE: &str = "col(70, main, now-playing-card)";
    /// Taller than wide: the card's cover sits above its controls.
    const STACKED_PANE: &str = "row(70, main, now-playing-card)";

    /// `spec` with `mode` on, every mode placed in the card.
    fn placed(spec: &str, over: bool, mode: VisualizationMode) -> crate::Nokkvi {
        placed_in(View::Albums, spec, over, mode)
    }

    /// [`placed`] with `view` as the main view.
    fn placed_in(view: View, spec: &str, over: bool, mode: VisualizationMode) -> crate::Nokkvi {
        let mut app = super::card::card_app(view, spec, over);
        app.settings.visualization_mode = mode;
        app.settings.visualizer.bars.placement = VisualizerPlacement::NowPlayingCard;
        app.settings.visualizer.lines.placement = VisualizerPlacement::NowPlayingCard;
        app.settings.visualizer.scope.placement = PictureVisualizerPlacement::NowPlayingCard;
        app.settings.visualizer.milkdrop.placement = PictureVisualizerPlacement::NowPlayingCard;
        *app.visualizer_config.write() = app.settings.visualizer.clone();
        app.playback.playing = true;
        app
    }

    fn slots(app: &crate::Nokkvi) -> VisualizerSlots {
        app.visualizer_slots(&app.settings.visualizer)
    }

    fn at(card: Option<Drawn>, over_art: Option<Drawn>) -> VisualizerSlots {
        VisualizerSlots {
            card,
            over_art,
            bottom_band: None,
        }
    }

    /// In the card wherever one is drawn, over the cover where none is, and
    /// in the Visualizer pane while the layout has one: always one place.
    #[test]
    fn it_follows_the_card_and_falls_back_to_the_cover() {
        let _guard = BarGuard::take();
        for (mode, drawn) in [
            (VisualizationMode::Bars, Drawn::Bars),
            (VisualizationMode::Lines, Drawn::Lines),
            (VisualizationMode::Scope, Drawn::Scope),
            (VisualizationMode::Milkdrop, Drawn::Milkdrop),
        ] {
            let app = placed(CARD_PANE, false, mode);
            assert_eq!(slots(&app), at(Some(drawn), None), "a card pane");
            let app = placed(NOW_PLAYING_BESIDE, true, mode);
            assert_eq!(slots(&app), at(Some(drawn), None), "a card on a cover");
            let app = placed(NOW_PLAYING_BESIDE, false, mode);
            assert_eq!(slots(&app), at(None, Some(drawn)), "no card");
            let app = placed(
                "col(70, row(50, main, visualizer), now-playing-card)",
                false,
                mode,
            );
            assert_eq!(slots(&app), at(None, Some(drawn)), "a Visualizer pane");
            let mut app = placed(CARD_PANE, false, mode);
            app.theater.active = true;
            assert_eq!(slots(&app), at(None, Some(drawn)), "Theater Mode");
        }
        // A pane too narrow for the small cover keeps the Bars, and sends the
        // modes that need that cover back over the big one.
        let narrow = "row(80, main, col(-160px, now-playing, now-playing-card))";
        let app = placed(narrow, false, VisualizationMode::Bars);
        let site = app.card_site().expect("a card");
        assert!(!crate::widgets::cover_card::draws_small_cover(site.room()));
        assert_eq!(slots(&app), at(Some(Drawn::Bars), None));
        let app = placed(narrow, false, VisualizationMode::Milkdrop);
        assert_eq!(slots(&app), at(None, Some(Drawn::Milkdrop)));
    }

    /// A card pane is a place that draws it, so the frames run with no cover
    /// in the layout; a card slid out of sight takes them with it.
    #[test]
    fn its_frames_run_while_the_card_shows() {
        let _guard = BarGuard::take();
        let app = placed(CARD_PANE, false, VisualizationMode::Bars);
        assert!(app.frames_wanted(), "a card pane");

        let long_ago = Instant::now()
            .checked_sub(SLIDE_DURATION * 4 + Duration::from_secs(1))
            .unwrap();
        let mut app = placed(NOW_PLAYING_BESIDE, true, VisualizationMode::Bars);
        app.lifted_bar.chrome = ChromeMotion::Shown {
            since: long_ago,
            from: 1.0,
        };
        assert!(app.frames_wanted(), "up on its cover");
        app.lifted_bar.chrome = ChromeMotion::Hidden {
            since: long_ago,
            from: 0.0,
        };
        assert!(!app.frames_wanted(), "gone from its cover");
    }

    /// The boat has no sea in the card.
    #[test]
    fn the_boat_stays_out_of_the_card() {
        let _guard = BarGuard::take();
        for (spec, sails) in [(CARD_PANE, false), (NOW_PLAYING_BESIDE, true)] {
            let mut app = placed(spec, false, VisualizationMode::Lines);
            app.visualizer_config.write().lines.boat = true;
            crate::update::boat::step_boat(&mut app, Instant::now());
            assert_eq!(app.boat.visible, sails, "{spec}");
        }
    }

    /// Both of the card's menus list the placement of the mode on, and the
    /// cover toggle under it only while the card has the visualizer.
    #[test]
    fn the_cards_menus_list_where_it_goes() {
        let _guard = BarGuard::take();
        let listed = |app: &crate::Nokkvi| -> Vec<Vec<S>> {
            [
                app.pane_menu_settings(PanelKind::NowPlayingCard),
                app.cover_card_menu_settings(),
            ]
            .into_iter()
            .map(|menu| {
                menu.into_iter()
                    .filter(|s| {
                        matches!(
                            s,
                            S::VisualizerPlacement
                                | S::PictureVisualizerPlacement
                                | S::CardVisualizerOverCover
                        )
                    })
                    .collect()
            })
            .collect()
        };
        for mode in [VisualizationMode::Bars, VisualizationMode::Lines] {
            let mut app = placed(STACKED_PANE, false, mode);
            let both = vec![S::VisualizerPlacement, S::CardVisualizerOverCover];
            assert_eq!(listed(&app), [both.clone(), both]);
            assert_eq!(
                app.pane_setting_now(S::VisualizerPlacement),
                PaneSettingValue::Choice("Now Playing Card")
            );
            app.settings.visualizer.bars.placement = VisualizerPlacement::BottomBand;
            app.settings.visualizer.lines.placement = VisualizerPlacement::BottomBand;
            *app.visualizer_config.write() = app.settings.visualizer.clone();
            let placement = vec![S::VisualizerPlacement];
            assert_eq!(listed(&app), [placement.clone(), placement]);
        }
        for mode in [VisualizationMode::Scope, VisualizationMode::Milkdrop] {
            let app = placed(CARD_PANE, false, mode);
            let own = vec![S::PictureVisualizerPlacement];
            assert_eq!(
                listed(&app),
                [own.clone(), own.clone()],
                "{mode:?}: no bottom band"
            );
            let app = placed(STACKED_PANE, false, mode);
            assert_eq!(listed(&app), [own.clone(), own], "{mode:?}: always on it");
            assert_eq!(
                app.pane_setting_now(S::PictureVisualizerPlacement),
                PaneSettingValue::Choice("Now Playing Card")
            );
        }
        let app = placed(CARD_PANE, false, VisualizationMode::Off);
        assert_eq!(listed(&app), [vec![], vec![]]);

        // Bars behind a card whose cover sits beside the controls, a wide
        // pane's or any lifted card's: nothing for the check to change.
        let beside = vec![S::VisualizerPlacement];
        for (spec, over) in [
            (CARD_PANE, false),
            (super::super::bar_over_cover::NOW_PLAYING_BESIDE, true),
        ] {
            let app = placed(spec, over, VisualizationMode::Bars);
            assert_eq!(slots(&app), at(Some(Drawn::Bars), None), "{spec}");
            assert_eq!(listed(&app), [beside.clone(), beside.clone()], "{spec}");
        }
        // A Visualizer pane has every mode, whatever its placement.
        for mode in [VisualizationMode::Bars, VisualizationMode::Scope] {
            let app = placed(
                "col(70, row(50, main, visualizer), now-playing-card)",
                false,
                mode,
            );
            assert_eq!(slots(&app).card, None);
            assert_eq!(listed(&app), [vec![], vec![]], "{mode:?}");
        }
    }

    /// The card is the one place a mode placed on it can be seen, so stepping
    /// to it or away from it brings the card up, as shuffle and volume do.
    #[test]
    fn a_new_mode_brings_up_the_card_it_plays_on() {
        let _guard = BarGuard::take();
        let stepped = |placement: VisualizerPlacement, mode| {
            let mut app = placed(super::super::bar_over_cover::NOW_PLAYING_BESIDE, true, mode);
            app.settings.visualizer.lines.placement = placement;
            app.settings.visualizer.bars.placement = placement;
            *app.visualizer_config.write() = app.settings.visualizer.clone();
            app.window.focused = true;
            app.note_bar_changes();
            app.lifted_bar.release();
            assert!(!app.lifted_bar_target(Instant::now()), "down");
            app.note_bar_changes();
            assert!(!app.lifted_bar_target(Instant::now()), "nothing new");
            let _ = app.update(crate::app_message::Message::Playback(
                crate::app_message::PlaybackMessage::CycleVisualization,
            ));
            app.lifted_bar_target(Instant::now())
        };
        let card = VisualizerPlacement::NowPlayingCard;
        assert!(stepped(card, VisualizationMode::Bars), "Bars to Lines");
        assert!(stepped(card, VisualizationMode::Off), "Off to Bars");
        let cover = VisualizerPlacement::OverCover;
        assert!(!stepped(cover, VisualizationMode::Bars), "over the cover");
    }

    /// MilkDrop on the card's cover brings its preset controls to both of the
    /// card's menus, first; played anywhere else, that surface's menu has
    /// them.
    #[test]
    fn milkdrop_in_the_card_has_its_preset_controls_there() {
        use crate::app_message::Message;
        let _guard = BarGuard::take();
        // Whether the six preset rows lead each menu.
        let presets_lead = |app: &crate::Nokkvi| {
            [
                app.cover_card_menu(),
                app.pane_setting_menu(PanelKind::NowPlayingCard),
            ]
            .map(|menu| {
                let presets: Vec<usize> = menu
                    .iter()
                    .map(|group| {
                        let is_preset = |message: &Message| matches!(message, Message::Milkdrop(_));
                        group.iter().filter(|row| is_preset(&row.message)).count()
                    })
                    .collect();
                assert_eq!(presets[1..].iter().sum::<usize>(), 0);
                presets[0] == 6 && menu[0].len() == 6
            })
        };
        let mut app = placed(CARD_PANE, false, VisualizationMode::Milkdrop);
        assert_eq!(presets_lead(&app), [true; 2]);
        app.settings.visualizer.milkdrop.placement = PictureVisualizerPlacement::OverCover;
        *app.visualizer_config.write() = app.settings.visualizer.clone();
        assert_eq!(presets_lead(&app), [false; 2]);
        let app = placed(CARD_PANE, false, VisualizationMode::Scope);
        assert_eq!(presets_lead(&app), [false; 2]);
    }

    /// MilkDrop on the card leaves the big cover as any other mode there
    /// does: the lyrics over it keep their blurred backdrop.
    #[test]
    fn milkdrop_on_the_card_leaves_the_lyrics_their_blurred_cover() {
        use nokkvi_data::types::player_settings::{LyricsBackdropBlur, LyricsMode};
        let _guard = BarGuard::take();
        let blurred = |app: &mut crate::Nokkvi| {
            app.library.queue_songs =
                vec![crate::test_helpers::make_queue_song("s1", "T", "A", "Al")].into();
            app.scrobble.tracked_song_id = Some("s1".to_string());
            app.settings.lyrics_mode = LyricsMode::On;
            app.settings.lyrics_backdrop_blur = LyricsBackdropBlur::Medium;
            let pixel = |v: u8| iced::widget::image::Handle::from_rgba(1, 1, vec![v, v, v, 255]);
            let sharp = pixel(9);
            app.artwork.lyrics_blurred = Some(crate::state::LyricsBlurredCover {
                album_id: "album_s1".to_string(),
                source_id: sharp.id(),
                level: LyricsBackdropBlur::Medium,
                handle: Some(pixel(0)),
                frosted_ready: true,
                allocations: Vec::new(),
            });
            app.artwork.large_artwork.put("album_s1".to_string(), sharp);
            app.lyrics_blurred_cover_for_view().is_some()
        };
        for (view, spec, over) in [
            (View::Albums, NOW_PLAYING_BESIDE, true),
            (
                View::Albums,
                "col(70, row(60, main, now-playing), now-playing-card)",
                false,
            ),
            (View::Queue, "main", true),
        ] {
            for mode in [VisualizationMode::Scope, VisualizationMode::Milkdrop] {
                let mut app = placed_in(view, spec, over, mode);
                assert!(slots(&app).card.is_some(), "{spec} {mode:?}");
                assert!(blurred(&mut app), "{spec} {mode:?}");
            }
            // Over the cover it is the picture there, and nothing is left to
            // blur.
            let mut app = placed_in(view, spec, over, VisualizationMode::Milkdrop);
            app.settings.visualizer.milkdrop.placement = PictureVisualizerPlacement::OverCover;
            *app.visualizer_config.write() = app.settings.visualizer.clone();
            assert!(!blurred(&mut app), "{spec}, over the cover");
        }
    }

    /// The Queue cover's own menu has the preset controls only while MilkDrop
    /// is on that cover.
    #[test]
    fn the_queue_covers_menu_has_presets_only_where_milkdrop_plays() {
        let _guard = BarGuard::take();
        let mut app = placed_in(View::Queue, "main", true, VisualizationMode::Milkdrop);
        assert_eq!(slots(&app).card, Some(Drawn::Milkdrop));
        assert!(!app.build_queue_view_data(Default::default()).milkdrop_on);
        app.settings.visualizer.milkdrop.placement = PictureVisualizerPlacement::OverCover;
        *app.visualizer_config.write() = app.settings.visualizer.clone();
        assert!(app.build_queue_view_data(Default::default()).milkdrop_on);
    }

    /// The preset picker previews on the card, so the card comes up with it
    /// and stays until it closes, wherever the pointer goes.
    #[test]
    fn the_preset_picker_holds_the_card_it_previews_on() {
        let _guard = BarGuard::take();
        let open = |app: &mut crate::Nokkvi| {
            app.window.focused = true;
            app.lifted_bar.release();
            app.milkdrop.picker = Some(crate::widgets::milkdrop_picker::MilkdropPickerState::new(
                &app.milkdrop.library,
                None,
                false,
            ));
        };
        let later = Instant::now() + Duration::from_secs(10);
        let mut app = placed(NOW_PLAYING_BESIDE, true, VisualizationMode::Milkdrop);
        open(&mut app);
        assert!(app.lifted_bar_target(later), "up while it previews");
        app.milkdrop.picker = None;
        assert!(!app.lifted_bar_target(later), "and let go with it");
        // Over the cover the card would only lie on the preview.
        let mut app = placed(NOW_PLAYING_BESIDE, true, VisualizationMode::Milkdrop);
        app.settings.visualizer.milkdrop.placement = PictureVisualizerPlacement::OverCover;
        *app.visualizer_config.write() = app.settings.visualizer.clone();
        open(&mut app);
        assert!(!app.lifted_bar_target(later));
    }

    /// One pick is one save, however many modes it moves: one that can't be
    /// saved says so once.
    #[tokio::test(flavor = "multi_thread")]
    async fn a_pick_that_cannot_be_saved_says_so_once() {
        let _guard = BarGuard::take();
        let (mut app, db) = crate::update::tests::library::test_app_with_shell().await;
        let mgr = app
            .app_service
            .as_ref()
            .expect("a shell")
            .settings()
            .settings_manager();
        // A file of its own: the process has one config.toml for all tests.
        let broken = db.with_extension("broken.toml");
        std::fs::write(&broken, "[visualizer\nopacity = ").unwrap();
        mgr.lock().await.write_toml_to(broken.clone());
        app.settings.visualization_mode = VisualizationMode::Bars;
        tokio::task::block_in_place(|| {
            let _ = app.handle_set_pane_setting(
                S::VisualizerPlacement,
                PaneSettingValue::Choice("Now Playing Card"),
            );
        });
        let _ = std::fs::remove_file(broken);
        let _ = std::fs::remove_file(db);
        assert_eq!(app.toast.toasts.len(), 1);
        assert_eq!(
            app.settings.visualizer.scope.placement,
            PictureVisualizerPlacement::NowPlayingCard,
            "in effect all the same"
        );
    }

    /// A reset puts every mode back as a pick does, also when the mode that
    /// is on sits at the default already.
    #[tokio::test(flavor = "multi_thread")]
    async fn a_reset_moves_every_mode_as_a_pick_does() {
        let _guard = BarGuard::take();
        let (mut app, db) = crate::update::tests::library::test_app_with_shell().await;
        app.settings.visualization_mode = VisualizationMode::Bars;
        tokio::task::block_in_place(|| {
            let _ = app.handle_set_pane_setting(
                S::VisualizerPlacement,
                PaneSettingValue::Choice("Now Playing Card"),
            );
            // Bars put back alone, in the Settings.
            let _ = app.handle_visualizer_config_write(
                crate::visualizer_config::keys::BARS_PLACEMENT.to_string(),
                crate::views::settings::items::SettingValue::Enum {
                    val: VisualizerPlacement::OverCover.as_wire_str().to_string(),
                    options: Vec::new(),
                },
                None,
            );
            let _ = app.handle_reset_cover_card_settings();
        });
        let _ = std::fs::remove_file(db);
        let v = &app.settings.visualizer;
        assert_eq!(v.lines.placement, VisualizerPlacement::OverCover);
        assert_eq!(v.scope.placement, PictureVisualizerPlacement::OverCover);
        assert_eq!(v.milkdrop.placement, PictureVisualizerPlacement::OverCover);
    }

    /// [`placed`] in a card pane of its own, with a visualizer to draw.
    fn with_visualizer(mode: VisualizationMode) -> crate::Nokkvi {
        let mut app = placed(CARD_PANE, false, mode);
        app.visualizer = Some(crate::widgets::visualizer::Visualizer::new(
            192,
            app.visualizer_config.clone(),
            app.milkdrop.shared.clone(),
        ));
        app
    }

    /// The card is handed the visualizer placed in it, with its own height and
    /// spot; placed anywhere else, none.
    #[test]
    fn the_card_is_handed_the_visualizer_placed_in_it() {
        let _guard = BarGuard::take();
        let app = with_visualizer(VisualizationMode::Bars);
        let of = |app: &crate::Nokkvi| app.card_visualizer(app.card_site().expect("a card"));
        {
            let mut cfg = app.visualizer_config.write();
            cfg.height_percent = 0.2;
            cfg.card_height_percent = 0.55;
            cfg.card_over_cover = false;
        }
        let card = of(&app).expect("in the card");
        assert_eq!(card.mode, Drawn::Bars);
        assert_eq!((card.height_percent, card.over_cover), (0.55, false));
        assert_eq!((card.scale, card.shown), (app.player_bar_scale(), 1.0));
        app.visualizer_config.write().bars.placement = VisualizerPlacement::OverCover;
        assert!(of(&app).is_none());
    }

    /// The card's text is kept legible over every shade the bars are drawn
    /// in: a 3D bar's dark sides and light tops, and a Pulse at its loudest,
    /// reach further than the theme's own colours.
    #[test]
    fn the_card_is_told_every_shade_of_its_bars() {
        use nokkvi_data::types::visualizer_config::BarsGradientMode;
        let _guard = BarGuard::take();
        let app = with_visualizer(VisualizationMode::Bars);
        let brightness = |app: &crate::Nokkvi| {
            let card = app
                .card_visualizer(app.card_site().expect("a card"))
                .expect("in the card");
            card.colors
                .iter()
                .map(|c| c.r + c.g + c.b)
                .fold((3.0_f32, 0.0_f32), |(low, high), c| {
                    (low.min(c), high.max(c))
                })
        };
        {
            let mut cfg = app.visualizer_config.write();
            cfg.bars.gradient_mode = BarsGradientMode::Static;
            cfg.bars.bar_depth_3d = 0.0;
        }
        let (low, high) = brightness(&app);
        app.visualizer_config.write().bars.gradient_mode = BarsGradientMode::Pulse;
        let (_, pulse) = brightness(&app);
        assert!(pulse > high + 0.05, "{pulse} against {high}");
        {
            let mut cfg = app.visualizer_config.write();
            cfg.bars.gradient_mode = BarsGradientMode::Static;
            cfg.bars.bar_depth_3d = 6.0;
        }
        let (side, top) = brightness(&app);
        assert!(side < low * 0.5, "{side} against {low}");
        assert!(top > high + 0.05, "{top} against {high}");
    }

    /// A layout whose only place for MilkDrop is the card runs it there.
    #[test]
    fn milkdrop_runs_with_only_the_card_to_draw_it() {
        let _guard = BarGuard::take();
        let mut app = with_visualizer(VisualizationMode::Milkdrop);
        app.main_window_id = Some(iced::window::Id::unique());
        app.playback.paused = false;
        app.milkdrop.shared.mark_mounted();
        assert!(app.milkdrop_is_running());
    }

    /// A cover pane lists the visualizer among its layers only while its
    /// placement sends it to a cover: with the card or the bottom band
    /// drawing it, the check changed nothing on screen.
    #[test]
    fn a_cover_lists_the_visualizer_only_while_it_goes_over_covers() {
        use nokkvi_data::types::pane_layout::PlayingLayer;
        let _guard = BarGuard::take();
        let spec = "col(70, row(60, main, now-playing), now-playing-card)";
        let lists = |app: &crate::Nokkvi| {
            app.panel_could_host(PanelKind::NowPlaying, PlayingLayer::Visualizer)
        };
        for mode in [VisualizationMode::Bars, VisualizationMode::Milkdrop] {
            assert!(!lists(&placed(spec, false, mode)), "{mode:?} on the card");
        }
        let mut app = placed(spec, false, VisualizationMode::Bars);
        for (placement, listed) in [
            (VisualizerPlacement::OverCover, true),
            (VisualizerPlacement::BottomBand, false),
        ] {
            app.settings.visualizer.bars.placement = placement;
            *app.visualizer_config.write() = app.settings.visualizer.clone();
            assert_eq!(lists(&app), listed, "{placement:?}");
        }
        app.settings.visualization_mode = VisualizationMode::Off;
        assert!(lists(&app), "off, it is the pane's to set ahead of time");
    }

    /// The big cover's menu steps the visualizer wherever that plays: with it
    /// on the card or in the bottom band, a layer turned off earlier on this
    /// cover says nothing about it, and took the modes off the menu.
    #[test]
    fn a_cover_steps_the_visualizer_wherever_it_plays() {
        use nokkvi_data::types::pane_layout::PlayingLayer;
        let _guard = BarGuard::take();
        let spec = "col(70, row(60, main, now-playing), now-playing-card)";
        for (placement, layer, steps) in [
            (VisualizerPlacement::NowPlayingCard, true, true),
            (VisualizerPlacement::NowPlayingCard, false, true),
            (VisualizerPlacement::BottomBand, false, true),
            (VisualizerPlacement::OverCover, true, true),
            (VisualizerPlacement::OverCover, false, false),
        ] {
            let mut app = placed(spec, false, VisualizationMode::Bars);
            let v = &mut app.settings.visualizer;
            (v.bars.placement, v.lines.placement) = (placement, placement);
            if placement != VisualizerPlacement::NowPlayingCard {
                v.scope.placement = PictureVisualizerPlacement::OverCover;
                v.milkdrop.placement = PictureVisualizerPlacement::OverCover;
            }
            *app.visualizer_config.write() = app.settings.visualizer.clone();
            app.layout
                .layers
                .set(PanelKind::NowPlaying, PlayingLayer::Visualizer, layer);
            assert_eq!(
                app.pane_menu_settings(PanelKind::NowPlaying)
                    .contains(&S::VisualizerMode),
                steps,
                "{placement:?}, layer {layer}"
            );
            // The menu that turned it off can turn it on again.
            app.settings.visualization_mode = VisualizationMode::Off;
            assert_eq!(
                app.pane_menu_settings(PanelKind::NowPlaying)
                    .contains(&S::VisualizerMode),
                steps,
                "off, {placement:?}, layer {layer}"
            );
        }
    }

    /// A pick on the menu moves every mode, whichever is on, so stepping
    /// through them keeps the visualizer in one place. Also when the mode on
    /// is there already and the others are not.
    #[tokio::test(flavor = "multi_thread")]
    async fn a_pick_moves_every_mode() {
        use PictureVisualizerPlacement as Picture;
        use VisualizerPlacement as Place;
        let _guard = BarGuard::take();
        let (mut app, db) = crate::update::tests::library::test_app_with_shell().await;
        let pick = |app: &mut crate::Nokkvi, mode, setting, value| {
            app.settings.visualization_mode = mode;
            tokio::task::block_in_place(|| {
                let _ = app.handle_set_pane_setting(setting, value);
            });
            let v = &app.settings.visualizer;
            (
                (v.bars.placement, v.lines.placement),
                (v.scope.placement, v.milkdrop.placement),
            )
        };
        let (bars, scope) = (VisualizationMode::Bars, VisualizationMode::Scope);
        let (edge, picture) = (S::VisualizerPlacement, S::PictureVisualizerPlacement);
        let all = |place, pic| ((place, place), (pic, pic));

        let at = pick(
            &mut app,
            scope,
            picture,
            PaneSettingValue::Choice("Now Playing Card"),
        );
        assert_eq!(at, all(Place::NowPlayingCard, Picture::NowPlayingCard));
        let at = pick(
            &mut app,
            bars,
            edge,
            PaneSettingValue::Choice("Bottom Band"),
        );
        assert_eq!(at, all(Place::BottomBand, Picture::OverCover));
        let at = pick(
            &mut app,
            scope,
            picture,
            PaneSettingValue::Choice("Over Cover"),
        );
        assert_eq!(at, all(Place::OverCover, Picture::OverCover));

        // One mode placed alone in the Settings, then its own ticked choice.
        let _ = pick(
            &mut app,
            bars,
            edge,
            PaneSettingValue::Choice("Now Playing Card"),
        );
        app.settings.visualizer.scope.placement = Picture::OverCover;
        let at = pick(
            &mut app,
            bars,
            edge,
            PaneSettingValue::Choice("Now Playing Card"),
        );
        assert_eq!(at, all(Place::NowPlayingCard, Picture::NowPlayingCard));

        let _ = pick(
            &mut app,
            bars,
            S::CardVisualizerOverCover,
            PaneSettingValue::Toggle(false),
        );
        assert!(!app.settings.visualizer.card_over_cover);
        assert!(
            !app.visualizer_config.read().card_over_cover,
            "drawn at once"
        );
        let _ = std::fs::remove_file(db);
    }
}

// ============================================================================
// The mode keys under the pointer (Only Active)
// ============================================================================

/// The card's keys stand still while the pointer rests on it, whatever a
/// press, the keyboard or the menu turns on and off meanwhile.
mod held_keys {
    use nokkvi_data::types::player_settings::{CoverCardKeys, OverCoverStyle};

    use super::*;
    use crate::{app_message::Message, widgets::player_bar::PlayerBarMessage};

    const SPECS: [&str; 2] = [NOW_PLAYING_BESIDE, "row(62, main, now-playing-card)"];

    /// The card at `spec` with Consume, Crossfade and UI Sounds on.
    fn three_on(spec: &str) -> crate::Nokkvi {
        let mut app = super::card::card_app(View::Albums, spec, true);
        app.settings.player_bar_card_keys = CoverCardKeys::OnlyActive;
        app.modes.consume = true;
        app.settings.crossfade_enabled = true;
        app.settings.sound_effects_enabled = true;
        app.settings.autoplay_enabled = false;
        app.settings.visualization_mode =
            nokkvi_data::types::player_settings::VisualizationMode::Off;
        let _ = app.settle_pane_layout();
        assert!(app.card_site().is_some(), "{spec}");
        app
    }

    fn hover(app: &mut crate::Nokkvi, over: bool) {
        let _ = app.update(Message::PlayerBar(PlayerBarMessage::CardHovered(over)));
    }

    /// The card's keys: the ones that stood, then the ones that came, each
    /// as its tooltip's first line.
    fn keys(app: &crate::Nokkvi) -> [Vec<&'static str>; 2] {
        let keys = app.standing_card_keys(&app.player_bar_data(None));
        [keys.standing, keys.arrived].map(|keys| {
            keys.iter()
                .filter_map(|key| key.tip.lines().next())
                .collect()
        })
    }

    /// A key switched off stays in its seat, unlit, so a second press there
    /// is on the same mode; the gap closes once the pointer leaves.
    #[test]
    fn a_key_switched_off_stays_until_the_pointer_leaves() {
        let _guard = BarGuard::take();
        for spec in SPECS {
            let mut app = three_on(spec);
            hover(&mut app, true);
            app.settings.crossfade_enabled = false;
            let _ = app.settle_pane_layout();
            let held = ["Consume: On", "Crossfade: Off", "UI Sounds: On"];
            assert_eq!(keys(&app), [held.to_vec(), vec![]], "{spec}");
            app.settings.crossfade_enabled = true;
            let _ = app.settle_pane_layout();
            assert_eq!(keys(&app)[0][1], "Crossfade: On", "{spec}: the same seat");
            app.settings.crossfade_enabled = false;
            hover(&mut app, false);
            assert_eq!(
                keys(&app),
                [vec!["Consume: On", "UI Sounds: On"], vec![]],
                "{spec}: left"
            );
        }
    }

    /// A mode turned on elsewhere (the keyboard) takes the next free seat
    /// and moves no key under the pointer; it goes to its own place once the
    /// pointer leaves. Turned off again it keeps that seat too.
    #[test]
    fn a_key_that_comes_moves_none_until_the_pointer_leaves() {
        let _guard = BarGuard::take();
        for spec in SPECS {
            let mut app = three_on(spec);
            let stood = keys(&app)[0].clone();
            hover(&mut app, true);
            app.playback.eq_state.set_enabled(true);
            let _ = app.settle_pane_layout();
            app.settings.autoplay_enabled = true;
            let _ = app.settle_pane_layout();
            assert_eq!(
                keys(&app),
                [stood.clone(), vec!["Equalizer: On", "Autoplay: On"]],
                "{spec}: in the order they came"
            );
            app.playback.eq_state.set_enabled(false);
            let _ = app.settle_pane_layout();
            assert_eq!(keys(&app)[1], ["Equalizer: Off", "Autoplay: On"], "{spec}");
            hover(&mut app, false);
            assert_eq!(
                keys(&app),
                [
                    vec![
                        "Consume: On",
                        "Autoplay: On",
                        "Crossfade: On",
                        "UI Sounds: On"
                    ],
                    vec![]
                ],
                "{spec}: left"
            );
        }
    }

    /// Nothing is held away from the card, nor by the settings whose keys no
    /// mode moves.
    #[test]
    fn only_the_pointer_and_only_active_hold_a_key() {
        let _guard = BarGuard::take();
        let mut app = three_on(NOW_PLAYING_BESIDE);
        app.modes.consume = false;
        let _ = app.settle_pane_layout();
        assert_eq!(
            keys(&app)[0],
            ["Crossfade: On", "UI Sounds: On"],
            "no pointer"
        );
        hover(&mut app, true);
        for (setting, count) in [(CoverCardKeys::All, 8), (CoverCardKeys::None, 0)] {
            app.settings.player_bar_card_keys = setting;
            let _ = app.settle_pane_layout();
            assert_eq!(keys(&app)[0].len(), count);
            assert_eq!(app.card_hold.keys, None, "{setting:?}");
        }
        // Back on Only Active under the same pointer: what is on now.
        app.settings.crossfade_enabled = false;
        app.settings.player_bar_card_keys = CoverCardKeys::OnlyActive;
        let _ = app.settle_pane_layout();
        assert_eq!(keys(&app)[0], ["UI Sounds: On"]);
    }

    /// A card that goes away sends no leave, and a card of another size puts
    /// its keys elsewhere anyway: neither keeps an unlit key.
    #[test]
    fn a_card_that_goes_or_changes_size_lets_its_keys_go() {
        let _guard = BarGuard::take();
        let mut app = three_on(NOW_PLAYING_BESIDE);
        hover(&mut app, true);
        app.settings.crossfade_enabled = false;
        let _ = app.settle_pane_layout();
        assert_eq!(keys(&app)[0].len(), 3);
        app.settings.player_bar_over_cover_style = OverCoverStyle::Bar;
        let _ = app.settle_pane_layout();
        assert!(app.card_site().is_none());
        assert!(!app.card_hold.over && app.card_hold.keys.is_none());

        let mut app = three_on(NOW_PLAYING_BESIDE);
        hover(&mut app, true);
        app.settings.crossfade_enabled = false;
        let _ = app.settle_pane_layout();
        let _ = app.handle_window_resized(1500.0, 900.0);
        let _ = app.settle_pane_layout();
        assert_eq!(keys(&app)[0], ["Consume: On", "UI Sounds: On"], "resized");
        // The pointer is on it still, so the next one off stays.
        app.modes.consume = false;
        let _ = app.settle_pane_layout();
        assert_eq!(keys(&app)[0], ["Consume: Off", "UI Sounds: On"]);
    }
    /// Consume, Crossfade and UI Sounds on, the pointer on the card, and
    /// Crossfade switched off: held.
    fn one_off(spec: &str) -> crate::Nokkvi {
        let mut app = three_on(spec);
        hover(&mut app, true);
        app.settings.crossfade_enabled = false;
        let _ = app.settle_pane_layout();
        assert_eq!(keys(&app)[0].len(), 3, "{spec}");
        app
    }

    /// Closing to the tray drops the window's widgets with no leave.
    #[test]
    fn closing_the_window_lets_the_keys_go() {
        let _guard = BarGuard::take();
        for spec in SPECS {
            let mut app = one_off(spec);
            app.lifted_bar_window_closed();
            let _ = app.settle_pane_layout();
            assert!(!app.card_hold.over, "{spec}");
            assert_eq!(keys(&app)[0], ["Consume: On", "UI Sounds: On"], "{spec}");
        }
    }

    /// A card on a cover and one in a pane are two widgets: neither says the
    /// pointer left the other. The one in a pane stays through a new layout
    /// and says itself when it went from under the pointer; its keys are
    /// seated anew in its new room.
    #[test]
    fn a_card_that_goes_somewhere_else_lets_its_keys_go() {
        let _guard = BarGuard::take();
        for (from, to, stays) in [
            (SPECS[1], SPECS[0], false),
            (SPECS[1], "row(40, now-playing-card, main)", true),
        ] {
            let mut app = one_off(from);
            let _ = app.apply_pane_layout(
                &nokkvi_data::types::pane_layout::PaneLayout::parse(to).expect("a spec"),
            );
            let _ = app.settle_pane_layout();
            assert!(app.card_site().is_some(), "{to}");
            assert_eq!(app.card_hold.over, stays, "{to}");
            assert_eq!(keys(&app)[0], ["Consume: On", "UI Sounds: On"], "{to}");
        }
        // The layout unchanged: the window too small for its panes, where the
        // Queue fills it and Over the Cover floats the card.
        let mut app = one_off(SPECS[1]);
        app.current_view = View::Queue;
        app.sync_main_view();
        let _ = app.settle_pane_layout();
        assert!(app.card_hold.over && app.card_pane_rect().is_some());
        let _ = app.handle_window_resized(360.0, 500.0);
        let _ = app.settle_pane_layout();
        assert!(app.cover_card_place().is_some(), "floating");
        assert!(!app.card_hold.over);
    }

    /// A drag of the volume or the seek bar that strays off the card keeps
    /// the keys until its release: a column that closed under it moved the
    /// slider along under the hand.
    #[test]
    fn a_drag_that_leaves_the_card_holds_until_its_release() {
        use crate::app_message::CrossPaneDragMessage as Drag;
        let _guard = BarGuard::take();
        for spec in SPECS {
            let mut app = one_off(spec);
            let _ = app.update(Message::CrossPaneDrag(Drag::Pressed));
            hover(&mut app, false);
            assert_eq!(keys(&app)[0].len(), 3, "{spec}: dragging");
            let _ = app.update(Message::CrossPaneDrag(Drag::Released));
            assert_eq!(keys(&app)[0], ["Consume: On", "UI Sounds: On"], "{spec}");
            // A press that began elsewhere holds nothing.
            let _ = app.update(Message::CrossPaneDrag(Drag::Pressed));
            assert!(!app.card_hold.pressed, "{spec}");
        }
    }

    /// The pointer leaves the card for a menu of its own, which hangs from a
    /// button the keys would move: they hold until it closes. A mode the
    /// keyboard turns on meanwhile takes the next free seat; one picked in
    /// the menu closes it first, so its key goes straight to its own place.
    #[test]
    fn a_menu_of_the_cards_holds_the_keys_it_hangs_beside() {
        use crate::app_message::OpenMenu;
        let _guard = BarGuard::take();
        for spec in SPECS {
            let mut app = one_off(spec);
            app.open_menu = Some(OpenMenu::PlayerModes);
            hover(&mut app, false);
            app.settings.autoplay_enabled = true;
            let _ = app.settle_pane_layout();
            assert_eq!(keys(&app).map(|keys| keys.len()), [3, 1], "{spec}: open");
            app.open_menu = None;
            let _ = app.settle_pane_layout();
            assert_eq!(
                keys(&app)[0],
                ["Consume: On", "Autoplay: On", "UI Sounds: On"],
                "{spec}: closed"
            );
            // One opened with nothing held (from the keyboard) holds nothing.
            app.open_menu = Some(OpenMenu::PlayerModes);
            app.modes.consume = false;
            let _ = app.settle_pane_layout();
            assert_eq!(keys(&app)[0], ["Autoplay: On", "UI Sounds: On"], "{spec}");
        }
    }
    /// A press whose release goes to another window (a workspace switch by
    /// keyboard mid-press) ends as this one loses the focus.
    #[test]
    fn a_press_ends_with_the_windows_focus() {
        use crate::app_message::CrossPaneDragMessage as Drag;
        let _guard = BarGuard::take();
        for spec in SPECS {
            let mut app = one_off(spec);
            let _ = app.update(Message::CrossPaneDrag(Drag::Pressed));
            hover(&mut app, false);
            assert_eq!(keys(&app)[0].len(), 3, "{spec}: dragging");
            let _ = app.update(Message::WindowUnfocused);
            assert_eq!(keys(&app)[0], ["Consume: On", "UI Sounds: On"], "{spec}");
        }
    }

    /// The card on a cover is drawn over the panes and stays mounted through
    /// a layout change beside it: no second enter follows, so it holds on.
    #[test]
    fn a_layout_change_beside_a_card_on_a_cover_keeps_its_keys() {
        let _guard = BarGuard::take();
        let mut app = one_off(SPECS[0]);
        let _ = app.pane_layout_changed();
        let _ = app.settle_pane_layout();
        assert!(app.card_hold.over);
        assert_eq!(keys(&app)[0].len(), 3);
    }
}
