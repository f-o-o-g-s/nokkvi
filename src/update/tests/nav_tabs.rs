//! The tabs on a bar of their own: every label is inside its cell at every
//! width (`NavBarViewData::tab_fit`), and at every height of the sidebar; and
//! the Settings chips, which are sized the same way.

use iced::{
    Point, Rectangle, Size,
    advanced::widget::{Tree, tree::Tag},
    font::Weight,
    widget::canvas,
};
use nokkvi_data::types::player_settings::{NavDisplayMode, RoundedMode, TrackInfoDisplay};

use crate::{
    Nokkvi,
    test_helpers::*,
    theme,
    update::nav_line::NavLine,
    widgets::{
        NavBarMessage,
        nav_bar::{NavBarViewData, NavFocus, nav_bar},
        side_nav_bar::{SideNavBarData, side_nav_total_width, sidebar},
        text_measure::{TextFace, text_width},
    },
};

/// The globals the bar is drawn by, put back on drop. Take `THEME_MODE_LOCK`
/// first.
struct BarLook {
    display: NavDisplayMode,
    rounded: RoundedMode,
    strip: TrackInfoDisplay,
    /// Title, artist, album and format info: the bar keeps room for those
    /// that show, and another test's settings load may have left them off.
    song: [bool; 4],
}

impl BarLook {
    fn set(display: NavDisplayMode, rounded: bool, strip: TrackInfoDisplay) -> Self {
        let saved = Self {
            display: theme::nav_display_mode(),
            rounded: theme::rounded_mode(),
            strip: theme::track_info_display(),
            song: [
                theme::strip_show_title(),
                theme::strip_show_artist(),
                theme::strip_show_album(),
                theme::strip_show_format_info(),
            ],
        };
        Self::show_song([true; 4]);
        theme::set_nav_display_mode(display);
        theme::set_rounded_mode(if rounded {
            RoundedMode::On
        } else {
            RoundedMode::Off
        });
        theme::set_track_info_display(strip);
        saved
    }

    fn show_song([title, artist, album, format_info]: [bool; 4]) {
        theme::set_strip_show_title(title);
        theme::set_strip_show_artist(artist);
        theme::set_strip_show_album(album);
        theme::set_strip_show_format_info(format_info);
    }
}

impl Drop for BarLook {
    fn drop(&mut self) {
        theme::set_nav_display_mode(self.display);
        theme::set_rounded_mode(self.rounded);
        theme::set_track_info_display(self.strip);
        Self::show_song(self.song);
    }
}

/// A leaf of a laid-out tree, where it is on the bar.
struct Leaf {
    tag: Tag,
    at: Rectangle,
}

fn leaves(tree: &Tree, origin: Point, out: &mut Vec<Leaf>) {
    let here = origin + tree.translation;
    if tree.children.is_empty() {
        out.push(Leaf {
            tag: tree.tag,
            at: Rectangle::new(here, tree.size),
        });
    }
    for child in &tree.children {
        leaves(child, here, out);
    }
}

/// The tag of iced's `text` widget, whose state is private.
fn text_tag() -> Tag {
    Tree::new::<(), iced::Theme, iced::Renderer>(&iced::widget::text("x")).tag
}

fn bold_width(label: &str, size: f32) -> f32 {
    text_width(
        label,
        TextFace::new(size, theme::weighted_ui_font(Weight::Bold)),
    )
}

/// The laid-out texts in the order they are drawn. A tooltip's is not laid
/// out, so it has no height.
fn texts(leaves: &[Leaf]) -> Vec<Rectangle> {
    let tag = text_tag();
    leaves
        .iter()
        .filter(|leaf| leaf.tag == tag && leaf.at.height > 0.0)
        .map(|leaf| leaf.at)
        .collect()
}

/// The words the bar has a cell for, in the order they are drawn.
fn words(data: &NavBarViewData) -> Vec<String> {
    data.items
        .iter()
        .filter(|item| **item != NavFocus::Harbour)
        .map(|item| item.tab().0)
        .chain(data.settings_open.then_some("Settings"))
        .chain(data.editor_session_active.then_some("Editing"))
        .map(str::to_uppercase)
        .collect()
}

/// Lays `data`'s bar out `width` wide and checks that nothing in a cell is
/// cut or drawn past it.
fn check(renderer: &iced::Renderer, data: &NavBarViewData, width: f32, case: &str) {
    let mut data = data.clone();
    data.window_width = width;
    let fit = data.tab_fit();
    let words = words(&data);
    let cells = words.len() + usize::from(data.items.contains(&NavFocus::Harbour));
    let menu_at_end = data.menu_at_end;
    let tree = mount(
        renderer,
        &mut nav_bar(data),
        Size::new(width, theme::nav_bar_height()),
    );
    let mut all = Vec::new();
    leaves(&tree, Point::ORIGIN, &mut all);

    if fit.display != NavDisplayMode::IconsOnly {
        let drawn = texts(&all);
        assert!(
            drawn.len() >= words.len(),
            "{case} at {width}: a word a cell"
        );
        for (word, at) in words.iter().zip(&drawn) {
            let needs = bold_width(word, fit.text_size);
            // `text_width` is rounded up to a whole pixel.
            assert!(
                at.width > needs - 1.0,
                "{case} at {width}: {word} needs {needs} px and has {}",
                at.width
            );
            assert!(at.x + at.width <= width + 0.01, "{case} at {width}: {word}");
        }
    }
    if fit.display != NavDisplayMode::TextOnly {
        // The 14 px glyphs: one a cell, none squeezed.
        let whole = all
            .iter()
            .filter(|leaf| leaf.at.size() == Size::new(14.0, 14.0))
            .filter(|leaf| leaf.at.x + 14.0 <= width + 0.01)
            .count();
        assert!(
            whole >= cells,
            "{case} at {width}: {whole} of {cells} icons"
        );
    }
    if menu_at_end {
        // container > column > ground > row: the app menu closes it.
        let row = &tree.children[0].children[0].children[0];
        let menu = row.children.last().expect("the app menu");
        assert!((menu.size.width - 32.0).abs() < 0.01, "{case} at {width}");
        assert!(
            menu.translation.x + 32.0 <= width + 0.01,
            "{case} at {width}"
        );
    }
}

/// Widths across the range the labels change in, and both sides of each step
/// of the label sizes.
fn widths() -> impl Iterator<Item = f32> {
    (400_u16..1000)
        .step_by(23)
        .chain([499, 500, 596, 649, 650, 799, 800, 1920])
        .map(f32::from)
}

/// The bar's own cases: what it holds beside the tabs, and which tabs.
fn bars() -> Vec<(&'static str, NavBarViewData)> {
    use crate::widgets::nav_bar::{NavHidden, NavItem, NavTabOrder, NavView};
    let mut app = home_app();
    app.settings.nav_one_strip = false;
    let mut plain = app.nav_bar_view_data_on(1000.0, NavLine::TwoStrips);
    plain.library_count = 2;
    plain.active_library_count = 2;
    let mut bars = vec![("plain", plain.clone())];
    let mut with = |name, change: fn(&mut NavBarViewData)| {
        let mut data = plain.clone();
        change(&mut data);
        bars.push((name, data));
    };
    with("no picker", |data| data.library_count = 1);
    with("filtered, menu at the end", |data| {
        data.active_library_count = 1;
        data.menu_at_end = true;
    });
    with("menu at the end, no picker", |data| {
        data.library_count = 1;
        data.menu_at_end = true;
    });
    with("Settings open", |data| data.settings_open = true);
    with("Settings and Editing", |data| {
        data.active_library_count = 1;
        data.settings_open = true;
        data.editor_session_active = true;
    });
    with("three tabs, no Harbour", |data| {
        let hidden = [
            NavItem::Harbour,
            NavItem::Tab(NavView::Queue),
            NavItem::Tab(NavView::Albums),
            NavItem::Tab(NavView::Artists),
            NavItem::Tab(NavView::Songs),
        ]
        .into_iter()
        .fold(NavHidden::default(), |set, item| set.with(item, true));
        data.items = NavTabOrder::default().items(&hidden);
    });
    bars
}

/// The label sizes came from the window's width alone, so PLAYLISTS was drawn
/// over its neighbour's icon at 596 px.
#[tokio::test]
async fn every_tab_label_is_inside_its_cell() {
    let renderer = software_renderer().await;
    let _guard = theme::THEME_MODE_LOCK.lock();
    for rounded in [false, true] {
        for display in [
            NavDisplayMode::TextOnly,
            NavDisplayMode::TextAndIcons,
            NavDisplayMode::IconsOnly,
        ] {
            let _look = BarLook::set(display, rounded, TrackInfoDisplay::Off);
            for (name, data) in bars() {
                for width in widths() {
                    let case = format!("{name}, {display:?}, rounded {rounded}");
                    check(&renderer, &data, width, &case);
                }
            }
        }
    }
}

/// With the song in the top bar the tabs keep their natural width, and the
/// last ones were squeezed off its end.
#[tokio::test]
async fn the_tabs_beside_the_song_info_stay_on_the_bar() {
    use nokkvi_data::types::player_settings::BitPerfectMode;

    use crate::state::BitPerfectStatus;
    let renderer = software_renderer().await;
    let _guard = theme::THEME_MODE_LOCK.lock();
    for rounded in [false, true] {
        for display in [
            NavDisplayMode::TextOnly,
            NavDisplayMode::TextAndIcons,
            NavDisplayMode::IconsOnly,
        ] {
            let _look = BarLook::set(display, rounded, TrackInfoDisplay::TopBar);
            for (name, mut data) in bars() {
                data.is_playing = true;
                data.track_title = "A song".to_owned();
                data.format_suffix = "flac".to_owned();
                data.sample_rate_khz = 44.1;
                data.bitrate_kbps = 1411;
                data.bit_perfect_mode = BitPerfectMode::Strict;
                // The badge can name the app that holds the device, at any
                // length: it goes before a tab is cut.
                for (status, holder) in [
                    (BitPerfectStatus::Verified, None),
                    (
                        BitPerfectStatus::Resampled {
                            device_rate: 48_000,
                        },
                        Some("An app with quite a long name".to_owned()),
                    ),
                ] {
                    data.bit_perfect_status = status;
                    data.bit_perfect_holder = holder;
                    for width in widths() {
                        let case = format!(
                            "song info, {name}, {display:?}, rounded {rounded}, {status:?}"
                        );
                        check(&renderer, &data, width, &case);
                    }
                }
            }
        }
    }
}

/// A wider bar never draws smaller labels, or icons where a narrower one had
/// words: each step is crossed once.
#[test]
fn a_wider_bar_never_shows_less_of_the_labels() {
    let _guard = theme::THEME_MODE_LOCK.lock();
    for strip in [TrackInfoDisplay::Off, TrackInfoDisplay::TopBar] {
        for display in [NavDisplayMode::TextOnly, NavDisplayMode::TextAndIcons] {
            for rounded in [false, true] {
                let _look = BarLook::set(display, rounded, strip);
                for (name, mut data) in bars() {
                    let mut before = 0.0;
                    for width in 300_u16..1400 {
                        data.window_width = f32::from(width);
                        let fit = data.tab_fit();
                        let size = if fit.display == display {
                            fit.text_size
                        } else {
                            assert_eq!(fit.display, NavDisplayMode::IconsOnly);
                            0.0
                        };
                        assert!(size >= before, "{name} {display:?} {strip:?} at {width}");
                        before = size;
                    }
                    assert!(before > 0.0, "{name}: words on a wide bar");
                    assert_eq!(before, 14.0, "{name}: at their full size");
                }
            }
        }
    }
}

/// What plays moves no tab: the bitrate is live and changes many times a song,
/// and the bit-perfect status reads Off whenever nothing plays.
#[test]
fn the_song_playing_never_moves_the_tabs() {
    use nokkvi_data::types::player_settings::BitPerfectMode;

    use crate::state::BitPerfectStatus::{Off, Resampled, Unknown, Unverifiable, Verified};
    let _guard = theme::THEME_MODE_LOCK.lock();
    let mut app = home_app();
    app.settings.bit_perfect = BitPerfectMode::Strict;
    assert_eq!(
        app.nav_bar_view_data(1000.0).bit_perfect_mode,
        BitPerfectMode::Strict
    );
    let resampled = Resampled {
        device_rate: 176_400,
    };
    for display in [NavDisplayMode::TextOnly, NavDisplayMode::TextAndIcons] {
        for rounded in [false, true] {
            let _look = BarLook::set(display, rounded, TrackInfoDisplay::TopBar);
            for (name, mut data) in bars() {
                for (mode, statuses) in [
                    (BitPerfectMode::Off, &[Off][..]),
                    (
                        BitPerfectMode::Strict,
                        &[Off, Unknown, Verified, resampled, Unverifiable],
                    ),
                ] {
                    data.bit_perfect_mode = mode;
                    // A song that took room from the tabs would move the width
                    // each of their steps comes at: the widths beside a step
                    // show it, and the ones between are asked now and then.
                    let mut fit_at = |width: u16| {
                        data.window_width = f32::from(width);
                        data.is_playing = false;
                        data.bit_perfect_status = Off;
                        data.tab_fit()
                    };
                    let fits: Vec<_> = (400_u16..1300)
                        .step_by(3)
                        .map(|width| (width, fit_at(width)))
                        .collect();
                    for (at, (width, stopped)) in fits.iter().enumerate() {
                        let beside_a_step = fits[at.saturating_sub(1)..(at + 2).min(fits.len())]
                            .iter()
                            .any(|(_, fit)| fit != stopped);
                        if !beside_a_step && at % 10 != 0 {
                            continue;
                        }
                        data.window_width = f32::from(*width);
                        data.is_playing = true;
                        for status in statuses {
                            data.bit_perfect_status = *status;
                            for (suffix, khz, kbps) in [
                                ("mp3", 44.1, 96),
                                ("flac", 44.1, 1111),
                                ("flac", 176.4, 8888),
                            ] {
                                data.format_suffix = suffix.to_owned();
                                data.sample_rate_khz = khz;
                                data.bitrate_kbps = kbps;
                                assert_eq!(
                                    data.tab_fit(),
                                    *stopped,
                                    "{name} at {width}, {kbps}, {status:?}"
                                );
                            }
                        }
                    }
                }
            }
        }
    }
}

/// The widths (px) the labels' sizes start at as the bar widens, smallest
/// first; the icons' end is the first.
fn steps(data: &NavBarViewData) -> Vec<(f32, u16)> {
    let mut data = data.clone();
    let mut steps: Vec<(f32, u16)> = Vec::new();
    for width in 300_u16..1600 {
        data.window_width = f32::from(width);
        let fit = data.tab_fit();
        if fit.display != NavDisplayMode::IconsOnly
            && steps.last().is_none_or(|(size, _)| *size != fit.text_size)
        {
            steps.push((fit.text_size, width));
        }
    }
    steps
}

/// Words stay as long as they fit: icons are the last resort, after every
/// smaller size.
#[test]
fn the_labels_shrink_before_they_turn_to_icons() {
    let _guard = theme::THEME_MODE_LOCK.lock();
    let bars = bars();
    let (_, plain) = &bars[0];
    for (display, strip) in [
        (NavDisplayMode::TextOnly, TrackInfoDisplay::Off),
        (NavDisplayMode::TextAndIcons, TrackInfoDisplay::Off),
        (NavDisplayMode::TextOnly, TrackInfoDisplay::TopBar),
    ] {
        let _look = BarLook::set(display, false, strip);
        let steps = steps(plain);
        let sizes: Vec<f32> = steps.iter().map(|(size, _)| *size).collect();
        assert_eq!(sizes, [9.0, 10.0, 12.0, 14.0], "{display:?} {strip:?}");
        // Where words start, the longest has the 6 px either side it is
        // promised and hardly more.
        if strip == TrackInfoDisplay::Off {
            let icon = if display == NavDisplayMode::TextAndIcons {
                18.0
            } else {
                0.0
            };
            let cell = bold_width("PLAYLISTS", 9.0) + icon + 12.0 + 1.0;
            // App menu, picker, divider, seven cells, Harbour's.
            let least = 32.0 + 32.0 + 1.0 + 7.0 * cell + 33.0;
            let first = f32::from(steps[0].1);
            assert!((first - least).abs() <= 1.0, "{first} against {least}");
        }
    }
}

/// The song in the bar keeps room of its own beside words, and beside icons
/// the format info shows while there is any for it.
#[tokio::test]
async fn the_tabs_leave_the_song_its_room() {
    let renderer = software_renderer().await;
    let _guard = theme::THEME_MODE_LOCK.lock();
    for display in [NavDisplayMode::TextOnly, NavDisplayMode::TextAndIcons] {
        let _look = BarLook::set(display, false, TrackInfoDisplay::TopBar);
        let (_, mut data) = bars().swap_remove(0);
        data.is_playing = true;
        data.format_suffix = "flac".to_owned();
        data.sample_rate_khz = 44.1;
        data.bitrate_kbps = 1411;
        let mut pads = Vec::new();
        let mut icons_with_format = false;
        for width in widths() {
            data.window_width = width;
            let fit = data.tab_fit();
            if fit.display == NavDisplayMode::IconsOnly {
                icons_with_format |= fit.format_info;
                continue;
            }
            pads.push(fit.padding_x);
            let tree = mount(
                &renderer,
                &mut nav_bar(data.clone()),
                Size::new(width, theme::nav_bar_height()),
            );
            // container > column > ground > row: tabs, song, format.
            let song = &tree.children[0].children[0].children[0].children[1];
            assert!(
                song.size.width >= 119.0,
                "{display:?}: {} px for the song at {width}",
                song.size.width
            );
        }
        assert!(icons_with_format, "{display:?}");
        assert_eq!(pads.iter().max(), Some(&14), "{display:?}");
    }
}

/// Beside a sidebar the Settings page is narrower than the window, and its
/// chips take the size that fits the page.
#[tokio::test]
async fn the_settings_chips_fit_the_page_beside_a_sidebar() {
    use nokkvi_data::types::player_settings::NavLayout;

    use crate::views::settings::chip_text_size;
    /// The tree of the element drawn as `sample` is.
    fn found<'a>(tree: &'a Tree, sample: &Tree) -> Option<&'a Tree> {
        if tree.size == sample.size && tree.children.len() == sample.children.len() {
            return Some(tree);
        }
        tree.children.iter().find_map(|child| found(child, sample))
    }
    let renderer = software_renderer().await;
    let _guard = theme::THEME_MODE_LOCK.lock();
    let layout = theme::nav_layout();
    theme::set_nav_layout(NavLayout::Side);
    let mut app = home_app();
    app.current_view = crate::View::Settings;
    let texts_of = |tree: &Tree| {
        let mut all = Vec::new();
        leaves(tree, Point::ORIGIN, &mut all);
        texts(&all)
            .iter()
            .map(|text| text.height)
            .collect::<Vec<_>>()
    };
    let mut told_apart = 0;
    for width in widths().filter(|width| *width < 1400.0) {
        app.window.width = width;
        let page = app.content_pane_width();
        assert!(page < width);
        told_apart += usize::from(chip_text_size(page) != chip_text_size(width));
        let size = Size::new(page, app.window.height);
        let mut settings = app.page_content(
            app.current_view,
            crate::widgets::base_slot_list_layout::ArtworkBleed::NONE,
        );
        let drawn = mount(&renderer, &mut settings, size);
        let mut strip = app.settings_page.render_narrow_strip(page);
        let strip = mount(&renderer, &mut strip, size);
        let on_page = found(&drawn, &strip).expect("the page has its strip");
        assert_eq!(texts_of(on_page), texts_of(&strip), "{width}");
    }
    assert!(told_apart > 0, "the page's width decides nowhere");
    theme::set_nav_layout(layout);
}

/// The Settings categories over the page, in a window too narrow for their
/// sidebar.
#[tokio::test]
async fn every_settings_chip_holds_its_label() {
    use crate::views::settings::{SettingsTab, chip_text_size};
    let renderer = software_renderer().await;
    let _guard = theme::THEME_MODE_LOCK.lock();
    let mut app = home_app();
    // Every size is used on the way down, and icons after the last.
    let mut sizes: Vec<Option<f32>> = (400_u16..1400)
        .map(|width| chip_text_size(f32::from(width)))
        .collect();
    sizes.dedup();
    assert_eq!(
        sizes,
        [None, Some(9.0), Some(10.0), Some(12.0), Some(14.0)],
        "each step once"
    );
    for width in widths().filter(|width| *width < 1400.0) {
        let size = chip_text_size(width);
        for current in 0..SettingsTab::ALL.len() {
            app.settings_page.sidebar_slot_list.viewport_offset = current;
            let mut strip = app.settings_page.render_narrow_strip(width);
            let tree = mount(&renderer, &mut strip, Size::new(width, 56.0));
            let mut all = Vec::new();
            leaves(&tree, Point::ORIGIN, &mut all);
            let drawn = texts(&all);
            let Some(size) = size else {
                assert!(drawn.is_empty(), "icons alone at {width}");
                continue;
            };
            assert_eq!(drawn.len(), SettingsTab::ALL.len());
            for (at, (tab, drawn)) in SettingsTab::ALL.iter().zip(&drawn).enumerate() {
                let weight = if at == current {
                    Weight::Bold
                } else {
                    Weight::Medium
                };
                let face = TextFace::new(size, theme::weighted_ui_font(weight));
                let needs = text_width(tab.label(), face);
                assert!(
                    drawn.width > needs - 1.0,
                    "{} needs {needs} px at {width} and has {}",
                    tab.label(),
                    drawn.width
                );
            }
        }
    }
}

/// The badge names the app that holds the device ("RESAMPLED→48k · Zen"),
/// wider than any other, and goes whenever playback stops: the tabs stay.
#[test]
fn an_app_holding_the_device_never_moves_the_tabs() {
    use nokkvi_data::types::player_settings::BitPerfectMode;

    use crate::state::BitPerfectStatus;
    let _guard = theme::THEME_MODE_LOCK.lock();
    let _look = BarLook::set(
        NavDisplayMode::TextAndIcons,
        false,
        TrackInfoDisplay::TopBar,
    );
    let mut app = home_app();
    app.settings.nav_one_strip = false;
    app.settings.bit_perfect = BitPerfectMode::Strict;
    let mut data = app.nav_bar_view_data_on(864.0, NavLine::TwoStrips);
    let mut moved = Vec::new();
    for width in 640_u16..1500 {
        data.window_width = f32::from(width);
        data.is_playing = false;
        data.bit_perfect_status = BitPerfectStatus::Off;
        data.bit_perfect_holder = None;
        let stopped = data.tab_fit();
        data.is_playing = true;
        data.format_suffix = "flac".to_owned();
        data.sample_rate_khz = 44.1;
        data.bitrate_kbps = 1411;
        data.bit_perfect_status = BitPerfectStatus::Resampled {
            device_rate: 48_000,
        };
        data.bit_perfect_holder = Some("Chromium".to_owned());
        let playing = data.tab_fit();
        if (playing.display, playing.text_size, playing.padding_x)
            != (stopped.display, stopped.text_size, stopped.padding_x)
        {
            moved.push((width, stopped, playing));
        }
    }
    assert!(
        moved.is_empty(),
        "{} widths, first {:?}",
        moved.len(),
        moved.first()
    );
}

/// A settings row's chips keep their words in a narrow window: they wrap, and
/// the row grows. Visible Tabs lost its last badges off the row's end, so a
/// hidden Harbour could not be brought back there.
#[tokio::test]
async fn every_settings_badge_is_whole_in_a_narrow_window() {
    use crate::views::settings::{
        SettingsTab,
        items::SettingsEntry,
        rendering::{DetailRowState, render_detail_row},
    };
    let renderer = software_renderer().await;
    let _guard = theme::THEME_MODE_LOCK.lock();
    let mut app = home_app();
    app.current_view = crate::View::Settings;
    let mut cut = Vec::new();
    for tab in SettingsTab::ALL {
        app.settings_page.active_category = *tab;
        app.settings_page.config_dirty = true;
        app.refresh_settings_entries_if_dirty();
        for entry in &app.settings_page.cached_entries {
            let SettingsEntry::Item(item) = entry else {
                continue;
            };
            // The words of the row in `width` px, each its own size.
            let words = |width: f32| {
                let state = DetailRowState {
                    is_focused: true,
                    is_editing: false,
                    is_capturing: false,
                    hex_input: "",
                    number_box: None,
                    held_slider: None,
                    toggle_cursor: None,
                    conflict_text: None,
                    match_spans: None,
                };
                let mut row = render_detail_row(item, 0, state);
                let tree = mount(&renderer, &mut row, Size::new(width, 2000.0));
                let mut found = Vec::new();
                leaves(&tree, Point::ORIGIN, &mut found);
                texts(&found)
            };
            let whole = words(3000.0);
            for width in [560.0, 700.0, 800.0, 1000.0] {
                let drawn = words(width);
                let same = drawn.len() == whole.len()
                    && drawn.iter().zip(&whole).all(|(drawn, whole)| {
                        drawn.size() == whole.size() && drawn.x + drawn.width <= width - 28.0
                    });
                if !same {
                    cut.push(format!("{} at {width}", item.label));
                }
            }
        }
    }
    assert!(cut.is_empty(), "{} cut: {cut:#?}", cut.len());
}

/// A number's row keeps both its step buttons in a narrow window: the slider
/// gives up the room. It was laid out first, and the last button got none.
#[tokio::test]
async fn a_settings_number_keeps_both_its_buttons_in_a_narrow_window() {
    use crate::views::settings::{
        SettingsTab,
        items::SettingsEntry,
        rendering::{DetailRowState, render_detail_row},
    };
    const BUTTON: Size = Size::new(22.0, 22.0);
    fn sized(tree: &Tree, origin: Point, out: &mut Vec<Rectangle>) {
        let here = origin + tree.translation;
        if tree.size == BUTTON && tree.children.iter().all(|child| child.size != BUTTON) {
            out.push(Rectangle::new(here, tree.size));
        }
        for child in &tree.children {
            sized(child, here, out);
        }
    }
    let renderer = software_renderer().await;
    let _guard = theme::THEME_MODE_LOCK.lock();
    let mut app = home_app();
    app.current_view = crate::View::Settings;
    let (mut numbers, mut cut) = (0, Vec::new());
    for tab in SettingsTab::ALL {
        app.settings_page.active_category = *tab;
        app.settings_page.config_dirty = true;
        app.refresh_settings_entries_if_dirty();
        for entry in &app.settings_page.cached_entries {
            let SettingsEntry::Item(item) = entry else {
                continue;
            };
            if !item.value.is_incrementable() {
                continue;
            }
            numbers += 1;
            for width in [520.0, 560.0, 620.0, 800.0, 1200.0] {
                let state = DetailRowState {
                    is_focused: true,
                    is_editing: false,
                    is_capturing: false,
                    hex_input: "",
                    number_box: None,
                    held_slider: None,
                    toggle_cursor: None,
                    conflict_text: None,
                    match_spans: None,
                };
                let mut row = render_detail_row(item, 0, state);
                let tree = mount(&renderer, &mut row, Size::new(width, 2000.0));
                let mut buttons = Vec::new();
                sized(&tree, Point::ORIGIN, &mut buttons);
                let whole = buttons.len() == 2
                    && buttons[0].x + buttons[0].width < buttons[1].x
                    && (buttons[0].y - buttons[1].y).abs() < 1.0
                    && buttons[1].x + buttons[1].width <= width - 28.0;
                if !whole {
                    cut.push(format!("{} at {width}: {buttons:?}", item.label));
                }
            }
        }
    }
    assert!(numbers > 20, "{numbers} number rows");
    assert!(
        cut.is_empty(),
        "{} cut: {:#?}",
        cut.len(),
        &cut[..cut.len().min(6)]
    );
}

// ============================================================================
// The sidebar: the same rule, turned on its side
// ============================================================================

/// The sidebars [`every_sidebar_label_is_inside_its_cell`] draws, by name.
fn sidebars() -> Vec<(&'static str, SideNavBarData)> {
    let sidebar = |set: fn(&mut Nokkvi)| {
        let mut app = home_app();
        set(&mut app);
        app.side_nav_view_data(false)
    };
    let with = |set: fn(&mut SideNavBarData)| {
        let mut data = sidebar(|_| {});
        set(&mut data);
        data
    };
    vec![
        ("every item", sidebar(|_| {})),
        (
            "the library picker",
            with(|data| (data.library_count, data.active_library_count) = (3, 3)),
        ),
        (
            "Settings and an edit",
            with(|data| (data.settings_open, data.editor_session_active) = (true, true)),
        ),
        (
            "the menu at the end",
            sidebar(|app| app.settings.nav_menu_at_end = true),
        ),
        (
            "the menu at the end, the picker at the top",
            with(|data| {
                data.menu_at_end = true;
                (data.library_count, data.active_library_count) = (3, 3);
            }),
        ),
        (
            "three tabs, no Harbour",
            sidebar(|app| {
                app.settings.nav_hidden_items = ["queue", "albums", "artists", "songs", "harbour"]
                    .map(str::to_owned)
                    .to_vec();
            }),
        ),
    ]
}

/// What the labels of the sidebar's cells are drawn on, top to bottom.
fn sideways_labels(tree: &Tree) -> Vec<Rectangle> {
    struct Blank;
    impl canvas::Program<NavBarMessage> for Blank {
        type State = ();
        fn draw(
            &self,
            _state: &(),
            _renderer: &iced::Renderer,
            _theme: &iced::Theme,
            _bounds: Rectangle,
            _cursor: iced::mouse::Cursor,
        ) -> Vec<canvas::Geometry> {
            Vec::new()
        }
    }
    let blank = canvas(Blank);
    let tag = Tree::new::<NavBarMessage, iced::Theme, iced::Renderer>(&blank).tag;
    let mut found = Vec::new();
    leaves(tree, Point::ORIGIN, &mut found);
    found
        .iter()
        .filter(|leaf| leaf.tag == tag)
        .map(|leaf| leaf.at)
        .collect()
}

/// A sideways label longer than its cell was cut at both ends and ran under
/// its icon ("LAYLIST" at 620 px). At every height each fits, with the least
/// padding at both ends; where none does the cells are icons.
#[tokio::test]
async fn every_sidebar_label_is_inside_its_cell() {
    let renderer = software_renderer().await;
    let _guard = theme::THEME_MODE_LOCK.lock();
    for display in [NavDisplayMode::TextOnly, NavDisplayMode::TextAndIcons] {
        for rounded in [false, true] {
            let _look = BarLook::set(display, rounded, TrackInfoDisplay::Off);
            for (name, data) in sidebars() {
                let labels: Vec<&str> = data
                    .items
                    .iter()
                    .filter(|item| **item != NavFocus::Harbour)
                    .map(|item| item.tab().0)
                    .chain(data.settings_open.then_some("Settings"))
                    .chain(data.editor_session_active.then_some("Editing"))
                    .collect();
                let mut sizes = Vec::new();
                for height in (120_u16..1200).step_by(13).map(f32::from) {
                    let case = format!("{name}, {display:?}, rounded {rounded}, {height} px");
                    let fit = data.fit(height);
                    let mut bar = sidebar(&data, height);
                    let size = Size::new(side_nav_total_width(), height);
                    let tree = mount(&renderer, &mut bar, size);
                    let drawn = sideways_labels(&tree);
                    if fit.display == NavDisplayMode::IconsOnly {
                        assert!(drawn.is_empty(), "{case}");
                        sizes.push(0.0);
                        continue;
                    }
                    assert_eq!(drawn.len(), labels.len(), "{case}");
                    for (label, at) in labels.iter().zip(drawn) {
                        let needs = bold_width(&label.to_uppercase(), fit.text_size) + 12.0;
                        assert!(
                            needs <= at.height + 1.01,
                            "{case}: {label} needs {needs}, has {}",
                            at.height
                        );
                    }
                    sizes.push(fit.text_size);
                }
                // Taller is never smaller, a tall one is as it always was, and
                // the smaller sizes come before the icons.
                assert!(sizes.is_sorted(), "{name}: {sizes:?}");
                assert_eq!(sizes.last(), Some(&12.0), "{name}");
                assert!(
                    sizes.contains(&10.0) && sizes.contains(&0.0),
                    "{name}: {sizes:?}"
                );
            }
        }
    }
}

/// The room the labels are measured against is the room the cells get
/// (`LaneShare`), or a label would shrink too soon or too late.
#[tokio::test]
async fn the_sidebar_counts_the_cells_it_lays_out() {
    let renderer = software_renderer().await;
    let _guard = theme::THEME_MODE_LOCK.lock();
    for rounded in [false, true] {
        let _look = BarLook::set(NavDisplayMode::TextOnly, rounded, TrackInfoDisplay::Off);
        for (name, data) in sidebars() {
            for height in [700.0, 871.0, 1100.0] {
                let mut bar = sidebar(&data, height);
                let size = Size::new(side_nav_total_width(), height);
                let tree = mount(&renderer, &mut bar, size);
                let least = sideways_labels(&tree)
                    .iter()
                    .map(|at| at.height)
                    .fold(f32::INFINITY, f32::min);
                let counted = data.label_cell(height, NavDisplayMode::TextOnly);
                assert!(
                    (counted - least).abs() < 1.01,
                    "{name}, rounded {rounded}, {height} px: counted {counted}, laid out {least}"
                );
            }
        }
    }
}

// ============================================================================
// A drag past the bar's other cells
// ============================================================================

/// A tab dragged on over the app menu's button opened its "Menu" tooltip and
/// lit it: the button is beside the strip, whose own guard covers its tabs.
/// Each event is handed over as the window's runtime does: what an overlay
/// claims the pointer from gets no cursor.
#[tokio::test]
async fn a_tab_dragged_over_the_app_menu_opens_no_tooltip() {
    use iced::{
        Event, Vector,
        advanced::{
            Layout, Shell, Widget as _, overlay,
            shell::{Bus, Waker},
        },
        mouse::{self, Button, Cursor, Interaction},
        window,
    };
    static HEADLESS: window::Headless = window::Headless;
    let renderer = software_renderer().await;
    let _guard = theme::THEME_MODE_LOCK.lock();
    let _look = BarLook::set(NavDisplayMode::TextAndIcons, false, TrackInfoDisplay::Off);
    let window = Size::new(1000.0, 600.0);
    let mut bar = nav_bar(home_app().nav_bar_view_data_on(window.width, NavLine::TwoStrips));
    let size = Size::new(window.width, theme::nav_bar_height());
    let mut tree = mount(&renderer, &mut bar, size);
    let laid_out = Layout::new(tree.size);
    let viewport = Rectangle::with_size(size);
    let mut bus = Bus::new();

    // Whether a tooltip is open once `event` landed, with what claims the
    // pointer over the bar.
    let mut give = |event: Event, at: Point| {
        let at = Cursor::Available(at);
        let mut claimed = |tree: &mut Tree| {
            let shown = bar.overlay(tree, laid_out, &renderer, &viewport, Vector::ZERO, window);
            let count = shown.len();
            let claim = overlay::Group::new(shown).mouse_interaction(at, &renderer);
            (count, claim)
        };
        let cursor = match claimed(&mut tree) {
            (_, Interaction::None) => at,
            _ => at.levitate(),
        };
        let mut shell = Shell::new(&HEADLESS, Waker::noop(), &mut bus);
        bar.update(
            &mut tree, &event, laid_out, cursor, &renderer, &mut shell, &viewport,
        );
        let shown = bar.overlay(
            &mut tree,
            laid_out,
            &renderer,
            &viewport,
            Vector::ZERO,
            window,
        );
        shown
            .iter()
            .filter(|overlay| {
                overlay.as_overlay().mouse_interaction(at, &renderer) == Interaction::None
            })
            .count()
    };
    let redraw = || Event::Window(window::Event::RedrawRequested(iced::time::Instant::now()));
    let moved = |position| Event::Mouse(mouse::Event::CursorMoved { position });
    let (ship, albums) = (Point::new(12.0, 15.0), Point::new(230.0, 15.0));

    give(moved(ship), ship);
    assert_eq!(give(redraw(), ship), 1, "at rest the button names itself");
    give(moved(albums), albums);
    assert_eq!(give(redraw(), albums), 0);
    give(
        Event::Mouse(mouse::Event::ButtonPressed(Button::Left)),
        albums,
    );
    give(moved(Point::new(180.0, 15.0)), Point::new(180.0, 15.0));
    give(moved(ship), ship);
    assert_eq!(give(redraw(), ship), 0, "a tooltip under a dragged tab");
    give(
        Event::Mouse(mouse::Event::ButtonReleased(Button::Left)),
        ship,
    );
    assert_eq!(
        give(redraw(), ship),
        1,
        "and names itself again after the drop"
    );
    let sent: Vec<_> = bus.drain().map(|(message, _)| message).collect();
    assert!(
        matches!(sent[..], [NavBarMessage::MoveItem { to: 0, .. }]),
        "{sent:?}"
    );
}

#[test]
fn a_hidden_nav_item_is_saved() {
    use crate::widgets::nav_bar::NavItem;
    let mut session = crate::test_session::Session::start();
    let was = session.saved().nav_hidden_items;
    session.run(|app| {
        app.set_nav_item_hidden(NavItem::Harbour, true);
        iced::Task::none()
    });
    let now = session.app.settings.nav_hidden_items.clone();
    assert_ne!(now, was, "precondition: it was shown");
    session.until("the hidden item is saved", |s| {
        s.saved().nav_hidden_items == now
    });
}

#[test]
fn a_dragged_tabs_new_place_is_saved() {
    use crate::app_message::{Message, NavigationMessage};
    let mut session = crate::test_session::Session::start();
    let was = session.saved().nav_tab_order;
    let item = session.app.nav_items()[0];
    let moved = NavigationMessage::MoveNavItem { item, to: 2 };
    session.send(Message::Navigation(moved));
    let now = session.app.settings.nav_tab_order.clone();
    assert_ne!(now, was, "precondition: it moved");
    session.until("the new order is saved", |s| s.saved().nav_tab_order == now);
}
