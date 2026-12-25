//! Shared song-list pane renderer.
//!
//! `song_list_pane` is the single rendering implementation for a scrollable,
//! drag-reorderable list of `QueueSongUIViewData` rows with the queue's column
//! layout (index / thumbnail / title+artist / album+genre / rating / duration /
//! plays / love). It is extracted verbatim from the queue view so the queue and
//! the (future) playlist editor render through one source of truth — no visual
//! drift.
//!
//! The pane is generic over the caller's message type `M`. Callers map the
//! neutral [`SongListRowEvent`] vocabulary to their own `Message` via a single
//! `on_event` closure, and supply the per-row context-menu chrome via a
//! `build_context_menu` closure (the menu is caller-specific — the queue's
//! full row menu is not shared).
//!
//! The per-mode column-visibility helpers (`rating_column_visible`,
//! `album_column_visible`, …) live here too, beside the renderer that consumes
//! them. The queue view re-exports them for its existing unit tests.

use iced::{
    Alignment, Element, Length, Widget as _,
    widget::{Row, column, container},
};
use nokkvi_data::{
    backend::queue::QueueSongUIViewData,
    utils::{noun::Noun, search::ShownRows},
};

use super::{
    one_line_row::{
        HEART_PADDING, LineCell, NameLink, OneLineLead, OneLineRow, OneLineSizes, SongCell,
        SongFigures, one_line_row, queue_song_columns,
    },
    queue::{QueueColumnVisibility, QueueSortMode},
};
use crate::widgets::{
    SlotListPageMessage, SlotListView,
    drag_column::DragEvent,
    list_layout::{ListGroup, ListMetrics},
    slot_list::{
        RowChrome, SlotListConfig, SlotListRowContext, SlotListRowMetrics, SlotTextColumn,
    },
    tail_row::TailRow,
    text_measure::{TextFace, text_width},
};

/// Hide the stars of a two-line row when the queue panel is narrower than this
/// (a one-line row goes by its title's room, [`queue_song_columns`]).
/// Queue panel is measured (via `iced::widget::responsive`), so this fires
/// correctly in split-view where the queue is roughly half the window.
pub(crate) const BREAKPOINT_HIDE_QUEUE_STARS: f32 = 400.0;

/// The glyph that leads the artist line of a row Autoplay added, or stands
/// right after the title of one that leaves the artist out
/// (`QueueSongUIViewData::autoplay`; the playlist editor's rows never carry
/// it).
pub(crate) const AUTOPLAY_ROW_MARK: crate::widgets::slot_list::SubtitleMark =
    crate::widgets::slot_list::SubtitleMark {
        icon: "assets/icons/infinity.svg",
        tooltip: "Added by Autoplay",
    };

/// Gap between a song row's columns (index, thumbnail, title, …). The queue's
/// "Playing From" banner reads it too, to line its name up with the titles.
pub(crate) const SONG_ROW_COLUMN_SPACING: f32 = 6.0;

/// Share of the row beside a title in the Albums layout: a song's own artist
/// under a header, the album of a song without one.
const BESIDE_PORTION: u16 = 25;

/// Share of a two-line row the album (over the genre) and the stars take,
/// beside the title's 35 to 40.
const INFO_PORTION: u16 = 30;
const STARS_PORTION: u16 = 15;

/// Pure decision: should a two-line row's stars rating column be rendered?
///
/// Two independent gates: the user toggle (always wins when off) and the
/// responsive width gate (always wins when below the breakpoint).
pub(crate) fn rating_column_visible(
    _sort: Option<QueueSortMode>,
    panel_width: f32,
    user_visible: bool,
) -> bool {
    user_visible && panel_width >= BREAKPOINT_HIDE_QUEUE_STARS
}

/// Pure decision: should the album column be rendered? User toggle only —
/// no responsive gate yet (the album column carries inline genre when
/// sort = Genre, so hiding it on narrow widths is a separate question).
pub(crate) fn album_column_visible(user_visible: bool) -> bool {
    user_visible
}

/// Pure decision: should the duration column be rendered? User toggle only.
pub(crate) fn duration_column_visible(user_visible: bool) -> bool {
    user_visible
}

/// Pure decision: should the love (heart) column be rendered? User toggle only.
pub(crate) fn love_column_visible(user_visible: bool) -> bool {
    user_visible
}

/// Pure decision: should the plays column be rendered? Either the user toggle
/// is on, OR an applied Most Played sort is in effect (auto-show so the user
/// always sees the data they're sorting by). `sort` is the *applied* mode —
/// `None` when the queue is unsorted, so the remembered mode never auto-shows.
pub(crate) fn plays_column_visible(sort: Option<QueueSortMode>, user_visible: bool) -> bool {
    user_visible || sort == Some(QueueSortMode::MostPlayed)
}

/// Pure decision: should the genre be rendered (stacked under album, or in
/// place of the album when album is hidden)? Toggle on, OR an applied Genre
/// sort is in effect — mirrors the plays-on-MostPlayed auto-show. `sort` is the
/// *applied* mode (`None` when unsorted).
pub(crate) fn genre_column_visible(sort: Option<QueueSortMode>, user_visible: bool) -> bool {
    user_visible || sort == Some(QueueSortMode::Genre)
}

/// The cover of a two-line row in a list: the one its `letters` have in the
/// slots, larger by what the spacing gives the row.
pub(crate) fn two_line_cover(list: &ListMetrics, letters: &SlotListRowMetrics) -> f32 {
    letters.artwork_size + (list.song - list.letters)
}

/// Neutral row-interaction vocabulary. Each caller maps these to its own
/// `Message` via the `on_event` closure.
pub(crate) enum SongListRowEvent {
    /// Slot-button click, selection toggle, nav up/down, scroll-seek, hover.
    Slot(SlotListPageMessage),
    /// Drag-reorder event from the underlying `DragColumn`.
    Drag(DragEvent),
    /// Title click — `item_index`. (Queue maps to its GetInfo context action.)
    TitleClick(usize),
    /// Set the row's rating — `(item_index, star)`.
    SetRating(usize, usize),
    /// Toggle the row's love (heart) — `item_index`.
    ToggleLove(usize),
}

/// The room a two-line row's title keeps before its figures give way with it,
/// in the letters under it.
const TITLE_LEFT_EM: f32 = 3.0;

/// The least room a two-line row's time, plays and heart take, over their share
/// of it: "4:…" says nothing, so in a narrow list the title gives the
/// difference. One set for every row on screen, so their columns line up; a
/// list whose figures all fit their share is laid out by the shares alone.
#[derive(Debug, Clone, Copy, Default)]
struct Figures {
    time: f32,
    plays: f32,
    heart: f32,
}

impl Figures {
    /// What the times and counts of `songs` need in letters of `size`: a time
    /// whole, a count its figures.
    fn of<'s>(songs: impl Iterator<Item = &'s QueueSongUIViewData>, size: f32) -> Self {
        let face = TextFace::new(size, crate::theme::ui_font());
        songs.fold(Self::default(), |most, song| {
            let plays = format!("{}…", song.play_count.unwrap_or(0));
            Self {
                time: most.time.max(text_width(&song.duration, face)),
                plays: most.plays.max(text_width(&plays, face)),
                ..most
            }
        })
    }

    /// What of these a row with `room` px for them and a title can keep, with
    /// `title` px left to it and the columns that share its room: all, all but
    /// the plays, or nothing.
    fn beside_a_title(self, room: f32, title: f32) -> Self {
        let without_plays = Self { plays: 0.0, ..self };
        [self, without_plays]
            .into_iter()
            .find(|kept| {
                let taken = kept.time + kept.plays + kept.heart;
                room - taken >= title
            })
            .unwrap_or_default()
    }
}

/// What an album header says over its songs.
struct AlbumHeading {
    album: String,
    /// The album's artist: the server's, else the one its songs share, else
    /// "Various Artists".
    artist: String,
    /// Any of its songs has a track number, so its rows keep a place for one.
    numbered: bool,
}

impl AlbumHeading {
    fn of(songs: &[&QueueSongUIViewData]) -> Self {
        let first = songs.first();
        let named = first
            .and_then(|song| song.album_artist.as_deref())
            .filter(|artist| !artist.is_empty());
        let shared = first
            .map(|song| song.artist.as_str())
            .filter(|artist| songs.iter().all(|song| song.artist == *artist));
        Self {
            album: first.map(|song| song.album.clone()).unwrap_or_default(),
            artist: named.or(shared).unwrap_or("Various Artists").to_string(),
            numbered: songs.iter().any(|song| song.track.is_some()),
        }
    }
}

/// Wraps an album header in the caller's menu, over its rows.
pub(crate) type AlbumMenu<'a, M> =
    Box<dyn Fn(Element<'a, M>, std::ops::Range<usize>) -> Element<'a, M> + 'a>;

/// A row's clickable texts: each opens what it names (navigate to + expand).
pub(crate) enum SongRowLink {
    /// The artist's id.
    Artist(String),
    /// The album's id.
    Album(String),
    /// The genre's name.
    Genre(String),
}

/// Borrowed inputs + per-row config for [`song_list_pane`]. Mirrors the values
/// the queue view feeds into the slot-list renderer today.
///
/// `slot_list`, `songs`, and `list_config` are consumed during the build pass
/// only — rows are materialized eagerly into owned `Element`s, so these carry a
/// shorter `'b` lifetime (mirroring the elided lifetimes on
/// `slot_list_view_with_drag`'s borrowed args).
///
/// `album_art` carries the element lifetime `'a`: `slot_list_artwork_column`
/// borrows the `Handle` reference into its returned `Element<'a>`, so the map
/// must outlive the produced rows. The queue's `data.album_art` is already an
/// `'a` borrow from `QueueViewData<'a>`, so this is the existing contract.
pub(crate) struct SongListPaneParams<'a, 'b> {
    pub slot_list: &'b SlotListView,
    /// The rows the list shows (a client-side search's matches, borrowed).
    pub songs: &'b ShownRows<'b, QueueSongUIViewData>,
    pub list_config: &'b SlotListConfig,
    pub drop_indicator_slot: Option<usize>,
    pub columns: QueueColumnVisibility,
    /// Whether a song names its artist: a tick of the Queue's List and Albums,
    /// always on in Slots and the playlist editor. An album header names its
    /// own either way.
    pub artist: bool,
    /// The *applied* queue sort — `None` when the queue is unsorted. Drives the
    /// plays/genre auto-show columns only when a real sort is in effect.
    pub sort_mode: Option<QueueSortMode>,
    pub album_art: &'a std::collections::HashMap<String, iced::widget::image::Handle>,
    /// Blurred stand-ins for album covers on their way, same lifetime
    /// contract as `album_art` (`ArtworkState::placeholders`).
    pub placeholders: &'a std::collections::HashMap<String, crate::state::Placeholder>,
    pub current_playing_song_id: Option<String>,
    pub current_playing_entry_id: Option<u64>,
    pub stable_viewport: bool,
}

/// Render the shared song-list pane: a drag-reorderable slot list of rows with
/// the queue column layout, wrapped in the standard slot-list background.
///
/// `on_event` maps each neutral [`SongListRowEvent`] to the caller's `Message`.
/// `on_link` is where a row's links lead; with `None` they are plain text, and
/// a click on one is a click on the row.
/// `build_context_menu` wraps a row's slot-button element in the caller's own
/// context-menu chrome (`(slot_button, item_index) -> Element`).
/// `album_menu` does the same for an album header, in the list layout with them.
pub(crate) fn song_list_pane<'a, 'b, M, F, G>(
    params: SongListPaneParams<'a, 'b>,
    on_event: F,
    on_link: Option<fn(SongRowLink) -> M>,
    build_context_menu: G,
    album_menu: Option<AlbumMenu<'a, M>>,
) -> Element<'a, M>
where
    // `'static`: the slot-list row widgets (`slot_list_text_column`,
    // `LinkText`, the favorite/star helpers) require the message type to
    // outlive any element lifetime. Every iced `Message` in this codebase is
    // already `'static`, so this is no real restriction on callers.
    M: Clone + 'static,
    F: Fn(SongListRowEvent) -> M + Clone + 'a,
    // `Clone` so each row's `responsive(move ...)` closure can own its own copy
    // — the menu builder is invoked inside that `move` closure (the menu wraps
    // the width-gated slot button), and a `move` closure captures by value.
    G: Fn(Element<'a, M>, usize) -> Element<'a, M> + Clone + 'a,
{
    let SongListPaneParams {
        slot_list,
        songs,
        list_config,
        drop_indicator_slot,
        columns,
        artist: show_artist,
        sort_mode,
        album_art,
        placeholders,
        current_playing_song_id,
        current_playing_entry_id,
        stable_viewport,
    } = params;

    let current_sort_mode = sort_mode;
    let column_visibility = columns;
    let show_album_column = album_column_visible(column_visibility.album);
    let show_genre_column = genre_column_visible(current_sort_mode, column_visibility.genre);
    let show_duration_column = duration_column_visible(column_visibility.duration);
    let show_love_column = love_column_visible(column_visibility.love);
    let show_plays_column = plays_column_visible(current_sort_mode, column_visibility.plays);

    let albums_layout = slot_list
        .list()
        .is_some_and(|list| list.viewport().layout().grouped());
    // The headings of the albums on screen, which their rows read too: a song
    // names its artist only where it is not the header's.
    let headings: std::collections::HashMap<usize, AlbumHeading> = slot_list
        .list()
        .map(|list| {
            let view = list.viewport();
            let shown = view.visible_items();
            let layout = view.layout();
            let first = shown.clone().find_map(|item| layout.group_of(item));
            let last = shown.rev().find_map(|item| layout.group_of(item));
            let groups = first.zip(last).map(|(first, last)| first..last + 1);
            groups
                .unwrap_or(0..0)
                .map(|group| {
                    let songs: Vec<_> = layout.groups()[group]
                        .items
                        .clone()
                        .filter_map(|item| songs.get(item))
                        .collect();
                    (group, AlbumHeading::of(&songs))
                })
                .collect()
        })
        .unwrap_or_default();

    // A list laid out in one-line rows is drawn in them; the slots and the
    // playlist editor have no list, so they never are.
    let layout = slot_list.list().map(|list| list.viewport().layout());
    let letters = layout.map_or_else(
        || list_config.row_height(),
        |layout| layout.metrics().letters,
    );
    let chrome = RowChrome::new(list_config, letters);
    let layout_metrics = layout.map(|layout| layout.metrics());
    let one_line = layout
        .filter(|layout| layout.metrics().one_line)
        .map(|layout| {
            let cards = chrome.card_padding != iced::Padding::ZERO;
            let sizes = OneLineSizes::new(layout.metrics().song, &chrome.metrics, cards);
            (sizes, SongFigures::of(layout, layout.item_count(), &sizes))
        });
    let figures = if one_line.is_some() {
        Figures::default()
    } else {
        let shown: Vec<_> = match slot_list.list() {
            Some(list) => list.viewport().visible_items().collect(),
            None => (0..list_config.slot_count)
                .filter_map(|slot| slot_list.slot_to_item_index(slot, songs.len()))
                .collect(),
        };
        let shown = shown.into_iter().filter_map(|item| songs.get(item));
        Figures::of(shown, chrome.metrics.metadata_size)
    };

    // Build the render_item closure (shared between drag and non-drag paths)
    let render_item = |song: &QueueSongUIViewData, ctx: SlotListRowContext| -> Element<'a, M> {
        // Clone all data from song at the start to avoid lifetime issues
        let title = song.title.clone();
        let artist = song.artist.clone();
        let album = song.album.clone();
        let album_id = song.album_id.clone();
        // The thumbnail's key: the album id, or the song's own cover under
        // Track Artwork. The album link keeps `album_id`.
        let cover_key = crate::views::song_cover_key(song).map(str::to_owned);
        let duration = song.duration.clone();
        let genre = song.genre.clone();
        let starred = song.starred;
        let rating = song.rating.unwrap_or(0).min(5) as usize;
        let play_count = song.play_count.unwrap_or(0);
        let song_id = song.id.clone();
        let artist_id = song.artist_id.clone();
        // Rows Autoplay added lead their artist line with its glyph, which
        // follows the title of a row that leaves the artist out.
        let autoplay_mark = song.autoplay.then_some(AUTOPLAY_ROW_MARK);
        // Under a header the row is one line: the cover and the album are the
        // header's to show, and so is the artist unless a song has its own.
        let grouped = ctx.group.is_some();
        let heading = ctx.group.and_then(|group| headings.get(&group));
        let artist_beside = heading.is_some_and(|heading| heading.artist != song.artist);
        // The song's place on its album, beside the title. (The Index column
        // counts the queue.)
        let track = heading.filter(|heading| heading.numbered).map(|_| {
            song.track
                .map(|track| track.to_string())
                .unwrap_or_default()
        });
        let show_album_column = show_album_column && !grouped;

        // Match on per-row entry_id — drift-immune and duplicate-aware
        // by construction. The song_id check is kept as a defense-in-
        // depth filter while the projection settles after a queue swap
        // (e.g. PlayAlbum re-stamps fresh entry_ids on rows that briefly
        // collide with the previous queue's ids).
        //
        // Suppressed while ctrl/shift is held (active multi-selection)
        // so users can clearly see which items are selected.
        let entry_id = song.entry_id;
        let is_current = !(ctx.modifiers.shift() || ctx.modifiers.control())
            && current_playing_entry_id.is_some_and(|eid| eid == entry_id)
            && current_playing_song_id.as_ref() == Some(&song_id);

        // Per-row clones of the event mapper + menu builder so each captured
        // use owns its own copy — the nested `responsive(move ...)` closure
        // below captures by value, so it must not move the renderer's single
        // copy out (which would make `render_item` `FnOnce`).
        let on_event = on_event.clone();
        let build_context_menu = build_context_menu.clone();
        // Reserved for the select-column wrapper below, before `on_event` is
        // moved into the per-row `responsive(move ...)` closure.
        let on_event_select = on_event.clone();

        // Wrap the row in `responsive(...)` so the queue-stars column hide
        // is gated by the queue panel's measured width rather than the full
        // window width. This is correct in split-view (Ctrl+E), where the
        // queue panel is roughly half the window.
        let responsive_row = iced::widget::responsive(move |size| {
            let panel_width = size.width;
            // The cell less a rounded card's inset.
            let row_width = panel_width - ctx.card_padding.x();

            // Re-clone owned values each layout pass: the responsive
            // closure is `Fn`, so it borrows captured strings; the row
            // builders below take owned values.
            let title = title.clone();
            let artist = artist.clone();
            let album = album.clone();
            let album_id = album_id.clone();
            let duration = duration.clone();
            let genre = genre.clone();
            let artist_id = artist_id.clone();
            let on_event = on_event.clone();

            // Get centralized slot list slot styling
            use crate::widgets::slot_list::{
                SLOT_LIST_INDEX_WIDTH, SLOT_LIST_SLOT_PADDING, slot_list_index_column,
                slot_list_text,
            };
            let style = ctx.slot_style(is_current, is_current, 0);
            let thumbnail = || {
                cover_key
                    .as_deref()
                    .and_then(|key| crate::views::mini_or_placeholder(album_art, placeholders, key))
            };
            let genre_name = if genre.is_empty() {
                "Unknown".to_string()
            } else {
                genre.clone()
            };

            if let Some((sizes, figures)) = &one_line {
                let link = |to: SongRowLink| {
                    on_link
                        .filter(|_| crate::theme::is_slot_text_links())
                        .map(|open| open(to))
                };
                let named = show_artist && (!grouped || artist_beside);
                let row = OneLineRow {
                    index: (ctx.item_index + 1).to_string(),
                    lead: if grouped {
                        OneLineLead::Number(track.clone())
                    } else {
                        OneLineLead::Cover(thumbnail())
                    },
                    text: SlotTextColumn {
                        title,
                        title_on_press: Some(on_event(SongListRowEvent::TitleClick(
                            ctx.item_index,
                        ))),
                        title_size: sizes.title,
                        subtitle: if named { artist } else { String::new() },
                        subtitle_on_press: link(SongRowLink::Artist(artist_id)),
                        subtitle_size: sizes.artist,
                        is_bold: ctx.is_center || is_current,
                    },
                    mark: autoplay_mark,
                };
                let item = ctx.item_index;
                let cell = |column| {
                    Some(match column {
                        // The header names it, and the title takes its room.
                        SongCell::Album if grouped => return None,
                        SongCell::Album => LineCell::Name(NameLink {
                            name: album.clone(),
                            open: link(SongRowLink::Album(album_id.clone())),
                        }),
                        SongCell::Genre => LineCell::Name(NameLink {
                            name: genre_name.clone(),
                            open: link(SongRowLink::Genre(genre.clone())),
                        }),
                        SongCell::Stars => {
                            let rate = on_event.clone();
                            LineCell::Stars {
                                rating,
                                rate: Box::new(move |star| {
                                    rate(SongListRowEvent::SetRating(item, star))
                                }),
                            }
                        }
                        SongCell::Time => LineCell::Figures(duration.clone()),
                        SongCell::Plays => LineCell::Figures(Noun::PLAY.count(play_count)),
                        SongCell::Heart => LineCell::Heart {
                            loved: starred,
                            toggle: on_event(SongListRowEvent::ToggleLove(item)),
                        },
                    })
                };
                let columns = queue_song_columns(
                    row_width,
                    sizes,
                    figures,
                    &column_visibility,
                    current_sort_mode,
                );
                let content = one_line_row(row, &columns, cell, sizes, style, &ctx, is_current);
                let button = song_row_button(content, style, &ctx, stable_viewport, on_event);
                return build_context_menu(button, ctx.item_index);
            }

            let m = ctx.metrics;
            let artwork_size =
                layout_metrics.map_or(m.artwork_size, |list| two_line_cover(&list, &m));
            let title_size = m.title_size_lg;
            let subtitle_size = m.subtitle_size;
            let index_size = m.metadata_size;
            let duration_size = m.metadata_size;
            let icon_size = m.star_size;

            // Dynamic column proportions: title gets more space when album/rating columns are hidden
            let show_rating_column =
                rating_column_visible(current_sort_mode, panel_width, column_visibility.stars);
            let title_portion: u16 = if show_rating_column { 35 } else { 40 };
            // When the love column is hidden, the rightmost trailing
            // column (duration or plays) sits flush against the slot
            // edge — bump the row's right padding to restore the
            // breathing room the love column would have provided.
            let row_right_padding = if show_love_column { 4.0 } else { 12.0 };
            // By the ticks alone, never by what this row shows: every row on
            // screen has to come to the same widths.
            let least = {
                let column =
                    |shown: bool, width: f32| f32::from(shown) * (width + SONG_ROW_COLUMN_SPACING);
                let info = column_visibility.album || show_genre_column;
                let beside = column(column_visibility.index, SLOT_LIST_INDEX_WIDTH)
                    + column(column_visibility.thumbnail, artwork_size)
                    + column(info, 0.0)
                    + column(show_rating_column, 0.0)
                    + column(show_duration_column, 0.0)
                    + column(show_plays_column, 0.0)
                    + column(show_love_column, 0.0);
                // The album and the stars take a share of the title's room.
                let title = f32::from(title_portion);
                let shares = title
                    + f32::from(info) * f32::from(INFO_PORTION)
                    + f32::from(show_rating_column) * f32::from(STARS_PORTION);
                Figures {
                    time: figures.time * f32::from(show_duration_column),
                    plays: figures.plays * f32::from(show_plays_column),
                    heart: (icon_size + 2.0 * HEART_PADDING) * f32::from(show_love_column),
                }
                .beside_a_title(
                    row_width - SLOT_LIST_SLOT_PADDING - row_right_padding - beside,
                    subtitle_size * TITLE_LEFT_EM * shares / title,
                )
            };

            // Layout: [Index?] [Thumbnail?] [Title/Artist] [Album?] [Rating?] [Duration] [Heart]
            let mut content_row = Row::new()
                .spacing(SONG_ROW_COLUMN_SPACING)
                .align_y(Alignment::Center);
            if column_visibility.index {
                content_row = content_row.push(slot_list_index_column(
                    ctx.item_index,
                    index_size,
                    style,
                    ctx.opacity,
                ));
            }
            // What leads the row: its cover, its title and what stands beside it.
            let mut lead: Vec<Element<'_, M>> = Vec::with_capacity(4);
            if column_visibility.thumbnail && !grouped {
                use crate::widgets::slot_list::slot_list_artwork_column;
                lead.push(slot_list_artwork_column(
                    thumbnail(),
                    artwork_size,
                    ctx.is_center,
                    is_current,
                    ctx.opacity,
                ));
            }
            if let Some(track) = &track {
                lead.push(crate::widgets::slot_list::slot_list_track_number(
                    track.clone(),
                    index_size,
                    style,
                    ctx.opacity,
                ));
            }
            let artist_click = on_link.map(|open| open(SongRowLink::Artist(artist_id)));
            // On the one line, a song's own artist (or Autoplay's mark) has a
            // column beside the title; alone, the title takes the room.
            let beside = show_artist && grouped && (artist_beside || autoplay_mark.is_some());
            let under = if grouped || !show_artist {
                String::new()
            } else {
                artist.clone()
            };
            lead.push({
                use crate::widgets::slot_list::slot_list_text_column_marked;
                let title_click = Some(on_event(SongListRowEvent::TitleClick(ctx.item_index)));
                slot_list_text_column_marked(
                    SlotTextColumn {
                        title,
                        title_on_press: title_click,
                        title_size,
                        subtitle: under,
                        subtitle_on_press: artist_click.clone(),
                        subtitle_size,
                        is_bold: ctx.is_center || is_current,
                    },
                    // The artist beside the title carries it there.
                    autoplay_mark.filter(|_| !beside),
                    style,
                    title_portion,
                )
            });
            if beside {
                lead.push(crate::widgets::slot_list::slot_list_line_marked(
                    artist,
                    artist_click,
                    subtitle_size,
                    autoplay_mark,
                    style,
                    BESIDE_PORTION,
                ));
            }

            // 3. Album / genre column — slot renders when either is visible.
            //    Both → column![album, small_genre]. Album only → album.
            //    Genre only → genre at album-size font, vertically centered.
            let mut trailing: Option<Element<'_, M>> = None;
            if show_album_column || show_genre_column {
                let info = (container({
                    let on_link = on_link.filter(|_| crate::theme::is_slot_text_links());
                    let click_album = on_link.map(|open| open(SongRowLink::Album(album_id)));
                    let click_genre = on_link.map(|open| open(SongRowLink::Genre(genre)));
                    let make_link =
                        |label: String, font_size: f32, click: Option<M>| -> Element<'_, M> {
                            crate::widgets::link_text::LinkText::new(label)
                                .size(font_size)
                                .color(style.subtext_color)
                                .hover_color(style.hover_text_color)
                                .font(crate::theme::ui_font())
                                .on_press(click)
                                .boxed()
                        };
                    // Metadata size, matching the same column in the Songs
                    // view and every other info column — the queue briefly
                    // ran it a point larger (subtitle-size) and read as a
                    // bigger font than its sibling views.
                    let content: Element<'_, M> = match (show_album_column, show_genre_column) {
                        (true, true) => {
                            let album_widget = make_link(album, m.metadata_size, click_album);
                            let genre_widget =
                                make_link(genre_name, m.genre_stack_size, click_genre);
                            column![album_widget, genre_widget]
                                .spacing(crate::widgets::slot_list::SLOT_LIST_STACK_SPACING)
                                .boxed()
                        }
                        (true, false) => make_link(album, m.metadata_size, click_album),
                        (false, true) => make_link(genre_name, m.metadata_size, click_genre),
                        (false, false) => unreachable!(),
                    };
                    content
                })
                .width(Length::FillPortion(INFO_PORTION))
                .height(Length::Fill)
                .clip(true)
                .align_y(Alignment::Center))
                .boxed();
                // The album is a lone song's to name, so it stays in the lead;
                // the genre is a column every row has.
                if albums_layout && !show_genre_column {
                    lead.push(info);
                } else {
                    trailing = Some(info);
                }
            }
            if albums_layout {
                // One cell of a fixed share, so the columns after it line up
                // between a lone song and the songs under a header.
                content_row = content_row.push(
                    Row::with_children(lead)
                        .spacing(SONG_ROW_COLUMN_SPACING)
                        .align_y(Alignment::Center)
                        .width(Length::FillPortion(title_portion + BESIDE_PORTION))
                        .height(Length::Fill)
                        .boxed(),
                );
            } else {
                content_row = content_row.extend(lead);
            }
            content_row = content_row.extend(trailing);

            // 4. Rating column — only shown for Rating sort mode (dedicated column, not inline with title)
            if show_rating_column {
                let star_icon_size = m.title_size;
                let idx = ctx.item_index;
                use crate::widgets::slot_list::slot_list_star_rating;
                let on_event_rating = on_event.clone();
                content_row = content_row.push(slot_list_star_rating(
                    rating,
                    star_icon_size,
                    style,
                    Some(STARS_PORTION),
                    Some(move |star: usize| {
                        on_event_rating(SongListRowEvent::SetRating(idx, star))
                    }),
                ));
            }

            // 5. Duration - right aligned (user-toggleable)
            if show_duration_column {
                content_row = content_row.push(
                    container(slot_list_text(duration, duration_size, style.subtext_color))
                        .width(Length::FillPortion(10).min(least.time))
                        .align_x(Alignment::End)
                        .align_y(Alignment::Center)
                        .boxed(),
                );
            }

            // 6. Plays - right aligned. User-toggleable, also auto-shown
            // when sort = MostPlayed.
            if show_plays_column {
                content_row = content_row.push(
                    container(slot_list_text(
                        Noun::PLAY.count(play_count),
                        duration_size,
                        style.subtext_color,
                    ))
                    .width(Length::FillPortion(10).min(least.plays))
                    .align_x(Alignment::End)
                    .align_y(Alignment::Center)
                    .boxed(),
                );
            }

            // 7. Heart Icon - use reusable component, with symmetric padding
            // for centering (user-toggleable via columns dropdown).
            if show_love_column {
                content_row = content_row.push(
                    container({
                        use crate::widgets::slot_list::{
                            FavoriteIconKind, slot_list_favorite_icon,
                        };
                        slot_list_favorite_icon(
                            starred,
                            style,
                            icon_size,
                            FavoriteIconKind::Heart,
                            Some(on_event(SongListRowEvent::ToggleLove(ctx.item_index))),
                        )
                    })
                    .width(Length::FillPortion(5).min(least.heart))
                    .padding(iced::Padding {
                        left: HEART_PADDING,
                        right: HEART_PADDING,
                        ..Default::default()
                    })
                    .align_x(Alignment::Center)
                    .align_y(Alignment::Center)
                    .boxed(),
                );
            }

            let content = content_row
                .padding(iced::Padding {
                    left: SLOT_LIST_SLOT_PADDING,
                    right: row_right_padding,
                    top: 4.0,
                    bottom: 4.0,
                })
                .height(Length::Fill);

            let button = song_row_button(content, style, &ctx, stable_viewport, on_event);
            // Wrap in caller-provided context menu chrome (per-row owned clone).
            build_context_menu(button, ctx.item_index)
        });

        // Intentionally bypasses `wrap_with_select_column_for`: selection here
        // routes through the pane's `SongListRowEvent::Slot` event channel via a
        // captured `on_event_select` closure, not a plain fn-pointer, so the
        // context-driven convenience wrapper cannot express it. Stays on the
        // base helper directly, mirroring how `for_slot_list` itself stays
        // per-call for the same reason.
        crate::widgets::slot_list::wrap_with_select_column(
            column_visibility.select,
            ctx.is_selected,
            ctx.item_index,
            move |idx| {
                on_event_select(SongListRowEvent::Slot(
                    SlotListPageMessage::SelectionToggle(idx),
                ))
            },
            responsive_row.boxed(),
        )
    };

    let hover = {
        let enter = on_event.clone();
        let exit = on_event.clone();
        crate::widgets::slot_list::SlotHoverCallback::new(
            move |h| {
                enter(SongListRowEvent::Slot(SlotListPageMessage::HoverEnterSlot(
                    h,
                )))
            },
            move |h| {
                exit(SongListRowEvent::Slot(SlotListPageMessage::HoverExitSlot(
                    h,
                )))
            },
        )
    };
    let on_drag = on_event.clone();
    let on_drag = move |d| on_drag(SongListRowEvent::Drag(d));
    let on_slot = on_event.clone();
    let on_slot = move |m| on_slot(SongListRowEvent::Slot(m));

    // Build slot list content: always use DragColumn so we detect drag attempts
    // (toast shown if drag is disabled for current sort/search state)
    let slot_list_content = if let Some(list) = slot_list.list() {
        let header = |group: usize, album: &ListGroup, chrome: RowChrome| -> Element<'a, M> {
            let Some(heading) = headings.get(&group) else {
                return iced::widget::Space::new().boxed();
            };
            let cover = column_visibility.thumbnail.then(|| {
                songs
                    .get(album.items.start)
                    .and_then(crate::views::song_cover_key)
                    .and_then(|key| crate::views::mini_or_placeholder(album_art, placeholders, key))
            });
            let selected = album
                .items
                .clone()
                .all(|item| slot_list.selected_indices.contains(&item));
            let select = on_slot(SlotListPageMessage::SelectRange(
                album.items.clone(),
                list_config.modifiers,
            ));
            let links = on_link
                .filter(|_| crate::theme::is_slot_text_links())
                .zip(songs.get(album.items.start))
                .map(|(open, song)| {
                    // The artist's page only where the header names the songs'
                    // own artist: `artist_id` is the track's.
                    let artist = (heading.artist == song.artist)
                        .then(|| open(SongRowLink::Artist(song.artist_id.clone())));
                    (open(SongRowLink::Album(song.album_id.clone())), artist)
                });
            let content = album_header(heading, album, cover, selected, links, select, chrome);
            match &album_menu {
                Some(menu) => menu(content, album.items.clone()),
                None => content,
            }
        };
        crate::widgets::list_view::list_view_with_drag(
            slot_list,
            list.viewport(),
            songs,
            list_config,
            on_slot.clone(),
            on_drag,
            hover,
            drop_indicator_slot,
            &header,
            render_item,
        )
    } else {
        crate::widgets::slot_list::slot_list_view_with_drag(
            slot_list,
            songs,
            list_config,
            on_slot(SlotListPageMessage::NavigateUp),
            on_slot(SlotListPageMessage::NavigateDown),
            crate::views::scroll_seek_msg(songs.len(), on_slot),
            on_drag,
            Some(hover),
            drop_indicator_slot,
            render_item,
        )
    };

    // Wrap slot list content with standard background (prevents color bleed-through)
    use crate::widgets::slot_list::slot_list_background_container;
    slot_list_background_container(slot_list_content)
}

/// A song row's content as the button it is: the row's ground, its click, and
/// the breathing glow (pulsing inner glow + travelling shimmer) over the
/// now-playing one, a no-op pass-through on any other.
fn song_row_button<'a, M: Clone + 'static>(
    content: impl iced::Widget<M, iced::Theme, iced::Renderer> + 'a,
    style: crate::widgets::slot_list::SlotListSlotStyle,
    ctx: &SlotListRowContext,
    stable_viewport: bool,
    on_event: impl Fn(SongListRowEvent) -> M + 'a,
) -> Element<'a, M> {
    let clickable = container(content)
        .style(move |_theme| style.to_container_style())
        .width(Length::Fill);
    let slot_button =
        crate::widgets::slot_list::primary_slot_button(clickable, ctx, stable_viewport, move |m| {
            on_event(SongListRowEvent::Slot(m))
        });
    crate::widgets::slot_list::glow_overlay(slot_button, style, ctx)
}

/// The room an album header's name and artist keep before its count gives way:
/// the wider one's own width, or the least a one-line song's title gets where
/// that is less.
fn header_text_least(album: &str, artist: &str, sizes: &SlotListRowMetrics) -> f32 {
    let bold = crate::theme::weighted_ui_font(iced::font::Weight::Bold);
    let album = text_width(album, TextFace::new(sizes.title_size_lg, bold));
    let artist = text_width(
        artist,
        TextFace::new(sizes.subtitle_size, crate::theme::ui_font()),
    );
    album
        .max(artist)
        .min(OneLineSizes::title_least(sizes.title_size_lg))
}

/// An album's header: its cover, name and artist, with the songs' count and
/// running time at the far end. In a narrow list the time makes room for the
/// name, then the count ([`header_text_least`]). The whole header is one button that selects
/// the album; `links` are the album's and the artist's pages.
fn album_header<'a, M: Clone + 'static>(
    heading: &AlbumHeading,
    album: &ListGroup,
    cover: Option<Option<&'a iced::widget::image::Handle>>,
    selected: bool,
    links: Option<(M, Option<M>)>,
    select: M,
    chrome: RowChrome,
) -> Element<'a, M> {
    use crate::widgets::slot_list::{
        SLOT_LIST_SLOT_PADDING, SlotListSlotStyle, slot_list_artwork_column, slot_list_text,
        slot_list_text_column,
    };

    // A raised row: the step an expanded album's children take in the library
    // views, with the ring a selected row wears.
    let style = SlotListSlotStyle::for_slot(false, false, false, selected, true, 1.0, 1);
    let card = chrome.height - chrome.card_padding.y();
    let type_size = SlotListRowMetrics::from_row(crate::theme::slot_row_height());
    let (album_link, artist_link) = links.map_or((None, None), |(a, b)| (Some(a), b));

    // Spacing the parts carry themselves: the row that lets the count give way
    // sets them edge to edge.
    let gap = |left: f32, right: f32| iced::Padding {
        left,
        right,
        ..iced::Padding::ZERO
    };
    let lead: Element<'a, M> = match cover {
        Some(cover) => container(slot_list_artwork_column(
            cover,
            (card - 12.0).max(32.0),
            true,
            false,
            1.0,
        ))
        .padding(gap(0.0, SLOT_LIST_SLOT_PADDING))
        .boxed(),
        None => iced::widget::Space::new().boxed(),
    };
    let title = if heading.album.is_empty() {
        "Unknown Album".to_string()
    } else {
        heading.album.clone()
    };
    let least = header_text_least(&title, &heading.artist, &type_size);
    let text = slot_list_text_column(
        SlotTextColumn {
            title,
            title_on_press: album_link,
            title_size: type_size.title_size_lg,
            subtitle: heading.artist.clone(),
            subtitle_on_press: artist_link,
            subtitle_size: type_size.subtitle_size,
            is_bold: true,
        },
        style,
        1,
    );
    let count = Noun::SONG.count(album.items.len());
    let time = nokkvi_data::utils::formatters::format_duration_short(album.seconds as f64);
    let tail = |label: String| {
        container(slot_list_text(
            label,
            type_size.metadata_size,
            style.subtext_color,
        ))
        .padding(gap(SLOT_LIST_SLOT_PADDING, 0.0))
        .boxed()
    };
    let content =
        TailRow::new(lead, text, tail(format!("{count} · {time}")), least).short_tail(tail(count));
    let body = container(content)
        .width(Length::Fill)
        .height(Length::Fill)
        .padding(iced::Padding {
            left: SLOT_LIST_SLOT_PADDING,
            right: 12.0,
            top: 4.0,
            bottom: 4.0,
        })
        .style(move |_| style.to_container_style());
    crate::widgets::slot_list::make_slot_button(body, select, chrome.card_padding)
}

#[cfg(test)]
mod tests {
    use super::*;

    const WIDE_PANEL: f32 = 1200.0;

    /// Collects the texts a widget shows.
    struct Texts(Vec<String>);

    impl iced::advanced::widget::Operation for Texts {
        fn traverse(
            &mut self,
            operate: &mut dyn FnMut(&mut dyn iced::advanced::widget::Operation),
        ) {
            operate(self);
        }

        fn text(
            &mut self,
            _id: Option<&iced::advanced::widget::Id>,
            _bounds: iced::Rectangle,
            text: &mut dyn iced::advanced::widget::operation::Text,
        ) {
            self.0.push(text.text().to_string());
        }
    }

    /// What the header of a seven-song album says at `width`.
    fn header_says(
        renderer: &iced::Renderer,
        album: &str,
        artist: &str,
        width: f32,
    ) -> Vec<String> {
        use iced::advanced::{Layout, Widget as _, layout::Limits, widget::Tree};
        let heading = AlbumHeading {
            album: album.to_string(),
            artist: artist.to_string(),
            numbered: true,
        };
        let songs: Vec<_> = (0..7)
            .map(|key| crate::widgets::list_layout::ListItem {
                key,
                album_id: "a",
                disc: None,
                seconds: if key == 0 { 354 } else { 334 },
                plays: 0,
            })
            .collect();
        let metrics =
            crate::widgets::list_view::list_metrics(1.0, Default::default(), Default::default());
        let layout = crate::widgets::list_layout::ListLayout::new(&songs, metrics, true);
        let chrome = RowChrome::new(&SlotListConfig::default(), 56.0);
        let group = &layout.groups()[0];
        let mut header = album_header(&heading, group, Some(None), false, None, (), chrome);
        let mut tree = Tree::new(&header);
        tree.diff(&mut header);
        let size = iced::Size::new(width, 56.0);
        header.layout(&mut tree, renderer, &Limits::new(iced::Size::ZERO, size));
        let layout = Layout::new(tree.size);
        let mut texts = Texts(Vec::new());
        header.operate(
            &mut tree,
            layout,
            &iced::Rectangle::with_size(size),
            renderer,
            &mut texts,
        );
        texts.0
    }

    /// In a narrow list the album's name comes first: the running time makes
    /// room for it, then the count. A name that fits beside both keeps both.
    #[tokio::test]
    async fn an_albums_name_outlasts_its_count() {
        let renderer = crate::test_helpers::software_renderer().await;
        let _sizes = crate::theme::THEME_MODE_LOCK.lock();
        let prior = crate::theme::slot_row_height_variant();
        crate::theme::set_slot_row_height(
            nokkvi_data::types::player_settings::SlotRowHeight::Compact,
        );
        let long = "Music for the Uninvited and a Few Friends";
        let says = |album: &str, artist: &str, width: f32| {
            header_says(&renderer, album, artist, width)
                .into_iter()
                .find(|text| text.starts_with("7 songs"))
                .unwrap_or_default()
        };
        assert_eq!(says(long, "Leon Vynehall", 516.0), "7 songs · 39m 18s");
        let forms: Vec<String> = (100..516)
            .rev()
            .map(|width| says(long, "Leon Vynehall", width as f32))
            .collect();
        let mut forms = forms;
        forms.dedup();
        assert_eq!(forms, ["7 songs · 39m 18s", "7 songs", ""]);
        assert_eq!(says("Ys", "Björk", 260.0), "7 songs · 39m 18s");
        assert_eq!(says(long, "Björk", 290.0), "7 songs");
        // An artist the count would cut short counts as much as the name.
        assert_eq!(says("Ys", long, 290.0), "7 songs");
        crate::theme::set_slot_row_height(prior);
    }

    #[test]
    fn rating_column_visible_for_all_sort_modes() {
        for sort in QueueSortMode::all() {
            assert!(
                rating_column_visible(Some(sort), WIDE_PANEL, true),
                "stars column should render for sort mode {sort:?}"
            );
        }
    }

    #[test]
    fn rating_column_hidden_below_breakpoint() {
        for sort in QueueSortMode::all() {
            assert!(
                !rating_column_visible(Some(sort), BREAKPOINT_HIDE_QUEUE_STARS - 1.0, true),
                "stars column should hide below breakpoint for {sort:?}"
            );
        }
    }

    #[test]
    fn rating_column_visible_at_breakpoint() {
        // Boundary is `>=`: the exact breakpoint width keeps stars visible.
        for sort in QueueSortMode::all() {
            assert!(
                rating_column_visible(Some(sort), BREAKPOINT_HIDE_QUEUE_STARS, true),
                "stars column should remain visible at exact breakpoint for {sort:?}"
            );
        }
    }

    #[test]
    fn rating_column_responsive_overrides_sort_mode() {
        // Width wins over sort mode: even Rating sort hides when too narrow.
        assert!(!rating_column_visible(
            Some(QueueSortMode::Rating),
            BREAKPOINT_HIDE_QUEUE_STARS - 1.0,
            true,
        ));
    }

    #[test]
    fn rating_column_user_toggle_off_overrides_wide_panel() {
        // User toggle wins over width: a wide panel still hides stars when
        // the user has toggled them off.
        for sort in QueueSortMode::all() {
            assert!(
                !rating_column_visible(Some(sort), WIDE_PANEL, false),
                "user toggle off should hide stars even at wide panel ({sort:?})"
            );
        }
    }

    #[test]
    fn rating_column_responsive_still_hides_when_user_visible_true() {
        // The two gates AND together: user wants stars visible, but the
        // panel is too narrow → still hidden.
        assert!(!rating_column_visible(
            Some(QueueSortMode::Album),
            BREAKPOINT_HIDE_QUEUE_STARS - 1.0,
            true,
        ));
    }

    #[test]
    fn album_column_visible_follows_user_toggle() {
        assert!(album_column_visible(true));
        assert!(!album_column_visible(false));
    }

    #[test]
    fn duration_column_visible_follows_user_toggle() {
        assert!(duration_column_visible(true));
        assert!(!duration_column_visible(false));
    }

    #[test]
    fn plays_column_visible_auto_shows_on_most_played() {
        // Sort overrides the user toggle: MostPlayed always shows, regardless of toggle.
        assert!(plays_column_visible(Some(QueueSortMode::MostPlayed), false));
        assert!(plays_column_visible(Some(QueueSortMode::MostPlayed), true));
    }

    #[test]
    fn plays_column_visible_follows_user_toggle_for_other_sorts() {
        assert!(!plays_column_visible(Some(QueueSortMode::Title), false));
        assert!(plays_column_visible(Some(QueueSortMode::Title), true));
        assert!(!plays_column_visible(Some(QueueSortMode::Rating), false));
        assert!(plays_column_visible(Some(QueueSortMode::Rating), true));
    }

    #[test]
    fn plays_column_unsorted_does_not_auto_show() {
        // Unsorted (None): the remembered mode never auto-shows the plays
        // column — only the user toggle can.
        assert!(!plays_column_visible(None, false));
        assert!(plays_column_visible(None, true));
    }

    #[test]
    fn genre_column_visible_auto_shows_on_genre_sort() {
        assert!(genre_column_visible(Some(QueueSortMode::Genre), false));
        assert!(genre_column_visible(Some(QueueSortMode::Genre), true));
    }

    #[test]
    fn genre_column_visible_follows_user_toggle_for_other_sorts() {
        assert!(!genre_column_visible(Some(QueueSortMode::Title), false));
        assert!(genre_column_visible(Some(QueueSortMode::Title), true));
        assert!(!genre_column_visible(
            Some(QueueSortMode::MostPlayed),
            false
        ));
        assert!(genre_column_visible(Some(QueueSortMode::MostPlayed), true));
    }

    #[test]
    fn genre_column_unsorted_does_not_auto_show() {
        // Unsorted (None): no genre auto-show; user toggle still wins.
        assert!(!genre_column_visible(None, false));
        assert!(genre_column_visible(None, true));
    }
}
