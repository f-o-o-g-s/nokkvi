//! The Queue's two sets of columns (Slots' own, and the one List and Albums
//! share), the artist among the second, and the columns menu that sets them
//! with Row Height over it.

use iced::Size;
use nokkvi_data::types::{
    list_columns::{ListColumn as _, QueueListColumn, QueueListColumns},
    name_set::{NameSet, Named as _},
    player_settings::{ListRowHeight, ListSpacing, QueueLayout},
};

use crate::{
    Nokkvi, View,
    app_message::{Message, OpenMenu},
    test_helpers::*,
    views::{
        QueueMessage,
        queue::{QueueColumn, QueueColumnVisibility},
    },
    widgets::{
        base_slot_list_layout::ArtworkBleed,
        checkbox_dropdown::MenuRows,
        view_header::{HeaderButton, ToolbarRoom},
    },
};

const LISTS: [QueueLayout; 2] = [QueueLayout::List, QueueLayout::Albums];

/// Six songs: an album of four, then two on their own.
fn app_with(layout: QueueLayout) -> Nokkvi {
    let mut app = home_app();
    app.current_view = View::Queue;
    app.window.width = 700.0;
    app.window.height = 600.0;
    app.settings.queue_layout = layout;
    let songs: Vec<_> = (0..6)
        .map(|i: usize| {
            let album = i.saturating_sub(3);
            let mut song = make_queue_song(
                &format!("s{i}"),
                &format!("Song {i}"),
                "Artist",
                &format!("Album {album}"),
            );
            song.album_id = format!("a{album}");
            song.album_artist = Some("The Band".to_string());
            song.entry_id = 1000 + i as u64;
            song
        })
        .collect();
    app.library.queue_songs = songs.into();
    app.resync_slot_counts();
    app
}

fn send(app: &mut Nokkvi, message: QueueMessage) {
    let _ = app.update(Message::Queue(message));
}

fn shown(app: &Nokkvi, layout: QueueLayout) -> (QueueColumnVisibility, bool) {
    let shown = app.queue_page.columns_in(layout);
    (shown.columns, shown.artist)
}

/// The menu's rows as the toolbar would draw them: the choices (title, label,
/// picked), the title over the ticks, and the ticks.
type Menu = (
    Vec<(&'static str, Vec<(&'static str, bool)>)>,
    Option<&'static str>,
    Vec<(&'static str, bool)>,
);

fn menu(app: &Nokkvi) -> Menu {
    let chrome = app.queue_chrome_inputs();
    let rows = app.filter_queue_songs();
    let data = app.queue_toolbar_data(ToolbarRoom::header(700.0, false), &rows, &chrome);
    let config = app.queue_page.toolbar_config(&data);
    let menu = config
        .buttons
        .into_iter()
        .find_map(|button| match button {
            HeaderButton::Menu(menu) if menu.label == "Show/hide columns" => Some(menu),
            _ => None,
        })
        .expect("the columns menu");
    let ticks = |checks: Vec<(QueueMessage, &'static str, bool)>| {
        checks
            .into_iter()
            .map(|(_, label, on)| (label, on))
            .collect()
    };
    match menu.rows {
        MenuRows::Checks(checks) => (vec![], None, ticks(checks)),
        MenuRows::ChoicesAndChecks {
            choices,
            group,
            checks,
        } => (
            (choices.into_iter())
                .map(|choice| {
                    let options = choice.options.into_iter();
                    let options =
                        options.map(|(_, label, on)| (super::library_lists::fixed(label), on));
                    (choice.title, options.collect())
                })
                .collect(),
            Some(group),
            (checks.into_iter())
                .map(|check| (check.label, check.checked))
                .collect(),
        ),
        MenuRows::Actions(_) | MenuRows::Month { .. } => panic!("no columns menu"),
    }
}

/// List and Albums show what Slots shows and the artist, whatever is ticked in
/// Slots, until the first tick of their own; Slots never follows them.
#[test]
fn list_and_albums_share_columns_that_leave_slots_alone() {
    let mut app = app_with(QueueLayout::List);
    let slots = QueueColumnVisibility::default();
    for layout in QueueLayout::ALL {
        assert_eq!(shown(&app, layout), (slots, true), "{layout:?}");
    }

    send(
        &mut app,
        QueueMessage::ToggleColumnVisible(QueueColumn::Plays),
    );
    let slots = QueueColumnVisibility {
        plays: true,
        ..slots
    };
    for layout in QueueLayout::ALL {
        assert_eq!(shown(&app, layout), (slots, true), "{layout:?} follows");
    }

    send(
        &mut app,
        QueueMessage::ToggleListColumn(QueueListColumn::Artist),
    );
    send(
        &mut app,
        QueueMessage::ToggleListColumn(QueueListColumn::Stars),
    );
    send(
        &mut app,
        QueueMessage::ToggleColumnVisible(QueueColumn::Love),
    );
    let list = QueueColumnVisibility {
        stars: false,
        ..slots
    };
    for layout in LISTS {
        assert_eq!(shown(&app, layout), (list, false), "{layout:?}");
    }
    let slots = QueueColumnVisibility {
        love: false,
        ..slots
    };
    assert_eq!(shown(&app, QueueLayout::Slots), (slots, true));
}

/// Every tick of the list flips its own column there and back, and nothing
/// else.
#[test]
fn each_list_tick_flips_its_own_column() {
    for &column in QueueListColumn::ALL {
        let mut app = app_with(QueueLayout::Albums);
        let on = |app: &Nokkvi| {
            let (_, _, ticks) = menu(app);
            ticks
        };
        let before = on(&app);
        send(&mut app, QueueMessage::ToggleListColumn(column));
        let changed: Vec<_> = before
            .iter()
            .zip(on(&app))
            .filter(|(was, is)| **was != *is)
            .map(|(was, _)| was.0)
            .collect();
        assert_eq!(changed, [column.label()]);
        send(&mut app, QueueMessage::ToggleListColumn(column));
        assert_eq!(on(&app), before, "{column:?}");
    }
}

/// In Slots the menu is the nine ticks it always was. In List and Albums the
/// Row Height and Spacing of every list stand over the ten ticks those two
/// share.
#[test]
fn the_columns_menu_belongs_to_the_layout_on_screen() {
    let slots = QueueColumnVisibility::default();
    let nine: Vec<_> = slots
        .dropdown_entries()
        .into_iter()
        .map(|(_, label, on)| (label, on))
        .collect();
    assert_eq!(
        menu(&app_with(QueueLayout::Slots)),
        (vec![], None, nine.clone())
    );

    // The same names in the same order, the artist after the stars.
    let mut ten = nine;
    ten.insert(4, ("Artist", true));
    for layout in LISTS {
        let mut app = app_with(layout);
        for (height, picks) in [
            (ListRowHeight::TwoLines, [false, true]),
            (ListRowHeight::OneLine, [true, false]),
        ] {
            app.settings.list_row_height = height;
            let heights = vec![("One Line", picks[0]), ("Two Lines", picks[1])];
            let spacings = vec![("Tight", true), ("Medium", false), ("Roomy", false)];
            assert_eq!(
                menu(&app),
                (
                    vec![
                        ("Row Height in Every List", heights),
                        ("Spacing in Every List", spacings)
                    ],
                    Some("Columns in List and Albums"),
                    ten.clone()
                ),
                "{layout:?} {height:?}"
            );
        }
    }
}

/// A tick, a Row Height and a Spacing leave the menu open, and the Settings row
/// that shows the choice is built again on the next visit.
#[test]
fn the_columns_menu_stays_open_on_a_pick() {
    let mut app = app_with(QueueLayout::List);
    let open = OpenMenu::CheckboxDropdown {
        view: View::Queue,
        trigger_bounds: iced::Rectangle::default(),
    };
    for (message, choice) in [
        (
            QueueMessage::ToggleListColumn(QueueListColumn::Artist),
            false,
        ),
        (QueueMessage::SetRowHeight(ListRowHeight::OneLine), true),
        (QueueMessage::SetSpacing(ListSpacing::Roomy), true),
    ] {
        app.open_menu = Some(open.clone());
        app.settings_page.config_dirty = false;
        send(&mut app, message);
        assert_eq!(app.open_menu, Some(open.clone()));
        assert_eq!(app.settings_page.config_dirty, choice);
    }
}

/// The select-all bar stands over the layout whose Select column is ticked.
#[test]
fn the_select_all_bar_follows_the_layouts_own_columns() {
    let mut app = app_with(QueueLayout::List);
    send(
        &mut app,
        QueueMessage::ToggleListColumn(QueueListColumn::Select),
    );
    for (layout, bar) in [
        (QueueLayout::Slots, false),
        (QueueLayout::List, true),
        (QueueLayout::Albums, true),
    ] {
        app.settings.queue_layout = layout;
        assert_eq!(app.queue_chrome_inputs().select_visible, bar, "{layout:?}");
    }
}

/// A settings load brings the list's columns and the height with the rest.
#[test]
fn a_settings_load_brings_the_lists_columns() {
    let _guard = crate::theme::THEME_MODE_LOCK.lock();
    let own = QueueListColumns::Own(NameSet(vec!["stars".to_string()]));
    let settings = nokkvi_data::types::player_settings::LivePlayerSettings {
        queue_list_columns: own.clone(),
        list_row_height: ListRowHeight::OneLine,
        ..nokkvi_data::services::settings_tables::shipped_live_settings()
    };
    let mut loaded = test_app();
    let _ = loaded.handle_player_settings_loaded(settings.clone());
    let mut launched = test_app();
    launched.start_on_saved_look(&settings);
    for app in [loaded, launched] {
        assert_eq!(app.queue_page.list_columns, own);
        assert_eq!(app.settings.list_row_height, ListRowHeight::OneLine);
    }
}

/// The Queue's rows as drawn in `layout`, with `change` made to every song.
fn drawn(
    renderer: &mut iced::Renderer,
    layout: QueueLayout,
    artist: bool,
    change: impl Fn(&mut nokkvi_data::backend::queue::QueueSongUIViewData),
) -> Vec<u8> {
    let mut app = app_with(layout);
    if !artist {
        send(
            &mut app,
            QueueMessage::ToggleListColumn(QueueListColumn::Artist),
        );
    }
    drawn_by(renderer, app, 700, change)
}

/// The rows `app` draws in a queue `width` px wide, with `change` made to
/// every song.
fn drawn_by(
    renderer: &mut iced::Renderer,
    mut app: Nokkvi,
    width: u32,
    change: impl Fn(&mut nokkvi_data::backend::queue::QueueSongUIViewData),
) -> Vec<u8> {
    let mut songs = app.library.queue_songs.to_vec();
    songs.iter_mut().for_each(change);
    app.library.queue_songs = songs.into();
    app.window.width = width as f32;
    app.resync_slot_counts();
    let view = app
        .queue_page
        .view(app.build_queue_view_data(ArtworkBleed::NONE), None);
    picture(renderer, view, Size::new(width, 500))
}

/// How many px across two pictures `width` px wide differ.
fn changed_across(width: u32, a: &[u8], b: &[u8]) -> u32 {
    let changed: Vec<u32> = (0_u32..)
        .zip(a.as_chunks::<4>().0.iter().zip(b.as_chunks::<4>().0))
        .filter(|(_, (a, b))| a != b)
        .map(|(at, _)| at % width)
        .collect();
    let edges = changed.iter().min().zip(changed.iter().max());
    edges.map_or(0, |(left, right)| right - left + 1)
}

/// Large letters in a narrow list cut a title, never a time, a heart or the
/// figures of a play count: "4:…" says nothing.
#[tokio::test]
async fn a_narrow_two_line_row_cuts_no_figures() {
    use nokkvi_data::types::player_settings::SlotRowHeight;
    let mut renderer = software_renderer().await;
    let _sizes = crate::theme::THEME_MODE_LOCK.lock();
    let prior = crate::theme::slot_row_height_variant();
    let mut cut = Vec::new();
    for (density, plays) in [
        (SlotRowHeight::Comfortable, true),
        (SlotRowHeight::Spacious, false),
    ] {
        crate::theme::set_slot_row_height(density);
        for layout in QueueLayout::ALL {
            let mut row = |width: u32, time: &str, count: u32, loved: bool| {
                let mut app = app_with(layout);
                app.queue_page.column_visibility.plays = plays;
                drawn_by(&mut renderer, app, width, |song| {
                    song.duration = time.to_string();
                    song.play_count = Some(count);
                    song.starred = loved;
                })
            };
            let whole = {
                let (plain, loved) = (row(1000, "12:41", 23, false), row(1000, "12:41", 23, true));
                changed_across(1000, &plain, &loved)
            };
            for width in [330, 516] {
                let first = row(width, "12:41", 23, false);
                let heart = changed_across(width, &first, &row(width, "12:41", 23, true));
                for (what, is_cut) in [
                    ("heart", heart + 1 < whole),
                    ("time", first == row(width, "12:47", 23, false)),
                    ("plays", plays && first == row(width, "12:41", 28, false)),
                ] {
                    if is_cut {
                        cut.push(format!("{what}: {density:?} {layout:?} {width}"));
                    }
                }
            }
        }
    }
    crate::theme::set_slot_row_height(prior);
    assert!(cut.is_empty(), "{cut:#?}");
}

/// The figures give way before the title is one letter, also where the index
/// and the album take their share of a narrow row.
#[tokio::test]
async fn a_narrow_row_with_every_column_still_names_its_song() {
    use nokkvi_data::types::player_settings::SlotRowHeight;
    let mut renderer = software_renderer().await;
    let _sizes = crate::theme::THEME_MODE_LOCK.lock();
    let prior = crate::theme::slot_row_height_variant();
    crate::theme::set_slot_row_height(SlotRowHeight::Compact);
    let mut cut = Vec::new();
    for layout in QueueLayout::ALL {
        for width in [250, 260, 270, 280, 290, 300] {
            let mut by = |title: &str| {
                let mut app = app_with(layout);
                let ticks = &mut app.queue_page.column_visibility;
                (ticks.index, ticks.album, ticks.genre, ticks.plays) = (true, true, true, true);
                drawn_by(&mut renderer, app, width, |song| {
                    song.title = title.to_string();
                    song.duration = "12:41".to_string();
                    song.play_count = Some(23);
                })
            };
            if by("Moon over water") == by("Main over water") {
                cut.push((layout, width));
            }
        }
    }
    crate::theme::set_slot_row_height(prior);
    assert!(cut.is_empty(), "one letter of a title: {cut:?}");
}

/// A rounded row is a card inset in its cell, and its columns are those of the
/// card's width: the title keeps its least room there too.
#[tokio::test]
async fn a_rounded_row_counts_its_card_not_its_cell() {
    use nokkvi_data::types::player_settings::RoundedMode;

    use crate::{
        views::one_line_row::{RowSizes, SongCell, SongFigures, queue_song_columns},
        widgets::slot_list::{SlotListRowMetrics, slot_card_padding},
    };
    let mut renderer = software_renderer().await;
    let _sizes = crate::theme::THEME_MODE_LOCK.lock();
    let prior = crate::theme::rounded_mode();
    let list = || {
        let mut app = app_with(QueueLayout::List);
        app.settings.list_row_height = ListRowHeight::OneLine;
        app.queue_page.column_visibility.genre = true;
        app.resync_slot_counts();
        app
    };
    let least = |has_room: &mut dyn FnMut(u32) -> bool| {
        let (mut without, mut with) = (330, 1000);
        assert!(!has_room(without) && has_room(with));
        while with - without > 1 {
            let width = u32::midpoint(without, with);
            if has_room(width) {
                with = width;
            } else {
                without = width;
            }
        }
        with
    };
    // How much wider than the row's own columns the window is, both at the
    // least that has the genre.
    let mut around = |mode: RoundedMode| {
        crate::theme::set_rounded_mode(mode);
        let drawn_at = least(&mut |width| {
            let mut by = |genre: &str| {
                drawn_by(&mut renderer, list(), width, |song| {
                    song.genre = genre.to_string();
                })
            };
            by("Techno") != by("Ambient")
        });
        let app = list();
        let view = app.queue_page.common.slot_list.list().expect("a list");
        let layout = view.viewport().layout();
        let card = slot_card_padding();
        let metrics = SlotListRowMetrics::from_row(layout.metrics().letters - card.y());
        let sizes = RowSizes::new(layout.metrics().song, &metrics, card.x() > 0.0);
        let figures = SongFigures::of(layout, layout.item_count(), &sizes);
        let ticked = app.queue_page.column_visibility;
        let row = least(&mut |width| {
            queue_song_columns(width as f32, &sizes, &figures, &ticked, None)
                .width_of(SongCell::Genre)
                .is_some()
        });
        (drawn_at - row, card.x() as u32)
    };
    let (flat, _) = around(RoundedMode::Off);
    let (rounded, inset) = around(RoundedMode::On);
    crate::theme::set_rounded_mode(prior);
    assert!(inset > 0);
    assert_eq!(rounded, flat + inset);
}

/// Off is off everywhere a song names its artist: a lone song, a song under a
/// header with an artist of its own, a row of List. Slots names it regardless.
#[tokio::test]
async fn an_artist_ticked_off_is_drawn_nowhere() {
    let mut renderer = software_renderer().await;
    let _sizes = crate::theme::THEME_MODE_LOCK.lock();
    for layout in QueueLayout::ALL {
        for ticked in [true, false] {
            let mut by = |artist: &str| {
                drawn(&mut renderer, layout, ticked, |song| {
                    song.artist = artist.to_string();
                })
            };
            let names_it = by("Somebody") != by("Another One");
            let expected = ticked || layout == QueueLayout::Slots;
            assert_eq!(names_it, expected, "{layout:?}, ticked {ticked}");
        }
    }
}

/// Autoplay's mark has a place in every row, the artist shown or not, also
/// after a title longer than its row.
#[tokio::test]
async fn autoplays_mark_shows_without_the_artist() {
    let mut renderer = software_renderer().await;
    let _sizes = crate::theme::THEME_MODE_LOCK.lock();
    for layout in QueueLayout::ALL {
        for ticked in [true, false] {
            for title in ["Short", &"A title that runs past its row ".repeat(9)] {
                let mut with = |autoplay: bool| {
                    drawn(&mut renderer, layout, ticked, |song| {
                        song.title = title.to_string();
                        song.autoplay = autoplay;
                    })
                };
                assert!(with(true) != with(false), "{layout:?}, {ticked}, {title}");
            }
        }
    }
}
