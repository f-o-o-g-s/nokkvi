//! The settings a pane's right-click menu lists (`update/pane_settings.rs`):
//! which rows each panel's menu shows, that a row writes through the Settings
//! row's own path, and Reset to Defaults.

use nokkvi_data::types::{
    pane_layout::{PaneView, PanelKind, PlayingLayer},
    player_settings::{
        ArtworkCover, CoverPaneFit, LyricsAlignment, LyricsBackdropBlur, LyricsOtherLines,
        LyricsWordHighlight, PlayerStyle, StripSeparator, VisualizationMode,
    },
};

use crate::{
    app_message::{LayoutMessage, Message},
    test_helpers::*,
    update::{
        layout::PlayingSurface,
        pane_settings::{PaneSetting, PaneSettingValue},
    },
    widgets::context_menu::{
        PanelMenuEntry, PanelMenuLead, PanelMenuMark, StripContextEntry, StripMenuRow,
    },
};

// ============================================================================
// Scaffolding
// ============================================================================

/// The theme flags the pane menus read, set for the length of a test and put
/// back after it.
struct ThemeGuard {
    _lock: crate::theme::ThemeModeGuard,
    cover_fit: CoverPaneFit,
    cover: ArtworkCover,
    extend_edges: bool,
    strip: StripLook,
}

/// The Metadata Strip's settings as the theme holds them.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct StripLook {
    title: bool,
    artist: bool,
    album: bool,
    format_info: bool,
    labels: bool,
    merged: bool,
    separator: StripSeparator,
}

impl StripLook {
    fn live() -> Self {
        Self {
            title: crate::theme::strip_show_title(),
            artist: crate::theme::strip_show_artist(),
            album: crate::theme::strip_show_album(),
            format_info: crate::theme::strip_show_format_info(),
            labels: crate::theme::strip_show_labels(),
            merged: crate::theme::strip_merged_mode(),
            separator: crate::theme::strip_separator(),
        }
    }

    fn apply(self) {
        crate::theme::set_strip_show_title(self.title);
        crate::theme::set_strip_show_artist(self.artist);
        crate::theme::set_strip_show_album(self.album);
        crate::theme::set_strip_show_format_info(self.format_info);
        crate::theme::set_strip_show_labels(self.labels);
        crate::theme::set_strip_merged_mode(self.merged);
        crate::theme::set_strip_separator(self.separator);
    }
}

impl ThemeGuard {
    fn take() -> Self {
        Self {
            _lock: crate::theme::THEME_MODE_LOCK.lock(),
            cover_fit: crate::theme::cover_pane_fit(),
            cover: crate::theme::artwork_cover(),
            extend_edges: crate::theme::cover_extend_edges(),
            strip: StripLook::live(),
        }
    }
}

impl Drop for ThemeGuard {
    fn drop(&mut self) {
        crate::theme::set_cover_pane_fit(self.cover_fit);
        crate::theme::set_artwork_cover(self.cover);
        crate::theme::set_cover_extend_edges(self.extend_edges);
        self.strip.apply();
    }
}

/// A panel menu as text, one line per row: `---` for a divider, `# Title`
/// for a group's title, `[x]` / `[ ]` for a check row.
pub(super) fn lines(entries: &[PanelMenuEntry<Message>]) -> Vec<String> {
    let mut lines = Vec::new();
    for entry in entries {
        match entry.lead {
            PanelMenuLead::None => {}
            PanelMenuLead::Divider => lines.push("---".to_string()),
            PanelMenuLead::Title(title) => {
                lines.push("---".to_string());
                lines.push(format!("# {title}"));
            }
            PanelMenuLead::Heading(title) | PanelMenuLead::MenuTitle(title) => {
                lines.push(format!("# {title}"));
            }
            PanelMenuLead::Headings(menu, group) => {
                lines.push(format!("# {menu}"));
                lines.push("---".to_string());
                lines.push(format!("# {group}"));
            }
        }
        lines.push(match entry.mark {
            PanelMenuMark::Icon => entry.label.to_string(),
            PanelMenuMark::Choice(true) => format!("[x] {}", entry.label),
            PanelMenuMark::Choice(false) => format!("[ ] {}", entry.label),
        });
    }
    lines
}

/// A setting's choices as check rows, `checked` ticked.
fn choices(labels: &[&str], checked: &str) -> Vec<String> {
    assert!(labels.contains(&checked), "{checked} is one of {labels:?}");
    labels
        .iter()
        .map(|label| {
            if *label == checked {
                format!("[x] {label}")
            } else {
                format!("[ ] {label}")
            }
        })
        .collect()
}

/// `parts` as one list of lines.
fn menu(parts: &[&[String]]) -> Vec<String> {
    parts.concat()
}

fn text(lines: &[&str]) -> Vec<String> {
    lines.iter().map(ToString::to_string).collect()
}

/// The Metadata Strip pane's menu rows under the song's actions (or, for a
/// station, the whole menu).
fn strip_pane_settings(app: &crate::Nokkvi, is_radio: bool) -> Vec<PanelMenuEntry<Message>> {
    crate::widgets::context_menu::strip_menu_rows(
        is_radio,
        Default::default(),
        app.pane_setting_menu(PanelKind::MetadataStrip),
    )
    .into_iter()
    .filter_map(|row| match row {
        StripMenuRow::Action(_) => None,
        StripMenuRow::Setting(entry) => Some(entry),
    })
    .collect()
}

/// An app with a real backend on a throwaway store, and the runtime it was
/// built on. A pane menu's write goes through `handle_settings_general`,
/// which locks the settings with `blocking_lock`: that panics inside a
/// `#[tokio::test]` body, so these tests run outside the runtime and only
/// enter it (the tasks the handlers spawn need its handle).
pub(super) fn app_with_backend() -> (crate::Nokkvi, tokio::runtime::Runtime, std::path::PathBuf) {
    let runtime = tokio::runtime::Runtime::new().expect("a runtime");
    let (mut app, path) = runtime.block_on(super::library::test_app_with_shell());
    // The start view was applied long before a menu could be clicked; a
    // settings load would otherwise switch views mid-test.
    app.start_view_applied = true;
    (app, runtime, path)
}

/// Bring `app` in step with its backend (the settings a launch would load:
/// whatever an earlier test of this process left in the test config), then
/// put every listed setting on its default.
fn start_from_the_defaults(app: &mut crate::Nokkvi) {
    let loaded = app
        .app_service
        .as_ref()
        .expect("a backend")
        .settings()
        .settings_manager()
        .blocking_lock()
        .get_player_settings();
    let _ = app.handle_player_settings_loaded(loaded);
    for panel in PANELS {
        reset(app, panel);
    }
}

/// Leave the test config as a fresh install has it, for the tests after
/// this one: every listed setting reset, and Merged Mode, whose reset value
/// is not its shipped one, back on the shipped one.
fn leave_the_shipped_settings(app: &mut crate::Nokkvi) {
    for panel in PANELS {
        reset(app, panel);
    }
    let shipped = nokkvi_data::types::settings::PersistedPlayerSettings::default();
    set(
        app,
        PaneSetting::StripMergedMode,
        PaneSettingValue::Toggle(shipped.strip_merged_mode),
    );
}

fn set(app: &mut crate::Nokkvi, setting: PaneSetting, value: PaneSettingValue) {
    let _ = app.update(Message::Layout(LayoutMessage::SetPaneSetting(
        setting, value,
    )));
}

fn reset(app: &mut crate::Nokkvi, panel: PanelKind) {
    let _ = app.update(Message::Layout(LayoutMessage::ResetPaneSettings(panel)));
}

/// Every panel a layout can hold, one of each kind of leaf.
const PANELS: [PanelKind; 10] = [
    PanelKind::Main,
    PanelKind::View(PaneView::Queue),
    PanelKind::Artwork,
    PanelKind::NowPlaying,
    PanelKind::Visualizer,
    PanelKind::Lyrics,
    PanelKind::TrackInfo,
    PanelKind::MetadataStrip,
    PanelKind::PlayerBar,
    PanelKind::Empty,
];

const RESET: &str = "Reset to Defaults";

// ============================================================================
// What each pane's menu lists
// ============================================================================

#[test]
fn the_lyrics_pane_lists_its_four_settings_with_the_live_choice_checked() {
    let _theme = ThemeGuard::take();
    let mut app = test_app();
    app.settings.lyrics_alignment = LyricsAlignment::Right;
    app.settings.lyrics_word_highlight = LyricsWordHighlight::Word;
    app.settings.lyrics_other_lines = LyricsOtherLines::Faint;
    app.settings.lyrics_backdrop_blur = LyricsBackdropBlur::Heavy;

    let shown = lines(&app.playing_panel_menu(PlayingSurface::Lyrics, false));

    assert_eq!(
        shown,
        menu(&[
            &text(&["Enter Theater Mode", "---", "# Alignment"]),
            &choices(LyricsAlignment::LABELS, "Right"),
            &text(&["---", "# Word Highlight"]),
            &choices(LyricsWordHighlight::LABELS, "Word"),
            &text(&["---", "# Other Lines"]),
            &choices(LyricsOtherLines::LABELS, "Faint"),
            &text(&["---", "# Cover Blur"]),
            &choices(LyricsBackdropBlur::LABELS, "Heavy"),
            &text(&["---", RESET]),
        ])
    );
}

#[test]
fn the_visualizer_pane_lists_the_modes_beside_the_preset_rows() {
    let _theme = ThemeGuard::take();
    let mut app = test_app();
    app.settings.visualization_mode = VisualizationMode::Scope;

    let shown = lines(&app.playing_panel_menu(PlayingSurface::Visualizer, true));
    assert_eq!(
        shown,
        menu(&[
            &text(&["Enter Theater Mode", "---", "# Mode"]),
            &choices(VisualizationMode::LABELS, "Scope"),
            &text(&["---", RESET]),
        ])
    );

    // In MilkDrop mode the preset rows follow, as they did.
    app.settings.visualization_mode = VisualizationMode::Milkdrop;
    let shown = lines(&app.playing_panel_menu(PlayingSurface::Visualizer, true));
    assert_eq!(
        shown,
        menu(&[
            &text(&["Enter Theater Mode", "---", "# Mode"]),
            &choices(VisualizationMode::LABELS, "MilkDrop"),
            &text(&[
                "---",
                RESET,
                "---",
                "Next Preset",
                "Previous Preset",
                "Choose Preset…",
                "Lock Preset",
                "Favorite Preset",
                "Never Show This Preset",
            ]),
        ])
    );
}

#[test]
fn the_cover_panes_keep_their_fit_rows_and_gain_the_reset() {
    let _theme = ThemeGuard::take();
    crate::theme::set_cover_pane_fit(CoverPaneFit::Crop);
    crate::theme::set_artwork_cover(ArtworkCover::Show);
    let app = test_app();

    let fit = text(&[
        "Enter Theater Mode",
        "---",
        "# Cover Fit",
        "[ ] Native Shape",
        "[x] Crop to Fill",
        "[ ] Stretch to Fill",
        "---",
        RESET,
    ]);
    assert_eq!(
        lines(&app.playing_panel_menu(PlayingSurface::NowPlaying, false)),
        fit
    );
    // Browsing Art on the playing song says so over the same rows.
    assert_eq!(
        lines(&app.playing_panel_menu(PlayingSurface::Artwork, false)),
        menu(&[&text(&["# Playing song"]), &fit])
    );

    // A Now Playing pane with its cover hidden lists no setting, so it has
    // nothing to reset either.
    crate::theme::set_artwork_cover(ArtworkCover::HideEverywhere);
    assert_eq!(
        lines(&app.playing_panel_menu(PlayingSurface::NowPlaying, false)),
        ["Enter Theater Mode"]
    );
}

/// An app on the Home screen showing the pane layout `spec`.
fn app_showing(spec: &str) -> crate::Nokkvi {
    let mut app = test_app();
    // These menus are the panes' own rows: the Bar style's 560 px floor keeps
    // the door-in Player Bar row off the narrow panes they lay out (the
    // Card style's, which takes a 260 px cover, is `bar_over_cover.rs`').
    app.settings.player_bar_over_cover_style =
        nokkvi_data::types::player_settings::OverCoverStyle::Bar;
    app.screen = crate::Screen::Home;
    app.current_view = crate::View::Albums;
    app.sync_main_view();
    let _ = app.apply_pane_layout(
        &nokkvi_data::types::pane_layout::PaneLayout::parse(spec).expect("a layout spec"),
    );
    app
}

/// Now Playing's menu with Cover Crop to Fill, the lyrics on and the Scope
/// visualizer, in `spec`.
fn now_playing_menu_in(spec: &str) -> Vec<String> {
    use nokkvi_data::types::player_settings::LyricsMode;
    let mut app = app_showing(spec);
    app.settings.lyrics_mode = LyricsMode::On;
    app.settings.visualization_mode = VisualizationMode::Scope;
    lines(&app.playing_panel_menu(PlayingSurface::NowPlaying, true))
}

const NOW_PLAYING_FIT: &[&str] = &[
    "Enter Theater Mode",
    "---",
    "# Cover Fit",
    "[ ] Native Shape",
    "[x] Crop to Fill",
    "[ ] Stretch to Fill",
];

/// The Over the Cover rows of a pane drawing both layers.
fn over_the_cover(lyrics: Option<bool>, visualizer: Option<bool>) -> Vec<String> {
    let mut rows = text(&["---", "# Over the Cover"]);
    for (label, on) in [("Lyrics", lyrics), ("Visualizer", visualizer)] {
        match on {
            Some(true) => rows.push(format!("[x] {label}")),
            Some(false) => rows.push(format!("[ ] {label}")),
            None => {}
        }
    }
    rows
}

/// [`over_the_cover`] on a Now Playing pane the player bar would sit on
/// with Over the Cover on (off by default): its row follows the layers.
fn np_over_the_cover(lyrics: Option<bool>, visualizer: Option<bool>) -> Vec<String> {
    let mut rows = over_the_cover(lyrics, visualizer);
    rows.push("[ ] Player".to_string());
    rows
}

/// The visualizer's modes on a cover pane's menu, `checked` ticked.
fn visualizer_modes(checked: &str) -> Vec<String> {
    menu(&[
        &text(&["---", "# Visualizer Mode"]),
        &choices(VisualizationMode::LABELS, checked),
    ])
}

/// Now Playing draws the lyrics and the visualizer wherever no Lyrics or
/// Visualizer pane does, so its menu lists those layers under Over the
/// Cover, the pane's own rows, then the visualizer's modes while it draws
/// it. A layer a pane of its own draws is that pane's: no row here.
#[test]
fn now_playing_lists_the_layers_it_would_draw() {
    let _theme = ThemeGuard::take();
    crate::theme::set_cover_pane_fit(CoverPaneFit::Crop);
    crate::theme::set_artwork_cover(ArtworkCover::Show);

    let reset = text(&["---", RESET]);
    let fit = text(NOW_PLAYING_FIT);
    let modes = visualizer_modes("Scope");

    // Drawing both layers.
    assert_eq!(
        now_playing_menu_in("row(50, main, now-playing)"),
        menu(&[
            &fit,
            &np_over_the_cover(Some(true), Some(true)),
            &modes,
            &reset
        ])
    );
    // A Lyrics pane has the lyrics.
    assert_eq!(
        now_playing_menu_in("row(50, main, col(50, now-playing, lyrics))"),
        menu(&[&fit, &np_over_the_cover(None, Some(true)), &modes, &reset])
    );
    // A Visualizer pane has the visualizer.
    assert_eq!(
        now_playing_menu_in("row(50, main, col(50, now-playing, visualizer))"),
        menu(&[&fit, &np_over_the_cover(Some(true), None), &reset])
    );
    // Both have panes of their own: the cover's fit, and the player bar
    // it would host.
    assert_eq!(
        now_playing_menu_in("row(50, main, col(30, now-playing, col(50, lyrics, visualizer)))"),
        menu(&[&fit, &np_over_the_cover(None, None), &reset])
    );
    // Left off, a layer's row stays, unticked; the modes go with the
    // visualizer.
    assert_eq!(
        now_playing_menu_in("row(50, main, now-playing:lyrics)"),
        menu(&[&fit, &np_over_the_cover(Some(true), Some(false)), &reset])
    );
    assert_eq!(
        now_playing_menu_in("row(50, main, now-playing:visualizer)"),
        menu(&[
            &fit,
            &np_over_the_cover(Some(false), Some(true)),
            &modes,
            &reset
        ])
    );
}

/// With the cover hidden there is no fit to list, and the layers still are.
#[test]
fn now_playing_lists_its_layers_with_the_cover_hidden() {
    let _theme = ThemeGuard::take();
    crate::theme::set_artwork_cover(ArtworkCover::HideEverywhere);
    assert_eq!(
        now_playing_menu_in("row(50, main, now-playing)"),
        menu(&[
            &text(&["Enter Theater Mode"]),
            &np_over_the_cover(Some(true), Some(true)),
            &visualizer_modes("Scope"),
            &text(&["---", RESET]),
        ])
    );
}

/// A Now Playing pane that draws neither layer (a Lyrics and a Visualizer
/// pane have them) is the cover alone, which the Cover pane was: it shows
/// the cover under Cover Art's Hide Everywhere, as Cover always did, and
/// lists Cover Fit. A layout saved with `cover` in the Stage preset reads
/// that way. Hosting either layer, the pane hides the cover as before.
#[test]
fn now_playing_as_the_cover_alone_ignores_the_cover_hide() {
    use nokkvi_data::types::player_settings::LyricsMode;

    use crate::widgets::base_slot_list_layout::PanelShape;
    let _theme = ThemeGuard::take();
    crate::theme::set_cover_pane_fit(CoverPaneFit::Crop);
    crate::theme::set_artwork_cover(ArtworkCover::HideEverywhere);

    // The Stage preset as saved before Cover folded into Now Playing.
    let mut app =
        app_showing("col(72, row(22, col(42, cover, queue), row(64, main, lyrics)), visualizer)");
    app.settings.lyrics_mode = LyricsMode::On;
    assert!(!app.playing_cover_hidden(PlayingSurface::NowPlaying));
    assert_eq!(
        app.playing_panel_shape(PlayingSurface::NowPlaying),
        PanelShape::CoverPane(CoverPaneFit::Crop)
    );
    assert_eq!(
        lines(&app.playing_panel_menu(PlayingSurface::NowPlaying, false)),
        menu(&[&text(NOW_PLAYING_FIT), &text(&["---", RESET])])
    );
    // The Lyrics and Visualizer panes never show the cover.
    assert!(app.playing_cover_hidden(PlayingSurface::Lyrics));
    assert!(app.playing_cover_hidden(PlayingSurface::Visualizer));

    // Hosting one layer or both, the hide holds and no fit is listed.
    for spec in [
        "row(50, main, now-playing)",
        "row(50, main, col(50, now-playing, lyrics))",
        "row(50, main, col(50, now-playing, visualizer))",
    ] {
        let app = app_showing(spec);
        assert!(
            app.playing_cover_hidden(PlayingSurface::NowPlaying),
            "{spec}"
        );
        assert_eq!(
            app.playing_panel_shape(PlayingSurface::NowPlaying),
            PanelShape::Fill,
            "{spec}"
        );
        assert!(
            !app.pane_menu_settings(PanelKind::NowPlaying)
                .contains(&PaneSetting::CoverFit),
            "{spec}"
        );
    }

    // A pane that leaves both layers off itself is the cover alone too,
    // with no other pane taking them: no empty backdrop. Its menu still
    // lists the layers, to take them back.
    let app = app_showing("row(50, main, now-playing:cover)");
    assert!(!app.playing_cover_hidden(PlayingSurface::NowPlaying));
    assert_eq!(
        lines(&app.playing_panel_menu(PlayingSurface::NowPlaying, false)),
        menu(&[
            &text(NOW_PLAYING_FIT),
            &np_over_the_cover(Some(false), Some(false)),
            &text(&["---", RESET])
        ])
    );
    // Leaving one off, it still draws the other and hides the cover.
    let app = app_showing("row(50, main, now-playing:visualizer)");
    assert!(app.playing_cover_hidden(PlayingSurface::NowPlaying));
}

/// The Over the Cover rows are the pane's own: a row leaves its layer off
/// this pane alone, in the layout (and so in the saved spec), and touches
/// neither the lyrics mode nor the visualizer mode, so Theater Mode and
/// every other surface keep both. A station lists the lyrics row too: it
/// is where the pane's lyrics go, not this song's.
#[test]
fn the_over_the_cover_rows_are_the_panes_own() {
    use nokkvi_data::types::player_settings::LyricsMode;

    use crate::update::layout::{LyricsHost, OverCoverHost};
    let _theme = ThemeGuard::take();
    crate::theme::set_artwork_cover(ArtworkCover::Show);
    let mut app = app_showing("row(50, main, now-playing)");
    app.settings.lyrics_mode = LyricsMode::On;
    app.settings.visualization_mode = VisualizationMode::Scope;
    let row = |app: &crate::Nokkvi, label: &str| {
        app.pane_setting_menu(PanelKind::NowPlaying)
            .into_iter()
            .flatten()
            .find(|entry| entry.label == label)
            .map(|entry| (entry.mark, entry.message))
    };

    let Some((mark, message)) = row(&app, "Lyrics") else {
        panic!("Now Playing lists its lyrics row");
    };
    assert_eq!(mark, PanelMenuMark::Choice(true));
    assert!(matches!(
        message,
        Message::Layout(LayoutMessage::SetPaneSetting(
            PaneSetting::PaneLayer(PanelKind::NowPlaying, PlayingLayer::Lyrics),
            PaneSettingValue::Toggle(false)
        ))
    ));
    assert!(app.lyrics_surface_visible());

    // Off: the pane leaves the lyrics, and nothing else changes.
    set(
        &mut app,
        PaneSetting::PaneLayer(PanelKind::NowPlaying, PlayingLayer::Lyrics),
        PaneSettingValue::Toggle(false),
    );
    assert!(
        !app.layout
            .layers
            .shows(PanelKind::NowPlaying, PlayingLayer::Lyrics)
    );
    assert_eq!(app.settings.lyrics_mode, LyricsMode::On);
    assert!(app.lyrics_yields(LyricsHost::NowPlaying));
    assert!(app.playing_lyrics(PlayingSurface::NowPlaying).is_none());
    assert!(!app.lyrics_surface_visible(), "no surface asks for lyrics");
    assert_eq!(
        app.settings.pane_layout,
        "row(50, main, now-playing:visualizer)"
    );
    assert_eq!(
        row(&app, "Lyrics").map(|(mark, _)| mark),
        Some(PanelMenuMark::Choice(false))
    );
    // Asking for what already is changes nothing.
    set(
        &mut app,
        PaneSetting::PaneLayer(PanelKind::NowPlaying, PlayingLayer::Lyrics),
        PaneSettingValue::Toggle(false),
    );
    assert_eq!(
        app.settings.pane_layout,
        "row(50, main, now-playing:visualizer)"
    );

    // The visualizer too: the cover alone, the mode untouched and its
    // modes no longer listed here.
    set(
        &mut app,
        PaneSetting::PaneLayer(PanelKind::NowPlaying, PlayingLayer::Visualizer),
        PaneSettingValue::Toggle(false),
    );
    assert_eq!(app.settings.visualization_mode, VisualizationMode::Scope);
    assert!(app.over_cover_yields(OverCoverHost::NowPlaying));
    assert!(!app.panel_steps_visualizer(PanelKind::NowPlaying));
    assert_eq!(app.settings.pane_layout, "row(50, main, now-playing:cover)");
    assert!(
        !app.pane_menu_settings(PanelKind::NowPlaying)
            .contains(&PaneSetting::VisualizerMode)
    );

    // Theater Mode keeps both.
    app.theater.active = true;
    assert!(!app.lyrics_yields(LyricsHost::NowPlaying));
    assert!(app.lyrics_surface_visible());
    app.theater.active = false;

    // A station: the lyrics row is still the pane's to set.
    seed_radio_playback(&mut app);
    assert!(row(&app, "Lyrics").is_some());

    // Back on, from the row.
    set(
        &mut app,
        PaneSetting::PaneLayer(PanelKind::NowPlaying, PlayingLayer::Lyrics),
        PaneSettingValue::Toggle(true),
    );
    assert_eq!(
        app.settings.pane_layout,
        "row(50, main, now-playing:lyrics)"
    );
}

/// Now Playing's Reset to Defaults puts back what its menu lists: both
/// layers on the pane, and the visualizer's mode to the fresh-install
/// mode, as the Visualizer pane's reset does. The lyrics mode is the
/// player bar's, which no menu lists.
#[test]
fn now_playings_reset_gives_the_pane_its_layers_back() {
    use nokkvi_data::types::player_settings::LyricsMode;
    let _theme = ThemeGuard::take();
    crate::theme::set_artwork_cover(ArtworkCover::Show);
    let mut app = app_showing("row(50, main, now-playing)");
    let layer = |layer| PaneSetting::PaneLayer(PanelKind::NowPlaying, layer);
    assert_eq!(
        app.pane_menu_settings(PanelKind::NowPlaying),
        [
            PaneSetting::CoverFit,
            PaneSetting::CoverExtendEdges,
            layer(PlayingLayer::Lyrics),
            layer(PlayingLayer::Visualizer),
            PaneSetting::BarOverCover,
            PaneSetting::VisualizerMode
        ]
    );
    assert_eq!(
        crate::Nokkvi::pane_setting_default(layer(PlayingLayer::Lyrics)),
        Some(PaneSettingValue::Toggle(true))
    );

    app.settings.lyrics_mode = LyricsMode::Off;
    app.settings.visualization_mode = VisualizationMode::Scope;
    set(
        &mut app,
        layer(PlayingLayer::Lyrics),
        PaneSettingValue::Toggle(false),
    );
    reset(&mut app, PanelKind::NowPlaying);
    assert_eq!(app.settings.lyrics_mode, LyricsMode::Off);
    assert!(app.layout.layers.is_default());
    assert_eq!(app.settings.pane_layout, "row(50, main, now-playing)");
    assert_eq!(
        app.pane_setting_now(PaneSetting::VisualizerMode),
        crate::Nokkvi::pane_setting_default(PaneSetting::VisualizerMode)
            .expect("the visualizer mode has a default")
    );

    // With the visualizer left off the pane lists no modes, so its reset
    // gives the layer back and leaves the mode alone.
    app.settings.visualization_mode = VisualizationMode::Scope;
    set(
        &mut app,
        layer(PlayingLayer::Visualizer),
        PaneSettingValue::Toggle(false),
    );
    reset(&mut app, PanelKind::NowPlaying);
    assert!(app.layout.layers.is_default());
    assert_eq!(app.settings.visualization_mode, VisualizationMode::Scope);

    // Beside a Visualizer pane the mode is that pane's to reset.
    let mut app = app_showing("row(50, main, col(50, now-playing, visualizer))");
    app.settings.visualization_mode = VisualizationMode::Scope;
    reset(&mut app, PanelKind::NowPlaying);
    assert_eq!(app.settings.visualization_mode, VisualizationMode::Scope);

    // A layer the pane lists no row for (a Lyrics pane holds the lyrics)
    // comes back too: it would stay off once that pane closes.
    let mut app = app_showing("row(50, main, col(50, now-playing:cover, lyrics))");
    assert!(
        !app.pane_menu_settings(PanelKind::NowPlaying)
            .contains(&layer(PlayingLayer::Lyrics))
    );
    reset(&mut app, PanelKind::NowPlaying);
    assert!(app.layout.layers.is_default());
    assert_eq!(
        app.settings.pane_layout,
        "row(50, main, col(50, now-playing, lyrics))"
    );
}

/// The Over the Cover rows alone have a default, so a menu listing only
/// them (the cover hidden, the visualizer in a pane of its own) still ends
/// with Reset to Defaults. The panes are narrower than the lifted bar, so
/// no Player Bar row (a default of its own) is listed beside the layer's.
#[test]
fn now_playing_lists_the_reset_with_only_its_lyrics_row() {
    let _theme = ThemeGuard::take();
    crate::theme::set_artwork_cover(ArtworkCover::HideEverywhere);
    let mut app = app_showing("row(80, main, col(50, now-playing, visualizer))");
    let _ = app.handle_window_resized(1920.0, 1080.0);
    let _ = app.settle_pane_layout();
    assert_eq!(app.bar_would_host(), None);
    assert_eq!(
        app.pane_menu_settings(PanelKind::NowPlaying),
        [PaneSetting::PaneLayer(
            PanelKind::NowPlaying,
            PlayingLayer::Lyrics
        )]
    );
    assert_eq!(
        lines(&app.playing_panel_menu(PlayingSurface::NowPlaying, false)),
        menu(&[
            &text(&["Enter Theater Mode"]),
            &text(&["---", "# Over the Cover", "[x] Lyrics"]),
            &text(&["---", RESET]),
        ])
    );
}

// ============================================================================
// Browsing Art: a title naming what it follows, and the layers it hosts
// ============================================================================

/// Browsing Art beside the main view.
const BROWSING_ART: &str = "row(40, browsing-art, main)";

/// Browsing Art's menu as it is right now: following a view, the view's own
/// rows and the pane's settings; showing the playing song, the playing
/// panel's menu.
fn browsing_art_menu(app: &crate::Nokkvi) -> Vec<String> {
    use crate::state::ArtSubject;
    match app.artwork_pane_subject() {
        Some(ArtSubject::View(view)) => {
            let parts = app
                .artwork_view_parts(view, app.cover_pane_shape())
                .expect("a library view has a panel");
            lines(&app.artwork_pane_view_menu(view, parts.menu))
        }
        Some(ArtSubject::Playing) => lines(&app.playing_panel_menu(PlayingSurface::Artwork, true)),
        None => panic!("Browsing Art is on screen"),
    }
}

/// The menu's first group is titled with what the pane follows right now:
/// the subject of the view's panel, or the playing song under the Queue
/// (the moment it quietly switches).
#[test]
fn browsing_arts_menu_names_what_it_follows() {
    let _theme = ThemeGuard::take();
    crate::theme::set_cover_pane_fit(CoverPaneFit::Crop);
    crate::theme::set_artwork_cover(ArtworkCover::Show);
    let mut app = app_showing(BROWSING_ART);
    seed_albums(&mut app, albums_indexed(5));
    seed_artists(&mut app, artists_indexed(5));
    seed_songs(&mut app, songs_indexed(5));

    let fit = text(&[
        "[ ] Native Shape",
        "[x] Crop to Fill",
        "[ ] Stretch to Fill",
    ]);
    let settings = menu(&[&text(&["# Cover Fit"]), &fit, &text(&["---", RESET])]);

    // A view with rows of its own: its title over them.
    for (view, title) in [(crate::View::Albums, "Album"), (crate::View::Songs, "Song")] {
        let _ = app.handle_switch_view(view);
        assert_eq!(
            browsing_art_menu(&app),
            menu(&[
                &text(&[&format!("# {title}"), "Refresh Artwork", "---"]),
                &settings
            ]),
            "{view:?}"
        );
    }
    // A view with none: its title over the pane's first group of settings.
    for (view, title) in [
        (crate::View::Artists, "Artist"),
        (crate::View::Genres, "Genre"),
        (crate::View::Harbour, "Harbour"),
    ] {
        let _ = app.handle_switch_view(view);
        assert_eq!(
            browsing_art_menu(&app),
            menu(&[&text(&[&format!("# {title}"), "---"]), &settings]),
            "{view:?}"
        );
    }
    for (view, title) in [
        (crate::View::Playlists, "Playlist"),
        (crate::View::Radios, "Station"),
    ] {
        let _ = app.handle_switch_view(view);
        assert_eq!(
            browsing_art_menu(&app).first().map(String::as_str),
            Some(format!("# {title}").as_str()),
            "{view:?}"
        );
    }

    // Under the Queue it is the playing song, with nothing playing too.
    let _ = app.handle_switch_view(crate::View::Queue);
    assert_eq!(
        browsing_art_menu(&app)[..2],
        text(&["# Playing song", "Enter Theater Mode"])
    );
    // A station: what plays is a station.
    seed_radio_playback(&mut app);
    assert_eq!(
        browsing_art_menu(&app)[..2],
        text(&["# Playing station", "Enter Theater Mode"])
    );
}

/// Under the Queue, Browsing Art draws the lyrics and the visualizer
/// wherever no other pane does, exactly as Now Playing would: its menu then
/// lists them as Now Playing's does, and its reset puts the mode back.
#[test]
fn browsing_art_lists_the_layers_it_hosts_under_the_queue() {
    use nokkvi_data::types::player_settings::LyricsMode;
    let _theme = ThemeGuard::take();
    crate::theme::set_cover_pane_fit(CoverPaneFit::Crop);
    crate::theme::set_artwork_cover(ArtworkCover::Show);
    let menu_in = |spec: &str| {
        let mut app = app_showing(spec);
        let _ = app.handle_switch_view(crate::View::Queue);
        app.settings.lyrics_mode = LyricsMode::On;
        app.settings.visualization_mode = VisualizationMode::Scope;
        browsing_art_menu(&app)
    };
    let mut fit = text(NOW_PLAYING_FIT);
    fit.insert(0, "# Playing song".to_string());
    let both = over_the_cover(Some(true), Some(true));
    let visualizer = visualizer_modes("Scope");
    let reset_row = text(&["---", RESET]);

    assert_eq!(
        menu_in(BROWSING_ART),
        menu(&[&fit, &both, &visualizer, &reset_row])
    );
    assert_eq!(
        menu_in("row(40, browsing-art, col(50, main, lyrics))"),
        menu(&[
            &fit,
            &over_the_cover(None, Some(true)),
            &visualizer,
            &reset_row
        ])
    );
    // Now Playing comes first in every host's order.
    assert_eq!(
        menu_in("row(40, browsing-art, col(50, main, now-playing))"),
        menu(&[&fit, &reset_row])
    );
    // A Now Playing that leaves the layers off hands them on.
    assert_eq!(
        menu_in("row(40, browsing-art, col(50, main, now-playing:cover))"),
        menu(&[&fit, &both, &visualizer, &reset_row])
    );
    assert_eq!(
        menu_in("row(40, browsing-art, col(50, main, now-playing:lyrics))"),
        menu(&[
            &fit,
            &over_the_cover(None, Some(true)),
            &visualizer,
            &reset_row
        ])
    );

    // Under a library view it hosts neither.
    let app = app_showing(BROWSING_ART);
    assert_eq!(
        app.pane_menu_settings(PanelKind::Artwork),
        [PaneSetting::CoverFit]
    );

    // The reset puts the mode back and leaves the lyrics alone.
    let mut app = app_showing(BROWSING_ART);
    let _ = app.handle_switch_view(crate::View::Queue);
    assert_eq!(
        app.pane_menu_settings(PanelKind::Artwork),
        [
            PaneSetting::CoverFit,
            PaneSetting::PaneLayer(PanelKind::Artwork, PlayingLayer::Lyrics),
            PaneSetting::PaneLayer(PanelKind::Artwork, PlayingLayer::Visualizer),
            PaneSetting::VisualizerMode
        ]
    );
    app.settings.lyrics_mode = LyricsMode::Off;
    app.settings.visualization_mode = VisualizationMode::Scope;
    reset(&mut app, PanelKind::Artwork);
    assert_eq!(app.settings.lyrics_mode, LyricsMode::Off);
    assert_eq!(
        app.pane_setting_now(PaneSetting::VisualizerMode),
        crate::Nokkvi::pane_setting_default(PaneSetting::VisualizerMode)
            .expect("the visualizer mode has a default")
    );
}

/// Following Radios, Browsing Art draws the station's panel and the
/// visualizer over it (`OverCoverHost::Radios`, wherever no other pane has
/// the visualizer): its menu lists the Visualizer modes, as on every pane
/// that draws that layer, and its reset puts the mode back. It draws no
/// lyrics there (the pane is not on the playing song), so no Lyrics row.
/// Leaving the visualizer off the pane leaves the station's panel bare.
#[test]
fn browsing_art_following_radios_lists_the_visualizer_it_draws() {
    let _theme = ThemeGuard::take();
    crate::theme::set_cover_pane_fit(CoverPaneFit::Crop);
    crate::theme::set_artwork_cover(ArtworkCover::Show);
    let mut app = app_showing(BROWSING_ART);
    let _ = app.handle_switch_view(crate::View::Radios);
    app.settings.visualization_mode = VisualizationMode::Scope;
    let own = PaneSetting::PaneLayer(PanelKind::Artwork, PlayingLayer::Visualizer);
    assert_eq!(
        app.pane_menu_settings(PanelKind::Artwork),
        [PaneSetting::CoverFit, own, PaneSetting::VisualizerMode]
    );
    let menu_lines = browsing_art_menu(&app);
    let visualizer = menu(&[
        &over_the_cover(None, Some(true)),
        &visualizer_modes("Scope"),
        &text(&["---", RESET]),
    ]);
    assert_eq!(
        menu_lines[menu_lines.len() - visualizer.len()..],
        visualizer[..]
    );
    // Playing a station changes nothing: no lyrics row.
    seed_radio_playback(&mut app);
    assert_eq!(
        app.pane_menu_settings(PanelKind::Artwork),
        [PaneSetting::CoverFit, own, PaneSetting::VisualizerMode]
    );
    // Off: no surface draws it, and the mode is nobody's to list here.
    set(&mut app, own, PaneSettingValue::Toggle(false));
    assert!(!app.panel_steps_visualizer(PanelKind::Artwork));
    assert!(app.over_cover_yields(crate::update::layout::OverCoverHost::Radios));
    assert_eq!(
        app.pane_menu_settings(PanelKind::Artwork),
        [PaneSetting::CoverFit, own]
    );
    set(&mut app, own, PaneSettingValue::Toggle(true));
    reset(&mut app, PanelKind::Artwork);
    assert_eq!(
        app.pane_setting_now(PaneSetting::VisualizerMode),
        crate::Nokkvi::pane_setting_default(PaneSetting::VisualizerMode)
            .expect("the visualizer mode has a default")
    );

    // A Visualizer pane has the visualizer: the mode is its to list.
    let mut app = app_showing("row(40, browsing-art, col(50, main, visualizer))");
    let _ = app.handle_switch_view(crate::View::Radios);
    assert_eq!(
        app.pane_menu_settings(PanelKind::Artwork),
        [PaneSetting::CoverFit]
    );
    // Following another view the station's panel is drawn nowhere.
    let mut app = app_showing(BROWSING_ART);
    let _ = app.handle_switch_view(crate::View::Albums);
    assert_eq!(
        app.pane_menu_settings(PanelKind::Artwork),
        [PaneSetting::CoverFit]
    );
}

#[test]
fn theaters_menu_lists_its_cover_fit_and_no_pane_settings() {
    let _theme = ThemeGuard::take();
    crate::theme::set_artwork_cover(ArtworkCover::Show);
    let theater_fit = crate::theme::theater_cover_fit();
    crate::theme::set_theater_cover_fit(nokkvi_data::types::player_settings::CoverPaneFit::Native);
    crate::theme::set_cover_extend_edges(true);
    let mut app = test_app();
    // Non-default values everywhere: none of them may add a row.
    app.settings.lyrics_alignment = LyricsAlignment::Left;
    app.settings.visualization_mode = VisualizationMode::Scope;
    // At Native Shape, Extend Cover Edges after the fit.
    let fit = [
        "---",
        "# Cover Fit",
        "[x] Native Shape",
        "[ ] Crop to Fill",
        "[ ] Stretch to Fill",
        "---",
        "[x] Extend Cover Edges",
    ];

    let plain = lines(&app.playing_panel_menu(PlayingSurface::Theater, true));

    app.settings.visualization_mode = VisualizationMode::Milkdrop;
    let milkdrop = lines(&app.playing_panel_menu(PlayingSurface::Theater, true));
    crate::theme::set_theater_cover_fit(theater_fit);

    assert_eq!(plain, [&["Exit Theater Mode"][..], &fit].concat());
    assert_eq!(
        milkdrop,
        [
            &["Exit Theater Mode"][..],
            &fit,
            &[
                "---",
                "Next Preset",
                "Previous Preset",
                "Choose Preset…",
                "Lock Preset",
                "Favorite Preset",
                "Never Show This Preset",
            ][..],
        ]
        .concat()
    );
}

/// Native Shape leaves backdrop beside the cover, which Extend Cover Edges
/// fills: a cover pane lists the toggle right after its fit while the fit
/// is Native, and not under Crop to Fill or Stretch to Fill, where the cover
/// fills the pane and nothing is beside it.
#[test]
fn a_native_cover_pane_lists_extend_cover_edges_after_its_fit() {
    let _theme = ThemeGuard::take();
    crate::theme::set_artwork_cover(ArtworkCover::Show);
    crate::theme::set_cover_pane_fit(CoverPaneFit::Native);
    crate::theme::set_cover_extend_edges(true);
    let app = test_app();
    let menu =
        |app: &crate::Nokkvi| lines(&app.playing_panel_menu(PlayingSurface::NowPlaying, false));

    assert_eq!(
        menu(&app),
        text(&[
            "Enter Theater Mode",
            "---",
            "# Cover Fit",
            "[x] Native Shape",
            "[ ] Crop to Fill",
            "[ ] Stretch to Fill",
            "---",
            "[x] Extend Cover Edges",
            "---",
            RESET,
        ])
    );
    assert_eq!(
        app.pane_menu_settings(PanelKind::NowPlaying),
        [PaneSetting::CoverFit, PaneSetting::CoverExtendEdges]
    );

    crate::theme::set_cover_extend_edges(false);
    assert!(menu(&app).contains(&"[ ] Extend Cover Edges".to_string()));

    for fit in [CoverPaneFit::Crop, CoverPaneFit::Stretch] {
        crate::theme::set_cover_pane_fit(fit);
        assert!(
            !menu(&app)
                .iter()
                .any(|line| line.contains("Extend Cover Edges")),
            "{fit:?} fills the pane: nothing beside the cover to extend into"
        );
    }
}

/// While a pane is held in the layout editor, a Native cover pane leaves the
/// backdrop beside its square plain: `pane_grid` paints the drop region
/// under every layer a pane opens, so with the gaps filled only the title
/// bar showed which side a drop would split. Let go, the edges come back.
/// The square stays a square, and Crop to Fill is untouched.
#[test]
fn a_held_pane_leaves_a_native_covers_backdrop_plain() {
    use crate::widgets::base_slot_list_layout::PanelShape;
    let _theme = ThemeGuard::take();
    crate::theme::set_artwork_cover(ArtworkCover::Show);
    crate::theme::set_cover_pane_fit(CoverPaneFit::Native);
    crate::theme::set_cover_extend_edges(true);
    let mut app = app_showing("row(40, col(50, browsing-art, now-playing), main)");
    let shapes = |app: &crate::Nokkvi| -> [PanelShape; 3] {
        [
            app.playing_panel_shape(PlayingSurface::NowPlaying),
            app.playing_panel_shape(PlayingSurface::Artwork),
            // Browsing Art following a view.
            app.cover_pane_shape(),
        ]
    };
    let held = app.layout.pane_of(PanelKind::Main).expect("the main pane");

    let before = shapes(&app);
    app.layout.editing = true;
    let editing = shapes(&app);
    app.layout.dragging = Some(held);
    let while_held = shapes(&app);
    app.layout.dragging = None;
    let let_go = shapes(&app);
    crate::theme::set_cover_pane_fit(CoverPaneFit::Crop);
    app.layout.dragging = Some(held);
    let cropped_while_held = shapes(&app);

    assert!(before.iter().all(|shape| shape.extends_edges()));
    assert!(
        editing.iter().all(|shape| shape.extends_edges()),
        "the open editor alone changes nothing"
    );
    assert!(while_held.iter().all(|shape| !shape.extends_edges()));
    assert!(
        while_held.iter().all(|shape| !shape.fills()),
        "still the centred square"
    );
    assert!(let_go.iter().all(|shape| shape.extends_edges()));
    assert_eq!(
        cropped_while_held,
        [PanelShape::CoverPane(CoverPaneFit::Crop); 3]
    );
}

/// Theater Mode lists the toggle after its own fit while that is Native,
/// whatever the panes' fit says.
#[test]
fn theaters_menu_lists_extend_cover_edges_only_at_its_own_native_shape() {
    let _theme = ThemeGuard::take();
    crate::theme::set_artwork_cover(ArtworkCover::Show);
    let theater_fit = crate::theme::theater_cover_fit();
    let app = test_app();
    // (the panes' fit, Theater Mode's fit)
    let lists = |panes, theater| {
        crate::theme::set_cover_pane_fit(panes);
        crate::theme::set_theater_cover_fit(theater);
        lines(&app.playing_panel_menu(PlayingSurface::Theater, false))
            .iter()
            .any(|line| line.contains("Extend Cover Edges"))
    };
    let native_beside_cropped_panes = lists(CoverPaneFit::Crop, CoverPaneFit::Native);
    let cropped_beside_native_panes = lists(CoverPaneFit::Native, CoverPaneFit::Crop);
    let stretched = lists(CoverPaneFit::Native, CoverPaneFit::Stretch);
    crate::theme::set_theater_cover_fit(theater_fit);
    assert!(native_beside_cropped_panes);
    assert!(
        !cropped_beside_native_panes,
        "a cropped Theater cover fills the screen"
    );
    assert!(!stretched, "a stretched Theater cover fills the screen");
}

/// The row writes the Settings row's own setting (the theme the panels draw
/// from follows), and the pane's Reset to Defaults turns it back on.
#[test]
fn the_extend_cover_edges_row_writes_the_setting_and_the_reset_restores_it() {
    let _theme = ThemeGuard::take();
    let (mut app, runtime, _path) = app_with_backend();
    let _entered = runtime.enter();
    start_from_the_defaults(&mut app);
    crate::theme::set_artwork_cover(ArtworkCover::Show);
    assert_eq!(crate::theme::cover_pane_fit(), CoverPaneFit::Native);
    assert!(crate::theme::cover_extend_edges(), "it ships on");

    set(
        &mut app,
        PaneSetting::CoverExtendEdges,
        PaneSettingValue::Toggle(false),
    );
    assert!(!crate::theme::cover_extend_edges());
    assert!(!app.settings.cover_extend_edges);

    reset(&mut app, PanelKind::NowPlaying);
    assert!(crate::theme::cover_extend_edges());
    assert!(app.settings.cover_extend_edges);
    leave_the_shipped_settings(&mut app);
}

/// A reset puts back what the player's menu lists and keeps the player: the
/// Mini Player's own seek bar goes to its default, and it stays the Mini
/// Player, with the bar's seek bar as it was.
#[test]
fn the_players_reset_keeps_its_style() {
    use PaneSettingValue::Choice;
    let _theme = ThemeGuard::take();
    let (mut app, runtime, _path) = app_with_backend();
    let _entered = runtime.enter();
    start_from_the_defaults(&mut app);
    set(&mut app, PaneSetting::SeekbarStyle, Choice("Line"));
    set(&mut app, PaneSetting::BarStyle, Choice("Mini Player"));
    assert_eq!(app.player_style(), PlayerStyle::MiniPlayer);
    set(&mut app, PaneSetting::MiniSeekbarStyle, Choice("Cells"));
    assert_eq!(
        app.pane_setting_now(PaneSetting::MiniSeekbarStyle),
        Choice("Cells")
    );
    assert!(
        !app.pane_menu_settings(PanelKind::PlayerBar)
            .contains(&PaneSetting::SeekbarStyle),
        "the Mini Player's menu lists its own seek bar"
    );

    reset(&mut app, PanelKind::PlayerBar);
    assert_eq!(
        app.pane_setting_now(PaneSetting::BarStyle),
        Choice("Mini Player")
    );
    assert_eq!(
        Some(app.pane_setting_now(PaneSetting::MiniSeekbarStyle)),
        crate::Nokkvi::pane_setting_default(PaneSetting::MiniSeekbarStyle)
    );
    assert_eq!(
        app.pane_setting_now(PaneSetting::SeekbarStyle),
        Choice("Line")
    );
    drive(&runtime);
    leave_the_shipped_settings(&mut app);
}

#[test]
fn the_metadata_strip_pane_lists_the_strips_settings_under_the_song_actions() {
    let _theme = ThemeGuard::take();
    StripLook {
        title: true,
        artist: false,
        album: true,
        format_info: false,
        labels: false,
        merged: true,
        separator: StripSeparator::Pipe,
    }
    .apply();
    let app = test_app();

    let settings = menu(&[
        &text(&[
            "# Visible Fields",
            "[x] Title",
            "[ ] Artist",
            "[x] Album",
            "[ ] Format Info",
            "---",
            "[ ] Show Labels",
            "[x] Merged Mode",
            "---",
            "# Field Separator",
        ]),
        &choices(StripSeparator::LABELS, "Pipe |"),
        &text(&["---", RESET]),
    ]);

    // Under the song's actions, divided from them.
    let offers = crate::widgets::context_menu::StripOffers {
        folder: true,
        plays: true,
    };
    let rows = crate::widgets::context_menu::strip_menu_rows(
        false,
        offers,
        app.pane_setting_menu(PanelKind::MetadataStrip),
    );
    let actions = crate::widgets::context_menu::strip_entries(offers).len();
    assert!(
        rows[..actions]
            .iter()
            .all(|row| matches!(row, StripMenuRow::Action(_))),
        "the song's actions come first"
    );
    assert!(matches!(
        rows[actions - 1],
        StripMenuRow::Action(StripContextEntry::ShowInFolder)
    ));
    assert_eq!(
        lines(&strip_pane_settings(&app, false)),
        menu(&[&text(&["---"]), &settings])
    );

    // A station has no song actions: the pane keeps its settings, which
    // then open the menu.
    assert_eq!(lines(&strip_pane_settings(&app, true)), settings);
}

#[test]
fn the_seek_bar_pane_lists_the_seekbar_style_in_force() {
    use nokkvi_data::types::player_settings::{SeekbarStyle, TrackInfoDisplay};
    let _theme = ThemeGuard::take();
    let saved = (
        crate::theme::track_info_display(),
        crate::theme::seekbar_style(),
        crate::theme::mini_player_seekbar_style(),
    );
    crate::theme::set_seekbar_style(SeekbarStyle::Waveform);
    crate::theme::set_mini_player_seekbar_style(SeekbarStyle::Cells);
    let app = test_app();
    let shown = |app: &crate::Nokkvi| {
        lines(&crate::widgets::context_menu::join_panel_groups(
            app.pane_setting_menu(PanelKind::SeekBar),
        ))
    };

    // The player bar's style, in every strip mode but the mini player's.
    crate::theme::set_strip_or_mini(TrackInfoDisplay::Off);
    let bar = shown(&app);
    assert_eq!(
        app.pane_menu_settings(PanelKind::SeekBar),
        [PaneSetting::SeekbarStyle]
    );
    // The mini player has its own style, and its own default to reset to.
    crate::theme::set_strip_or_mini(TrackInfoDisplay::MiniPlayer);
    let mini = shown(&app);
    let mini_settings = app.pane_menu_settings(PanelKind::SeekBar);
    let mini_default = crate::Nokkvi::pane_setting_default(PaneSetting::MiniSeekbarStyle);
    let bar_default = crate::Nokkvi::pane_setting_default(PaneSetting::SeekbarStyle);

    crate::theme::set_strip_or_mini(saved.0);
    crate::theme::set_seekbar_style(saved.1);
    crate::theme::set_mini_player_seekbar_style(saved.2);

    assert_eq!(
        bar,
        menu(&[
            &text(&["# Seekbar Style"]),
            &choices(SeekbarStyle::LABELS, "Waveform"),
            &text(&["---", RESET]),
        ])
    );
    assert_eq!(
        mini,
        menu(&[
            &text(&["# Seekbar Style"]),
            &choices(SeekbarStyle::LABELS, "Cells"),
            &text(&["---", RESET]),
        ])
    );
    assert_eq!(mini_settings, [PaneSetting::MiniSeekbarStyle]);
    assert_eq!(
        bar_default,
        Some(PaneSettingValue::Choice(SeekbarStyle::default().as_label()))
    );
    assert_eq!(
        mini_default,
        Some(PaneSettingValue::Choice(
            SeekbarStyle::MINI_PLAYER_DEFAULT.as_label()
        ))
    );
}

#[test]
fn the_player_bars_menu_lists_its_style_and_its_mode_buttons() {
    use nokkvi_data::types::player_settings::{SeekbarStyle, TrackInfoDisplay};

    use crate::widgets::player_bar::{KEBAB_GROUPS, ModeId};
    let _theme = ThemeGuard::take();
    let saved = (
        crate::theme::track_info_display(),
        crate::theme::seekbar_style(),
    );
    crate::theme::set_strip_or_mini(TrackInfoDisplay::Off);
    crate::theme::set_seekbar_style(SeekbarStyle::Line);
    let mut app = test_app();
    app.settings.player_bar_menu_modes = vec!["repeat".to_string(), "lyrics".to_string()];
    let shown = lines(&crate::widgets::context_menu::join_panel_groups(
        app.pane_setting_menu(PanelKind::PlayerBar),
    ));
    let listed = app.pane_menu_settings(PanelKind::PlayerBar);
    crate::theme::set_strip_or_mini(saved.0);
    crate::theme::set_seekbar_style(saved.1);

    assert_eq!(
        shown,
        menu(&[
            &text(&["# Player Style", "[ ] Card", "[x] Bar", "[ ] Mini Player"]),
            // Where the bar lives, beside what it looks like, in the
            // cover menus' words.
            &text(&["---", "# Over the Cover", "[ ] Player"]),
            &text(&["---", "# Seekbar Style"]),
            &choices(SeekbarStyle::LABELS, "Line"),
            &text(&[
                "---",
                "# Queue Mode Buttons",
                "[x] Shuffle",
                "[ ] Repeat",
                "[x] Consume",
                "[x] Autoplay",
                "---",
                "# Audio Mode Buttons",
                "[x] Crossfade",
                "[x] Bit-Perfect",
                "[x] EQ",
                "[x] Visualizer",
                "[x] SFX",
                "[ ] Lyrics",
                "---",
                "[ ] Show Active Mode Buttons",
                "---",
                RESET,
            ]),
        ])
    );
    // The mode rows are the Settings rows' badges, in the bar's own groups.
    let modes: Vec<ModeId> = listed
        .iter()
        .filter_map(|setting| match setting {
            PaneSetting::BarMode(mode) => Some(*mode),
            _ => None,
        })
        .collect();
    let groups: Vec<ModeId> = KEBAB_GROUPS
        .iter()
        .flat_map(|g| g.iter().copied())
        .collect();
    assert_eq!(modes, groups);
}

#[test]
fn the_mini_players_menu_lists_its_visible_controls_and_its_own_style() {
    use nokkvi_data::types::player_settings::{SeekbarStyle, TrackInfoDisplay};
    let _theme = ThemeGuard::take();
    let saved = (
        crate::theme::track_info_display(),
        crate::theme::mini_player_seekbar_style(),
        crate::theme::mini_player_show_artwork(),
        crate::theme::mini_player_show_volume(),
        crate::theme::mini_player_show_modes(),
    );
    crate::theme::set_strip_or_mini(TrackInfoDisplay::MiniPlayer);
    crate::theme::set_mini_player_seekbar_style(SeekbarStyle::Cells);
    crate::theme::set_mini_player_show_artwork(false);
    crate::theme::set_mini_player_show_volume(true);
    crate::theme::set_mini_player_show_modes(true);
    let mut app = test_app();
    app.settings.pick_player_style(PlayerStyle::MiniPlayer);
    let shown = lines(&crate::widgets::context_menu::join_panel_groups(
        app.pane_setting_menu(PanelKind::PlayerBar),
    ));
    crate::theme::set_strip_or_mini(saved.0);
    crate::theme::set_mini_player_seekbar_style(saved.1);
    crate::theme::set_mini_player_show_artwork(saved.2);
    crate::theme::set_mini_player_show_volume(saved.3);
    crate::theme::set_mini_player_show_modes(saved.4);

    assert_eq!(
        shown[..13],
        text(&[
            "# Player Style",
            "[ ] Card",
            "[ ] Bar",
            "[x] Mini Player",
            "---",
            "# Over the Cover",
            "[ ] Player",
            "---",
            "# Visible Controls",
            "[ ] Artwork",
            "[x] Volume",
            "[x] Mode Menu",
            "---",
        ])[..]
    );
    assert_eq!(shown[13], "# Seekbar Style");
    assert!(shown.contains(&"[x] Cells".to_string()));
    assert_eq!(shown.last().map(String::as_str), Some(RESET));
}

#[test]
fn a_row_of_the_player_bars_menu_moves_its_button_and_the_reset_brings_all_back() {
    use crate::widgets::player_bar::ModeId;
    let _theme = ThemeGuard::take();
    let mut app = test_app();
    app.open_menu = Some(crate::app_message::OpenMenu::Context {
        id: crate::app_message::ContextMenuId::PlayerBar,
        position: iced::Point::new(400.0, 600.0),
    });

    set(
        &mut app,
        PaneSetting::BarMode(ModeId::Lyrics),
        PaneSettingValue::Toggle(false),
    );
    assert_eq!(app.settings.player_bar_menu_modes, ["lyrics"]);
    // The pick closes the menu, like every pane menu's.
    assert_eq!(app.open_menu, None);
    set(
        &mut app,
        PaneSetting::BarMode(ModeId::Shuffle),
        PaneSettingValue::Toggle(false),
    );
    assert_eq!(app.settings.player_bar_menu_modes, ["shuffle", "lyrics"]);

    reset(&mut app, PanelKind::PlayerBar);
    assert!(app.settings.player_bar_menu_modes.is_empty());
}

#[test]
fn the_strips_settings_are_on_the_metadata_strip_pane_only() {
    let _theme = ThemeGuard::take();
    crate::theme::set_artwork_cover(ArtworkCover::Show);
    let app = test_app();

    // The strip on a bar: the song's actions and nothing else.
    for (is_radio, there) in [(false, false), (false, true), (true, true)] {
        let bar = crate::widgets::context_menu::strip_menu_rows::<Message>(
            is_radio,
            crate::widgets::context_menu::StripOffers {
                folder: there,
                plays: there,
            },
            Vec::new(),
        );
        assert!(
            bar.iter().all(|row| matches!(row, StripMenuRow::Action(_))),
            "the bar's strip menu lists no setting"
        );
        assert_eq!(bar.is_empty(), is_radio, "a station's strip has no menu");
    }

    // Which panels list settings at all: Track Info shares the strip's menu
    // and lists none.
    let listing: Vec<PanelKind> = PANELS
        .into_iter()
        .filter(|panel| !app.pane_setting_menu(*panel).is_empty())
        .collect();
    assert_eq!(
        listing,
        [
            PanelKind::Artwork,
            PanelKind::NowPlaying,
            PanelKind::Visualizer,
            PanelKind::Lyrics,
            PanelKind::MetadataStrip,
            // The player bar's own menu, docked or in a pane.
            PanelKind::PlayerBar,
        ]
    );
    assert!(app.pane_setting_menu(PanelKind::TrackInfo).is_empty());
}

/// Every menu that lists a setting with a default ends its settings with
/// Reset to Defaults, alone in its group, and reads as clean groups: no menu
/// starts or ends with a divider, and every title sits over at least one
/// row. A menu whose settings have no default (Now Playing listing only the
/// lyrics on or off) has no Reset: it would do nothing.
#[test]
fn every_pane_menu_ends_its_settings_with_the_reset() {
    let _theme = ThemeGuard::take();
    crate::theme::set_artwork_cover(ArtworkCover::Show);
    // The default layout, and Now Playing drawing both layers (its menu
    // then lists them).
    for app in [test_app(), app_showing("row(50, main, now-playing)")] {
        every_pane_menu_ends_with_the_reset_in(&app);
    }
    // The cover hidden and the visualizer in its own pane: Now Playing lists
    // the lyrics alone.
    crate::theme::set_artwork_cover(ArtworkCover::HideEverywhere);
    every_pane_menu_ends_with_the_reset_in(&app_showing(
        "row(50, main, col(50, now-playing, visualizer))",
    ));
}

fn every_pane_menu_ends_with_the_reset_in(app: &crate::Nokkvi) {
    for panel in PANELS {
        let groups = app.pane_setting_menu(panel);
        let listed = app.pane_menu_settings(panel);
        assert_eq!(groups.is_empty(), listed.is_empty(), "{panel:?}");
        assert!(
            groups.iter().all(|group| !group.is_empty()),
            "{panel:?}: no empty group"
        );
        let resettable = listed
            .iter()
            .any(|setting| crate::Nokkvi::pane_setting_default(*setting).is_some());
        if !resettable {
            assert!(
                groups.iter().flatten().all(|entry| entry.label != RESET),
                "{panel:?}: nothing to reset, no Reset to Defaults"
            );
            continue;
        }
        let Some(last) = groups.last() else {
            continue;
        };
        assert_eq!(last.len(), 1, "{panel:?}: the reset is alone in its group");
        assert_eq!(last[0].label, RESET);
        assert_eq!(last[0].mark, PanelMenuMark::Icon);
        assert!(
            matches!(
                last[0].message,
                Message::Layout(LayoutMessage::ResetPaneSettings(of)) if of == panel
            ),
            "{panel:?}: the reset names its own panel"
        );
        // Every other row is a check row that writes one of the listed
        // settings.
        for entry in groups[..groups.len() - 1].iter().flatten() {
            assert!(matches!(entry.mark, PanelMenuMark::Choice(_)), "{panel:?}");
            let Message::Layout(LayoutMessage::SetPaneSetting(setting, _)) = entry.message else {
                panic!("{panel:?}: {} sends {:?}", entry.label, entry.message);
            };
            assert!(listed.contains(&setting), "{panel:?}: {setting:?}");
        }
    }
}

/// A check row sends the other state; a choice row sends its own choice,
/// under the Settings row's own word for it.
#[test]
fn a_menu_row_sends_what_it_shows() {
    let _theme = ThemeGuard::take();
    crate::theme::set_strip_show_title(true);
    crate::theme::set_strip_merged_mode(false);
    let app = test_app();

    let sent = |label: &str| -> (PaneSetting, PaneSettingValue) {
        let entry = [PanelKind::MetadataStrip, PanelKind::Lyrics]
            .into_iter()
            .flat_map(|panel| app.pane_setting_menu(panel))
            .flatten()
            .find(|entry| entry.label == label)
            .unwrap_or_else(|| panic!("no row {label}"));
        match entry.message {
            Message::Layout(LayoutMessage::SetPaneSetting(setting, value)) => (setting, value),
            other => panic!("{label} sends {other:?}"),
        }
    };
    assert_eq!(
        sent("Title"),
        (PaneSetting::StripShowTitle, PaneSettingValue::Toggle(false))
    );
    assert_eq!(
        sent("Merged Mode"),
        (PaneSetting::StripMergedMode, PaneSettingValue::Toggle(true))
    );
    assert_eq!(
        sent("Bullet •"),
        (
            PaneSetting::StripSeparator,
            PaneSettingValue::Choice("Bullet •")
        )
    );
    assert_eq!(
        sent("Left"),
        (
            PaneSetting::LyricsAlignment,
            PaneSettingValue::Choice("Left")
        )
    );
}

// ============================================================================
// Writing a setting
// ============================================================================

/// The visualizer mode has no Settings row: the menu sets it the way the
/// player bar's button does, on this frame.
#[test]
fn the_visualizer_menu_sets_the_mode() {
    use crate::app_message::{ContextMenuId, OpenMenu};
    let mut app = test_app();
    app.settings.visualization_mode = VisualizationMode::Bars;
    app.open_menu = Some(OpenMenu::Context {
        id: ContextMenuId::LayoutPanel(PanelKind::Visualizer),
        position: iced::Point::ORIGIN,
    });

    set(
        &mut app,
        PaneSetting::VisualizerMode,
        PaneSettingValue::Choice(VisualizationMode::Scope.label()),
    );

    assert_eq!(app.settings.visualization_mode, VisualizationMode::Scope);
    assert_eq!(
        app.pane_setting_now(PaneSetting::VisualizerMode),
        PaneSettingValue::Choice("Scope")
    );
    assert!(app.open_menu.is_none(), "the menu closes");

    // Back to the shipped mode, and nothing but the mode moved.
    reset(&mut app, PanelKind::Visualizer);
    assert_eq!(
        app.settings.visualization_mode,
        nokkvi_data::types::settings::PersistedPlayerSettings::default().visualization_mode
    );
}

/// One setting of each group, through the message a menu row sends: saved
/// by the Settings row's own path, so `settings` and the theme the panes
/// draw from both hold it on this frame.
#[test]
fn a_menu_row_writes_its_setting_through_the_settings_path() {
    let _theme = ThemeGuard::take();
    let (mut app, runtime, path) = app_with_backend();
    let _entered = runtime.enter();
    start_from_the_defaults(&mut app);
    use PaneSettingValue::{Choice, Toggle};

    set(&mut app, PaneSetting::CoverFit, Choice("Stretch"));
    assert_eq!(app.settings.cover_pane_fit, CoverPaneFit::Stretch);
    assert_eq!(crate::theme::cover_pane_fit(), CoverPaneFit::Stretch);

    set(&mut app, PaneSetting::LyricsAlignment, Choice("Left"));
    assert_eq!(app.settings.lyrics_alignment, LyricsAlignment::Left);
    set(&mut app, PaneSetting::LyricsWordHighlight, Choice("Word"));
    assert_eq!(
        app.settings.lyrics_word_highlight,
        LyricsWordHighlight::Word
    );
    set(&mut app, PaneSetting::LyricsBackdropBlur, Choice("Medium"));
    assert_eq!(
        app.settings.lyrics_backdrop_blur,
        LyricsBackdropBlur::Medium
    );
    set(&mut app, PaneSetting::LyricsOtherLines, Choice("Dim"));
    assert_eq!(app.settings.lyrics_other_lines, LyricsOtherLines::Dim);

    // A badge of the Visible Fields row, an on/off row, a choice row.
    set(&mut app, PaneSetting::StripShowArtist, Toggle(false));
    assert!(!app.settings.strip_show_artist);
    assert!(!crate::theme::strip_show_artist());
    set(&mut app, PaneSetting::StripShowLabels, Toggle(false));
    assert!(!app.settings.strip_show_labels);
    set(&mut app, PaneSetting::StripSeparator, Choice("Bullet •"));
    assert_eq!(app.settings.strip_separator, StripSeparator::Bullet);
    assert_eq!(crate::theme::strip_separator(), StripSeparator::Bullet);

    // What the menu ticks is what was written.
    assert_eq!(
        app.pane_setting_now(PaneSetting::StripSeparator),
        Choice("Bullet •")
    );
    assert_eq!(
        app.pane_setting_now(PaneSetting::StripShowArtist),
        Toggle(false)
    );
    assert!(
        app.settings_page.config_dirty,
        "the Settings rows are rebuilt"
    );

    // Saved, not only shown: the backend holds the same values.
    let saved = app
        .app_service
        .as_ref()
        .expect("a backend")
        .settings()
        .settings_manager()
        .blocking_lock()
        .get_player_settings();
    assert_eq!(saved.strip_separator, StripSeparator::Bullet);
    assert_eq!(saved.lyrics_alignment, LyricsAlignment::Left);
    assert_eq!(saved.lyrics_other_lines, LyricsOtherLines::Dim);
    assert!(!saved.strip_show_artist);

    leave_the_shipped_settings(&mut app);
    drop(app);
    let _ = std::fs::remove_file(path);
}

/// Reset to Defaults puts back every setting its menu lists, and only
/// those: the other panes' settings keep what they were set to.
#[test]
fn the_reset_restores_the_settings_its_menu_lists_and_only_those() {
    let _theme = ThemeGuard::take();
    let (mut app, runtime, path) = app_with_backend();
    let _entered = runtime.enter();
    start_from_the_defaults(&mut app);
    use PaneSettingValue::{Choice, Toggle};

    const ALL: [PaneSetting; 14] = [
        PaneSetting::CoverFit,
        PaneSetting::CoverExtendEdges,
        PaneSetting::LyricsAlignment,
        PaneSetting::LyricsWordHighlight,
        PaneSetting::LyricsOtherLines,
        PaneSetting::LyricsBackdropBlur,
        PaneSetting::VisualizerMode,
        PaneSetting::StripShowTitle,
        PaneSetting::StripShowArtist,
        PaneSetting::StripShowAlbum,
        PaneSetting::StripShowFormatInfo,
        PaneSetting::StripShowLabels,
        PaneSetting::StripMergedMode,
        PaneSetting::StripSeparator,
    ];
    let defaults: Vec<PaneSettingValue> = ALL
        .into_iter()
        .map(|setting| {
            crate::Nokkvi::pane_setting_default(setting)
                .unwrap_or_else(|| panic!("{setting:?} has a default"))
        })
        .collect();
    let now = |app: &crate::Nokkvi| -> Vec<PaneSettingValue> {
        ALL.map(|s| app.pane_setting_now(s)).to_vec()
    };
    assert_eq!(
        now(&app),
        defaults,
        "every listed setting starts on its default"
    );

    // Every setting off its default.
    let changed: Vec<PaneSettingValue> = ALL
        .into_iter()
        .zip(&defaults)
        .map(|(setting, default)| match *default {
            Toggle(on) => Toggle(!on),
            Choice(label) => {
                let other = crate::Nokkvi::pane_setting_choices(setting)
                    .iter()
                    .copied()
                    .find(|choice| *choice != label)
                    .unwrap_or_else(|| panic!("{setting:?} has another choice"));
                Choice(other)
            }
        })
        .collect();
    let change_all = |app: &mut crate::Nokkvi| {
        for (setting, value) in ALL.into_iter().zip(&changed) {
            set(app, setting, *value);
        }
    };
    change_all(&mut app);
    assert_eq!(now(&app), changed);
    assert!(
        defaults.iter().zip(&changed).all(|(a, b)| a != b),
        "every setting moved"
    );

    for panel in [
        PanelKind::NowPlaying,
        PanelKind::Lyrics,
        PanelKind::Visualizer,
        PanelKind::MetadataStrip,
    ] {
        change_all(&mut app);
        let listed = app.pane_menu_settings(panel);
        assert!(!listed.is_empty(), "{panel:?} lists settings");
        let resets = app.pane_reset_settings(panel);
        assert!(
            listed.iter().all(|setting| resets.contains(setting)),
            "{panel:?}: the reset covers every row"
        );

        reset(&mut app, panel);

        // Nothing the menu lists after the reset is off its default: a row
        // the reset brought on screen (Extend Cover Edges, listed only at
        // the Native fit the reset put back) was reset with it.
        for setting in app.pane_menu_settings(panel) {
            if let Some(default) = crate::Nokkvi::pane_setting_default(setting) {
                assert_eq!(
                    app.pane_setting_now(setting),
                    default,
                    "{panel:?}: {setting:?} shows off its default after the reset"
                );
            }
        }
        for ((setting, default), changed) in ALL.into_iter().zip(&defaults).zip(&changed) {
            let expected = if resets.contains(&setting) {
                default
            } else {
                changed
            };
            assert_eq!(
                app.pane_setting_now(setting),
                *expected,
                "{panel:?}: {setting:?}"
            );
        }
    }

    // A panel that lists nothing resets nothing.
    change_all(&mut app);
    reset(&mut app, PanelKind::TrackInfo);
    reset(&mut app, PanelKind::Main);
    assert_eq!(now(&app), changed);

    leave_the_shipped_settings(&mut app);
    drop(app);
    let _ = std::fs::remove_file(path);
}

/// The Now Playing card's own Reset to Defaults, run through the root:
/// every setting its menu lists goes back on its default (Over the Cover
/// off with them, as the bar's and the cover's resets turn it off), the
/// bar's own settings keep what they were set to, and the menu closes.
#[test]
fn the_card_menus_reset_restores_what_it_lists_and_only_that() {
    use PaneSettingValue::{Choice, Toggle};
    let _theme = ThemeGuard::take();
    let (mut app, runtime, path) = app_with_backend();
    let _entered = runtime.enter();
    start_from_the_defaults(&mut app);
    set(&mut app, PaneSetting::BarStyle, Choice("Bar"));

    const CARD: [PaneSetting; 8] = [
        PaneSetting::BarOverCover,
        PaneSetting::CardSurface,
        PaneSetting::CardCorners,
        PaneSetting::CardPosition,
        PaneSetting::CardModeKeys,
        PaneSetting::CardRating,
        PaneSetting::BarOverCoverAutoHide,
        PaneSetting::SeekbarStyle,
    ];
    let defaults = CARD.map(|setting| {
        crate::Nokkvi::pane_setting_default(setting)
            .unwrap_or_else(|| panic!("{setting:?} has a default"))
    });
    let now = |app: &crate::Nokkvi| CARD.map(|setting| app.pane_setting_now(setting));
    assert_eq!(
        now(&app),
        defaults,
        "every listed setting starts on its default"
    );
    let changed = [
        Toggle(true),
        Choice("Theme"),
        Choice("Square"),
        Choice("Top"),
        Choice("Only Active"),
        Toggle(false),
        Toggle(false),
        Choice("Waveform"),
    ];
    for (setting, value) in CARD.into_iter().zip(changed) {
        set(&mut app, setting, value);
    }
    assert_eq!(now(&app), changed);
    // Which player comes up over a cover is no detail of the card.
    set(&mut app, PaneSetting::BarOverCoverStyle, Choice("Bar"));
    // One of the bar's own, which the card's menu does not list.
    let Some(Toggle(shown)) = crate::Nokkvi::pane_setting_default(PaneSetting::BarShowActiveModes)
    else {
        panic!("Show Active Mode Buttons is a check with a default");
    };
    set(&mut app, PaneSetting::BarShowActiveModes, Toggle(!shown));

    app.open_menu = Some(crate::app_message::OpenMenu::Context {
        id: crate::app_message::ContextMenuId::CoverCard,
        position: iced::Point::ORIGIN,
    });
    let _ = app.update(Message::Layout(LayoutMessage::ResetCoverCardSettings));

    assert_eq!(app.open_menu, None);
    assert_eq!(now(&app), defaults);
    assert_eq!(app.pane_setting_now(PaneSetting::BarStyle), Choice("Bar"));
    assert_eq!(
        app.pane_setting_now(PaneSetting::BarOverCoverStyle),
        Choice("Bar")
    );
    assert_eq!(
        app.pane_setting_now(PaneSetting::BarShowActiveModes),
        Toggle(!shown),
        "the bar's own setting is left alone"
    );

    leave_the_shipped_settings(&mut app);
    drop(app);
    let _ = std::fs::remove_file(path);
}

/// The classic Queue column's Over the Cover rows write the one global
/// setting each names, through the panes' write path.
#[test]
fn the_classic_queue_columns_picks_write_the_setting() {
    use PaneSettingValue::{Choice, Toggle};

    use crate::views::QueueMessage;
    let _theme = ThemeGuard::take();
    let (mut app, runtime, path) = app_with_backend();
    let _entered = runtime.enter();
    start_from_the_defaults(&mut app);
    const LISTED: [PaneSetting; 3] = [
        PaneSetting::BarOverCover,
        PaneSetting::BarOverCoverStyle,
        PaneSetting::BarOverCoverAutoHide,
    ];
    let now = |app: &crate::Nokkvi| LISTED.map(|setting| app.pane_setting_now(setting));
    // The shipped values, whatever an earlier test left.
    for (setting, value) in LISTED
        .into_iter()
        .zip([Toggle(false), Choice("Card"), Toggle(true)])
    {
        set(&mut app, setting, value);
    }
    assert_eq!(now(&app), [Toggle(false), Choice("Card"), Toggle(true)]);

    let _ = app.update(Message::Queue(QueueMessage::SetBarOverCover(true)));
    assert_eq!(now(&app), [Toggle(true), Choice("Card"), Toggle(true)]);
    let _ = app.update(Message::Queue(QueueMessage::SetBarOverCoverStyle("Bar")));
    assert_eq!(now(&app), [Toggle(true), Choice("Bar"), Toggle(true)]);
    let _ = app.update(Message::Queue(QueueMessage::SetBarOverCoverAutoHide(false)));
    assert_eq!(now(&app), [Toggle(true), Choice("Bar"), Toggle(false)]);

    for (setting, value) in [
        (PaneSetting::BarOverCoverAutoHide, Toggle(true)),
        (PaneSetting::BarOverCoverStyle, Choice("Card")),
        (PaneSetting::BarOverCover, Toggle(false)),
    ] {
        set(&mut app, setting, value);
    }
    leave_the_shipped_settings(&mut app);
    drop(app);
    let _ = std::fs::remove_file(path);
}

/// [`app_with_backend`] on a runtime with no worker thread: a task a
/// handler spawns runs only while the test drives the runtime
/// ([`drive`]), never inside `update`, so a write that saves on a task is
/// still unsaved when the next write of the same message reads the store.
fn app_with_backend_on_one_thread() -> (crate::Nokkvi, tokio::runtime::Runtime, std::path::PathBuf)
{
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .expect("a runtime");
    let (mut app, path) = runtime.block_on(super::library::test_app_with_shell());
    app.start_view_applied = true;
    (app, runtime, path)
}

/// Let the saves the handlers spawned land.
fn drive(runtime: &tokio::runtime::Runtime) {
    runtime.block_on(tokio::time::sleep(std::time::Duration::from_millis(50)));
}

/// [`drive`] until the store's copy of the settings passes `landed`, for at
/// most five seconds: a save still on its way would leave the store as the
/// reset finds it, and the test would pass with nothing to put back.
fn drive_until(
    app: &crate::Nokkvi,
    runtime: &tokio::runtime::Runtime,
    landed: impl Fn(&nokkvi_data::types::player_settings::LivePlayerSettings) -> bool,
) {
    let stored = || {
        app.app_service
            .as_ref()
            .expect("a backend")
            .settings()
            .settings_manager()
            .blocking_lock()
            .get_player_settings()
    };
    for _ in 0..100 {
        if landed(&stored()) {
            return;
        }
        drive(runtime);
    }
    panic!("the save never landed");
}

/// A reset writes the Settings rows first and what saves on a task after
/// them (the visualizer mode, the Mode Buttons, a pane's layers): a Settings
/// row's write reloads the app's settings from the store, which still held
/// the value before the reset. A Visualizer pane's reset with the card on
/// it turned Over the Cover off and put back the Scope it had reset; the
/// player bar's put back the mode buttons it had reset.
#[test]
fn a_reset_writes_the_settings_rows_before_what_saves_on_a_task() {
    use PaneSettingValue::{Choice, Toggle};

    use crate::widgets::player_bar::ModeId;
    let _theme = ThemeGuard::take();
    let (mut app, runtime, path) = app_with_backend_on_one_thread();
    let _entered = runtime.enter();
    start_from_the_defaults(&mut app);
    drive(&runtime);
    app.screen = crate::Screen::Home;
    let _ = app.handle_window_resized(1920.0, 1080.0);
    let _ = app.apply_pane_layout(
        &nokkvi_data::types::pane_layout::PaneLayout::parse("row(60, main, visualizer)")
            .expect("a spec"),
    );
    set(&mut app, PaneSetting::BarOverCover, Toggle(true));
    let listed = app.pane_menu_settings(PanelKind::Visualizer);
    assert!(listed.contains(&PaneSetting::VisualizerMode), "{listed:?}");
    assert!(listed.contains(&PaneSetting::BarOverCover), "{listed:?}");
    set(
        &mut app,
        PaneSetting::VisualizerMode,
        Choice(VisualizationMode::Scope.label()),
    );
    drive_until(&app, &runtime, |stored| {
        stored.visualization_mode == VisualizationMode::Scope
    });

    reset(&mut app, PanelKind::Visualizer);
    assert!(!app.settings.player_bar_over_cover);
    assert_eq!(
        app.settings.visualization_mode,
        nokkvi_data::types::settings::PersistedPlayerSettings::default().visualization_mode
    );
    drive(&runtime);

    // The player bar's: a mode button in its menu, Show Active Mode Buttons
    // off its default.
    let Some(Toggle(shown)) = crate::Nokkvi::pane_setting_default(PaneSetting::BarShowActiveModes)
    else {
        panic!("an on/off setting");
    };
    set(
        &mut app,
        PaneSetting::BarMode(ModeId::Lyrics),
        Toggle(false),
    );
    drive_until(&app, &runtime, |stored| {
        stored.player_bar_menu_modes == ["lyrics"]
    });
    set(&mut app, PaneSetting::BarShowActiveModes, Toggle(!shown));
    drive(&runtime);
    assert_eq!(app.settings.player_bar_menu_modes, ["lyrics"]);

    reset(&mut app, PanelKind::PlayerBar);
    assert!(app.settings.player_bar_menu_modes.is_empty());
    assert_eq!(
        app.pane_setting_now(PaneSetting::BarShowActiveModes),
        Toggle(shown)
    );
    drive(&runtime);
    leave_the_shipped_settings(&mut app);
    drive(&runtime);
    drop(app);
    let _ = std::fs::remove_file(path);
}

/// The reset writes what the Settings view's own reset would: the row's
/// default, which the menu never retypes. Pinned here against the shipped
/// settings so a change of either shows.
#[test]
fn the_resets_defaults_are_the_settings_rows_own() {
    use PaneSettingValue::{Choice, Toggle};
    let default = |setting| crate::Nokkvi::pane_setting_default(setting);
    assert_eq!(default(PaneSetting::CoverFit), Some(Choice("Native")));
    assert_eq!(
        default(PaneSetting::LyricsAlignment),
        Some(Choice("Center"))
    );
    assert_eq!(
        default(PaneSetting::LyricsWordHighlight),
        Some(Choice("Sweep"))
    );
    assert_eq!(
        default(PaneSetting::LyricsBackdropBlur),
        Some(Choice("Off"))
    );
    assert_eq!(
        default(PaneSetting::LyricsOtherLines),
        Some(Choice("Normal"))
    );
    assert_eq!(default(PaneSetting::VisualizerMode), Some(Choice("Bars")));
    for badge in [
        PaneSetting::StripShowTitle,
        PaneSetting::StripShowArtist,
        PaneSetting::StripShowAlbum,
        PaneSetting::StripShowFormatInfo,
    ] {
        assert_eq!(default(badge), Some(Toggle(true)), "{badge:?}");
    }
    assert_eq!(default(PaneSetting::StripShowLabels), Some(Toggle(true)));
    assert_eq!(
        default(PaneSetting::StripSeparator),
        Some(Choice("Slash /"))
    );
    // Merged Mode resets to on, as a fresh install starts (it reset to off
    // until 2026-12-12); the menu follows its Settings row.
    assert_eq!(default(PaneSetting::StripMergedMode), Some(Toggle(true)));
}
