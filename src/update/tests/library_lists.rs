//! The library views as lists: the setting that says which are, the toolbar
//! button and menu that change it and what every list shares.

use nokkvi_data::types::{
    library_lists::LibraryList,
    list_columns::{ListColumn as _, SimilarListColumn, SongsListColumn},
    name_set::{NameSet, Named as _},
    player_settings::{ListRowHeight, ListSpacing, QueueLayout},
};

use crate::{
    Nokkvi, View,
    app_message::{Message, OpenMenu, PlaybackMessage},
    test_helpers::{FullToolbar, test_app},
    views::{
        self, SettingsMessage, ToolbarData,
        list_menu::ListMenuMessage,
        settings::{
            SettingsTab,
            items::{SettingValue, SettingsEntry},
        },
    },
    widgets::{
        checkbox_dropdown::MenuRows,
        view_header::{HeaderButton, SortMode, ToolbarRoom},
    },
};

/// The views whose list has columns, a layout button and a menu.
const WITH_COLUMNS: [LibraryList; 5] = [
    LibraryList::Albums,
    LibraryList::Artists,
    LibraryList::Songs,
    LibraryList::Genres,
    LibraryList::Playlists,
];

/// A menu's rows as they are drawn: the choices (title, each label and whether
/// it is picked), the title over the ticks, and the ticks with why one is dim.
#[derive(Debug, Default, PartialEq)]
struct Shown {
    layout: Option<QueueLayout>,
    menu: Option<&'static str>,
    choices: Vec<(&'static str, Vec<(&'static str, bool)>)>,
    group: Option<&'static str>,
    ticks: Vec<(&'static str, bool, Option<&'static str>)>,
}

/// These menus' own labels are written in the code.
pub(super) fn fixed(label: std::borrow::Cow<'static, str>) -> &'static str {
    match label {
        std::borrow::Cow::Borrowed(label) => label,
        std::borrow::Cow::Owned(label) => panic!("a label made up at run time: {label}"),
    }
}

fn shown_in<M>(buttons: Vec<HeaderButton<'_, M>>) -> Shown {
    let mut shown = Shown::default();
    for button in buttons {
        match button {
            HeaderButton::Layout(layout, _) => shown.layout = Some(layout),
            HeaderButton::Menu(menu) => match menu.rows {
                MenuRows::Checks(checks) => {
                    shown.menu = Some(menu.label);
                    shown.ticks = (checks.into_iter())
                        .map(|(_, label, on)| (label, on, None))
                        .collect();
                }
                MenuRows::ChoicesAndChecks {
                    choices,
                    group,
                    checks,
                } => {
                    shown.menu = Some(menu.label);
                    shown.choices = (choices.into_iter())
                        .map(|choice| {
                            let options = choice.options.into_iter();
                            (
                                choice.title,
                                options.map(|(_, l, on)| (fixed(l), on)).collect(),
                            )
                        })
                        .collect();
                    shown.group = Some(group);
                    shown.ticks = (checks.into_iter())
                        .map(|check| (check.label, check.checked, check.idle))
                        .collect();
                }
                MenuRows::Actions(_) | MenuRows::Month { .. } => {}
            },
            _ => {}
        }
    }
    shown
}

/// The layout button and columns menu of `view`'s toolbar.
fn toolbar(app: &Nokkvi, view: LibraryList) -> Shown {
    let room = ToolbarRoom::header(900.0, false);
    match view {
        LibraryList::Albums => {
            let data = app.albums_toolbar_data(room);
            shown_in(app.albums_page.toolbar_config(&data).buttons)
        }
        LibraryList::Artists => {
            let data = app.artists_toolbar_data(room);
            shown_in(app.artists_page.toolbar_config(&data).buttons)
        }
        LibraryList::Songs => {
            let data = app.songs_toolbar_data(room);
            shown_in(app.songs_page.toolbar_config(&data).buttons)
        }
        LibraryList::Genres => {
            let data = app.genres_toolbar_data(room);
            shown_in(app.genres_page.toolbar_config(&data).buttons)
        }
        LibraryList::Playlists => {
            let data = app.playlists_toolbar_data(room);
            shown_in(app.playlists_page.toolbar_config(&data).buttons)
        }
        LibraryList::Radios => {
            let data = app.radios_toolbar_data(room, 0);
            shown_in(app.radios_page.toolbar_config(&data).buttons)
        }
        LibraryList::History => {
            let data = app.history_toolbar_data(room);
            shown_in(app.history_page.toolbar_config(&data).buttons)
        }
        LibraryList::Similar | LibraryList::PlaylistEditor => {
            unreachable!("{view:?} has no toolbar of this kind")
        }
    }
}

/// Send `view` a pick that has to do with rows, not with its own columns.
fn pick(app: &mut Nokkvi, view: LibraryList, pick: Pick) -> iced::Task<Message> {
    macro_rules! send {
        ($handler:ident, $message:ident) => {
            app.$handler(views::$message::List(match pick {
                Pick::List(list) => ListMenuMessage::ShowAsList(list),
                Pick::Height(height) => ListMenuMessage::RowHeight(height),
                Pick::Spacing(spacing) => ListMenuMessage::Spacing(spacing),
            }))
        };
    }
    match view {
        LibraryList::Albums => send!(handle_albums, AlbumsMessage),
        LibraryList::Artists => send!(handle_artists, ArtistsMessage),
        LibraryList::Songs => send!(handle_songs, SongsMessage),
        LibraryList::Genres => send!(handle_genres, GenresMessage),
        LibraryList::Playlists => send!(handle_playlists, PlaylistsMessage),
        LibraryList::Similar => send!(handle_similar_message, SimilarMessage),
        LibraryList::Radios => send!(handle_radios, RadiosMessage),
        LibraryList::History => send!(handle_history, HistoryMessage),
        LibraryList::PlaylistEditor => unreachable!("the editor has no button"),
    }
}

#[derive(Clone, Copy)]
enum Pick {
    List(bool),
    Height(ListRowHeight),
    Spacing(ListSpacing),
}

fn columns_menu_of(view: View) -> OpenMenu {
    OpenMenu::CheckboxDropdown {
        view,
        trigger_bounds: iced::Rectangle::default(),
    }
}

/// The layout button turns its own view into a list and back, closes a menu
/// that would show the other layout's rows, and says which layout is on.
#[test]
fn the_layout_button_turns_its_own_view() {
    for view in LibraryList::ALL.iter().copied() {
        if view == LibraryList::PlaylistEditor {
            continue;
        }
        let mut app = test_app();
        app.open_menu = Some(columns_menu_of(View::Songs));
        app.settings_page.config_dirty = false;
        let _ = pick(&mut app, view, Pick::List(true));
        for each in LibraryList::ALL.iter().copied() {
            assert_eq!(app.settings.library_lists.has(each), each == view);
        }
        assert_eq!(app.open_menu, None, "{view:?}");
        assert!(app.settings_page.config_dirty, "{view:?}");
        if view != LibraryList::Similar {
            assert_eq!(toolbar(&app, view).layout, Some(QueueLayout::List));
        }
        let _ = pick(&mut app, view, Pick::List(false));
        assert!(!app.settings.library_lists.has(view));
        if view != LibraryList::Similar {
            assert_eq!(toolbar(&app, view).layout, Some(QueueLayout::Slots));
        }
    }
}

/// The Full toolbar has no layout button in the browsing panel, where its wide
/// cell cut the count short. The panel's Compact one has it, and so has every
/// toolbar outside the panel.
#[test]
fn the_browsing_panels_full_toolbar_has_no_layout_button() {
    let _style = crate::theme::THEME_MODE_LOCK.lock();
    let app = test_app();
    for full in [false, true] {
        let _full = full.then(FullToolbar::under_held_lock);
        for in_browsing_panel in [false, true] {
            let at = format!("full {full}, in the panel {in_browsing_panel}");
            let expected = !(full && in_browsing_panel);
            let room = ToolbarRoom::header(400.0, false);
            let data = ToolbarData {
                in_browsing_panel,
                ..app.songs_toolbar_data(room)
            };
            let songs = shown_in(app.songs_page.toolbar_config(&data).buttons);
            let albums = shown_in(app.albums_page.toolbar_config(&data).buttons);
            let artists = shown_in(app.artists_page.toolbar_config(&data).buttons);
            let genres = shown_in(app.genres_page.toolbar_config(&data).buttons);
            for toolbar in [songs, albums, artists, genres] {
                assert_eq!(toolbar.layout.is_some(), expected, "{at}");
                assert!(toolbar.menu.is_some(), "{at}");
            }
            // Similar is in the panel alone.
            if in_browsing_panel {
                let similar = data.list.panel_button::<SimilarListColumn, _>(room, |_| ());
                assert_eq!(similar.is_some(), expected, "{at}");
            }
        }
    }
}

/// Row Height and Spacing are saved from any view's menu, each as itself, and
/// the menu stays open.
#[test]
fn every_views_menu_sets_the_row_height_and_spacing() {
    let mut session = crate::test_session::Session::start();
    // The first load brings the saved panes, which closes any menu.
    let loaded = session.saved();
    session.run(|app| app.handle_player_settings_loaded(loaded));
    session.app.open_menu = Some(columns_menu_of(View::Songs));
    for view in LibraryList::ALL.iter().copied() {
        if view == LibraryList::PlaylistEditor {
            continue;
        }
        let was = session.saved();
        let height = match was.list_row_height {
            ListRowHeight::OneLine => ListRowHeight::TwoLines,
            ListRowHeight::TwoLines => ListRowHeight::OneLine,
        };
        session.app.settings_page.config_dirty = false;
        session.run(|app| pick(app, view, Pick::Height(height)));
        assert!(session.app.settings_page.config_dirty, "{view:?}");
        session.until(&format!("{view:?}: the row height is saved"), |s| {
            s.saved().list_row_height == height
        });
        assert_eq!(session.saved().list_spacing, was.list_spacing, "{view:?}");

        let spacing = match was.list_spacing {
            ListSpacing::Roomy => ListSpacing::Tight,
            ListSpacing::Tight | ListSpacing::Medium => ListSpacing::Roomy,
        };
        session.app.settings_page.config_dirty = false;
        session.run(|app| pick(app, view, Pick::Spacing(spacing)));
        assert!(session.app.settings_page.config_dirty, "{view:?}");
        session.until(&format!("{view:?}: the spacing is saved"), |s| {
            s.saved().list_spacing == spacing
        });
        assert_eq!(session.saved().list_row_height, height, "{view:?}");

        assert_eq!(
            session.app.open_menu,
            Some(columns_menu_of(View::Songs)),
            "{view:?}"
        );
    }
}

/// In Slots the menu is the ticks it always was. A list's has the two choices
/// every list shares over the view's own columns, which are not Slots'.
#[test]
fn the_columns_menu_is_the_layouts() {
    for view in WITH_COLUMNS {
        let mut app = test_app();
        let slots = toolbar(&app, view);
        assert_eq!((&slots.choices, slots.group), (&vec![], None), "{view:?}");
        assert!(!slots.ticks.is_empty(), "{view:?}");

        app.settings.library_lists.set(view, true);
        app.settings.list_row_height = ListRowHeight::OneLine;
        app.settings.list_spacing = ListSpacing::Medium;
        let list = toolbar(&app, view);
        assert_eq!(list.menu, slots.menu);
        assert_eq!(
            list.choices,
            [
                (
                    "Row Height in Every List",
                    vec![("One Line", true), ("Two Lines", false)]
                ),
                (
                    "Spacing in Every List",
                    vec![("Tight", false), ("Medium", true), ("Roomy", false)]
                ),
            ]
        );
        assert_eq!(
            list.group,
            Some(format!("Columns in {}", view.label()).leak() as &str)
        );
        assert!(list.ticks.iter().all(|(label, ..)| *label != "Queue"));
    }
}

/// Playlists offer Stars and Love where the server rates and stars playlists
/// (Navidrome 0.64+): elsewhere the ticks would do nothing, in either layout.
#[test]
fn playlists_offer_stars_and_love_where_the_server_has_them() {
    let mut app = test_app();
    for annotations in [false, true] {
        app.playlists_page.set_annotations(annotations);
        for list in [false, true] {
            app.settings.library_lists.set(LibraryList::Playlists, list);
            let ticks = toolbar(&app, LibraryList::Playlists).ticks;
            let offers = |label: &str| ticks.iter().any(|(each, ..)| *each == label);
            let shown = [offers("Stars"), offers("Love"), offers("Song count")];
            let at = format!("list {list}, annotations {annotations}");
            assert_eq!(shown, [annotations, annotations, true], "{at}");
        }
    }
}

/// Songs' Album Headers do nothing under a sort that parts the albums: the
/// tick is dim and says so, and keeps what it was.
#[test]
fn album_headers_say_which_sorts_they_need() {
    let mut app = test_app();
    app.settings.library_lists.set(LibraryList::Songs, true);
    let headers = |app: &Nokkvi| {
        let label = SongsListColumn::AlbumHeaders.label();
        let ticks = toolbar(app, LibraryList::Songs).ticks;
        let found = ticks.iter().find(|(each, ..)| *each == label).copied();
        assert!(
            ticks
                .iter()
                .all(|(each, _, idle)| *each == label || idle.is_none())
        );
        found.map(|(_, on, idle)| (on, idle))
    };
    for (sort, idle) in [
        (SortMode::Album, None),
        (SortMode::Artist, None),
        (SortMode::Title, Some("(sort by Album or Artist)")),
        (SortMode::MostPlayed, Some("(sort by Album or Artist)")),
    ] {
        app.songs_page.common.current_sort_mode = sort;
        assert_eq!(headers(&app), Some((true, idle)), "{sort:?}");
    }
}

/// A tick of a list's menu flips that column there and back, leaves the menu
/// open, and Slots never follows it.
#[test]
fn a_lists_ticks_are_its_own() {
    let mut app = test_app();
    app.settings.library_lists.set(LibraryList::Songs, true);
    app.open_menu = Some(columns_menu_of(View::Songs));
    let slots = app.songs_page.column_visibility;
    for &column in SongsListColumn::ALL {
        let was = app.songs_page.list_columns.clone();
        for on in [!was.has(column), was.has(column)] {
            let tick = views::SongsMessage::List(ListMenuMessage::Column(column));
            let _ = app.handle_songs(tick);
            assert_eq!(app.songs_page.list_columns.has(column), on, "{column:?}");
        }
        assert_eq!(app.songs_page.list_columns, was);
    }
    assert_eq!(app.songs_page.column_visibility, slots);
    assert_eq!(app.open_menu, Some(columns_menu_of(View::Songs)));
}

/// A station's row has no columns, so Radios' menu is there in a list alone
/// and has the two choices.
#[test]
fn radios_have_a_menu_for_the_rows_alone() {
    let mut app = test_app();
    assert_eq!(toolbar(&app, LibraryList::Radios).menu, None);
    app.settings.library_lists.set(LibraryList::Radios, true);
    let shown = toolbar(&app, LibraryList::Radios);
    assert_eq!(shown.menu, Some("Row height and spacing"));
    assert_eq!(shown.choices.len(), 2);
    assert!(shown.ticks.is_empty());
}

/// Radios' menu closes when its button goes: a config.toml read again can take
/// Radios out of the lists. It would come back up by itself with the next list.
#[test]
fn radios_menu_closes_when_a_reload_ends_their_list() {
    let _look = crate::theme::THEME_MODE_LOCK.lock();
    let mut app = test_app();
    app.start_view_applied = true;
    app.current_view = View::Radios;
    // What is open after a load, with the menu open before it.
    let mut load = |lists: &[LibraryList]| {
        let mut settings = nokkvi_data::services::settings_tables::shipped_live_settings();
        settings.library_lists = NameSet::of(lists.iter().copied());
        app.open_menu = Some(columns_menu_of(View::Radios));
        let loaded = PlaybackMessage::PlayerSettingsLoaded(Box::new(settings));
        let _ = app.update(Message::Playback(loaded));
        app.open_menu.clone()
    };
    let menu = Some(columns_menu_of(View::Radios));
    // The first load brings the panes, which closes any menu.
    load(&[LibraryList::Radios]);
    assert_eq!(load(&[LibraryList::Radios]), menu);
    assert_eq!(load(&[LibraryList::Songs]), None);
}

/// The select-all bar stands over a view whose Select column is ticked in the
/// layout on screen.
#[test]
fn the_select_all_bar_follows_the_layout_on_screen() {
    use crate::app_view::LibraryPage;
    let mut app = test_app();
    app.songs_page.column_visibility.select = true;
    let bar = |app: &Nokkvi| app.library_page_chrome(LibraryPage::Songs).select_visible;
    assert!(bar(&app));
    app.settings.library_lists.set(LibraryList::Songs, true);
    assert!(!bar(&app));
    app.songs_page
        .list_columns
        .set(SongsListColumn::Select, true);
    app.songs_page.column_visibility.select = false;
    assert!(bar(&app));
}

/// Settings open at its row Show as a List, and the row's place.
fn at_show_as_a_list() -> (Nokkvi, usize) {
    let mut app = test_app();
    app.current_view = View::Settings;
    app.settings_page.active_category = SettingsTab::Interface;
    app.settings_page.config_dirty = true;
    app.refresh_settings_entries_if_dirty();
    let row = (app.settings_page.cached_entries.iter())
        .position(|entry| lit_badges(entry).is_some())
        .expect("the row");
    let _ = app.handle_settings(SettingsMessage::SlotListClickItem(row));
    (app, row)
}

/// The keys of the lit badges, of the row Show as a List alone.
fn lit_badges(entry: &SettingsEntry) -> Option<Vec<&str>> {
    let SettingsEntry::Item(item) = entry else {
        return None;
    };
    let SettingValue::ToggleSet(badges) = &item.value else {
        return None;
    };
    let lit = badges.iter().filter(|(.., on)| *on);
    (item.key == "__toggle_library_lists").then(|| lit.map(|(_, key, _)| key.as_str()).collect())
}

/// A click on a badge of Show as a List turns that view alone, and its
/// Settings row is built again to show it.
#[test]
fn a_badge_of_show_as_a_list_turns_its_view() {
    let _rows = crate::theme::THEME_MODE_LOCK.lock();
    let (mut app, row) = at_show_as_a_list();
    for &view in LibraryList::ALL {
        for list in [true, false] {
            let badge = view.setting_key();
            let _ = app.handle_settings(SettingsMessage::ToggleSetToggle(row, badge.to_string()));
            let lists: Vec<_> = LibraryList::ALL
                .iter()
                .copied()
                .filter(|each| app.settings.library_lists.has(*each))
                .collect();
            assert_eq!(lists, if list { vec![view] } else { vec![] }, "{view:?}");
            let lit = (app.settings_page.cached_entries.iter()).find_map(lit_badges);
            assert_eq!(lit, Some(if list { vec![badge] } else { vec![] }));
        }
    }
}

/// The columns are kept as the view's own setting.
#[test]
fn a_column_ticked_in_a_views_menu_is_saved() {
    use crate::{test_session::Session, views::SongsMessage};
    let mut session = Session::start();
    let was = session.saved().songs_list_columns;
    let column = ListMenuMessage::Column(SongsListColumn::Album);
    session.send(Message::Songs(SongsMessage::List(column)));
    session.until("the column is saved", |s| {
        s.saved().songs_list_columns.has(SongsListColumn::Album) != was.has(SongsListColumn::Album)
    });
}
