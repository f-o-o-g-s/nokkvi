//! The History view's toolbar, its rows as slots and its artwork panel.

use iced::{
    Alignment, Element, Length, Widget as _,
    widget::{Row, Space, column, container, text},
};
use nokkvi_data::{
    backend::songs::SongUIViewData,
    services::listenbrainz_history::ListensError,
    types::{
        day_picker::DayPicker,
        history::{Day, HistorySource, PlayTrack, clock_text},
        history_rows::HistoryRow,
        list_columns::HistoryListColumn,
        name_set::Named as _,
    },
    utils::{formatters, noun::Noun},
};

use super::{
    super::{
        line_columns::LineColumns,
        list_menu::ListMenuTitle as _,
        one_line_row::{HEART_PADDING, RowSizes, SongCell, SongFigures, SongTicks, song_columns},
        song_cover_key,
    },
    HistoryColumn, HistoryMessage, HistoryPage, HistoryToolbarData, HistoryViewData,
    list::{DrawnFrom, day_line, missing_tag, more_line, row_with_menu, run_tail, run_tail_width},
};
use crate::{
    View,
    app_message::Message,
    state::{HistoryLoad, PanelText},
    theme,
    widgets::{
        self, SlotListPageMessage,
        base_slot_list_layout::{
            ArtworkPanelParts, BaseSlotListLayoutConfig, PanelShape,
            base_slot_list_layout_with_handle, single_artwork_panel_pilled,
        },
        checkbox_dropdown::{HeaderMenu, MenuChoice},
        context_menu::{LibraryContextEntry, PanelMenuEntry},
        link_text::LinkText,
        month_menu::DayMenu,
        slot_list::{
            FavoriteIconKind, RowChrome, SLOT_LIST_INDEX_WIDTH, SLOT_LIST_SLOT_PADDING,
            SlotHoverCallback, SlotListConfig, SlotListRowContext, SlotTextColumn,
            beside_select_column, primary_slot_button, slot_list_artwork_column,
            slot_list_background_container, slot_list_clock_column, slot_list_favorite_icon,
            slot_list_star_rating, slot_list_text, slot_list_text_column_tagged,
            slot_list_view_with_scroll, wrap_with_select_column_for,
        },
        text_measure::{TextFace, text_width},
        view_header::{HeaderButton, MoreMenu, ViewHeaderConfig},
    },
};

/// The one order there is, in the sort's place.
const ORDER: &str = "Newest First";

const ALBUM_PORTION: u16 = 22;
const STARS_PORTION: u16 = 11;
const PLAYS_PORTION: u16 = 13;
const DURATION_PORTION: u16 = 10;
const LOVE_PORTION: u16 = 5;

/// What the slots would show and the room it takes, the same for every row on
/// screen so that their columns line up.
#[derive(Debug, Clone, Copy)]
struct SlotLine {
    ticks: SongTicks,
    /// What the album's column holds: the album over the genre, or one alone.
    album: bool,
    genre: bool,
    sizes: RowSizes,
    figures: SongFigures,
}

impl SlotLine {
    /// The columns of a row `width` px wide: in a narrow one they leave for the
    /// title in the list's order.
    fn columns(&self, width: f32) -> LineColumns<SongCell> {
        song_columns(width, &self.sizes, &self.figures, self.ticks, None)
    }
}

/// `content` for a row's own width, which the select column, the scrollbar and
/// a card's margin have taken their part of.
fn by_width<'a>(
    content: impl Fn(f32) -> Element<'a, HistoryMessage> + 'a,
) -> Element<'a, HistoryMessage> {
    iced::widget::responsive(move |size| content(size.width)).boxed()
}

/// The bar over the rows while they are one song's plays: its name on a button
/// that shows everything again. `names_log` where the user picked ListenBrainz's
/// plays: these are the server's, and there are others of them.
pub(crate) fn plays_of_bar<'a>(title: &str, names_log: bool) -> Element<'a, HistoryMessage> {
    use widgets::slot_list::SELECT_HEADER_HEIGHT;
    const LETTERS: f32 = 12.0;
    const ICON: f32 = 13.0;
    /// The button without its title.
    const AROUND: f32 = 140.0;
    const LOG: &str = "from the server's log";
    let log_width = if names_log {
        text_width(LOG, TextFace::new(LETTERS, theme::ui_font())).ceil() + 6.0
    } else {
        0.0
    };
    let title = title.to_owned();
    let bar = iced::widget::responsive(move |size| {
        let icon = |path, ink| {
            crate::embedded_svg::svg_widget(path)
                .width(Length::Fixed(ICON))
                .height(Length::Fixed(ICON))
                .style(move |_theme, _status| iced::widget::svg::Style { color: Some(ink) })
                .boxed()
        };
        let name = slot_list_text(title.clone(), LETTERS, theme::fg0());
        let line = Row::<Element<'_, HistoryMessage>>::new()
            .push(icon("assets/icons/clock.svg", theme::accent_bright()))
            .push(slot_list_text("Plays of", LETTERS, theme::fg3()).boxed())
            .push(
                container(name)
                    .width(Length::Shrink.max((size.width - AROUND - log_width).max(40.0)))
                    .boxed(),
            )
            .extend(names_log.then(|| slot_list_text(LOG, LETTERS, theme::fg3()).boxed()))
            .push(icon("assets/icons/x.svg", theme::fg3()))
            .spacing(6.0)
            .align_y(Alignment::Center)
            .height(Length::Fill)
            .padding([0.0, 8.0]);
        let button = container(line)
            .height(Length::Fill)
            .style(|_theme| container::Style {
                background: Some(theme::bg1().into()),
                border: iced::Border {
                    radius: theme::ui_radius_sm(),
                    ..Default::default()
                },
                ..Default::default()
            });
        let button = iced::widget::mouse_area(widgets::hover_overlay::HoverOverlay::new(button))
            .on_press(HistoryMessage::ShowAllPlays)
            .interaction(iced::mouse::Interaction::Pointer);
        container(button)
            .padding([2.0, 4.0])
            .height(Length::Fill)
            .boxed()
    });
    container(bar)
        .height(Length::Fixed(SELECT_HEADER_HEIGHT))
        .width(Length::Fill)
        .style(|_theme| container::Style {
            background: Some(theme::bg0_soft().into()),
            ..Default::default()
        })
        .boxed()
}

/// The calendar that jumps to a day. Its days are those on show, so a search
/// lights the days it found something on.
pub(crate) fn calendar<'a>(page: &HistoryToolbarData<'a>) -> HeaderMenu<'a, HistoryMessage> {
    let (days, day_shown) = (page.days, page.day_shown);
    HeaderMenu::days(
        "assets/icons/calendar.svg",
        "Jump to a Day",
        View::History,
        page.open_menu,
        move || {
            let today = Day::today();
            let (first, last) = days.unwrap_or((today, today));
            DayMenu {
                picker: DayPicker::new(first, last, day_shown),
                on_pick: |day, _| Message::History(HistoryMessage::JumpToDay(day)),
                on_ask: |month| Message::History(HistoryMessage::CountMonth(month)),
            }
        },
        HistoryMessage::SetOpenMenu,
        HistoryMessage::DayPicker,
    )
}

/// Why ListenBrainz's plays can't be read, and what to do about it.
pub(crate) fn listens_trouble(error: &ListensError) -> String {
    match error {
        ListensError::Offline(_) => {
            "ListenBrainz can't be reached. Refresh to try again.".to_owned()
        }
        ListensError::RateLimited { retry_in } => {
            let seconds = Noun::new("second", "seconds").count(retry_in.as_secs().max(1));
            format!("ListenBrainz is busy. Refresh in {seconds} to try again.")
        }
        ListensError::ServerDown(_) => {
            "ListenBrainz is having trouble. Refresh to try again.".to_owned()
        }
        ListensError::TokenRefused => {
            "ListenBrainz doesn't accept the token. Set it again in Settings, under Playback."
                .to_owned()
        }
        ListensError::UnknownUser => {
            "ListenBrainz knows no user for the token. Set it again in Settings, under Playback."
                .to_owned()
        }
        ListensError::Refused { status, .. } => {
            format!("ListenBrainz refused the request (HTTP {status}). Refresh to try again.")
        }
        ListensError::Unreadable(_) => {
            "ListenBrainz sent an answer nokkvi can't read. Refresh to try again.".to_owned()
        }
    }
}

impl HistoryPage {
    pub(crate) fn toolbar<'a>(
        &'a self,
        data: &HistoryToolbarData<'a>,
    ) -> Element<'a, HistoryMessage> {
        widgets::view_header::view_header(self.toolbar_config(data))
    }

    /// What [`Self::toolbar`] is built from, which the state side reads too
    /// (`Nokkvi::line_tools_folded`).
    pub(crate) fn toolbar_config<'a>(
        &'a self,
        page: &HistoryToolbarData<'a>,
    ) -> ViewHeaderConfig<'a, String, HistoryMessage> {
        use HistoryMessage::SlotList;
        let data = &page.base;
        let listens = page.source == Some(HistorySource::ListenBrainz);
        // It would count the plays loaded, not all there are.
        let has_plays = !listens;
        let columns = HeaderMenu::view_columns(
            View::History,
            {
                let mut columns = self.column_visibility.dropdown_entries();
                columns.retain(|(column, ..)| match column {
                    HistoryColumn::Runs => false,
                    HistoryColumn::Plays => has_plays,
                    _ => true,
                });
                columns
            },
            HistoryMessage::ToggleColumnVisible,
            HistoryMessage::SetOpenMenu,
            data.columns_at,
        );
        let columns = data
            .list
            .menu_of(
                HistoryListColumn::ALL
                    .iter()
                    .copied()
                    .filter(|column| has_plays || *column != HistoryListColumn::Plays),
                columns,
                &self.list_columns,
                |_| None,
                HistoryMessage::List,
            )
            .led_by(
                MenuChoice {
                    title: "Albums Played in a Row",
                    options: [("Each Song", false), ("One Row", true)]
                        .map(|(label, runs)| {
                            let picked = self.column_visibility.runs == runs;
                            (HistoryMessage::ShowRuns(runs), label.into(), picked)
                        })
                        .into(),
                },
                HistoryListColumn::TITLE,
            );
        let columns = match page.source {
            Some(shown) => columns.led_by(
                MenuChoice {
                    title: "Plays From",
                    options: HistorySource::ALL
                        .map(|source| {
                            let picked = source == shown;
                            (
                                HistoryMessage::PickSource(source),
                                source.as_label().into(),
                                picked,
                            )
                        })
                        .into(),
                },
                HistoryListColumn::TITLE,
            ),
            None => columns,
        };
        let autohide = theme::is_autohide_toolbar();
        ViewHeaderConfig {
            room: data.room,
            current_view: ORDER.to_owned(),
            view_options: &[],
            sort_ascending: false,
            search_query: &self.common.search_query,
            filtered_count: data.shown,
            total_count: data.total,
            item_type: match (listens, page.whole) {
                (false, _) => Noun::PLAY,
                (true, true) => Noun::LISTEN,
                (true, false) => Noun::LISTEN_LOADED,
            },
            counted: data.counted,
            search_input_id: crate::views::HISTORY_SEARCH_ID,
            // Never sent: there is nothing to pick.
            on_view_selected: Box::new(|_| HistoryMessage::SetOpenMenu(None)),
            show_search: true,
            on_search_change: Box::new(|query| {
                SlotList(SlotListPageMessage::SearchQueryChanged(query))
            }),
            buttons: {
                let mut buttons = vec![
                    HeaderButton::Refresh(SlotList(SlotListPageMessage::RefreshViewData)),
                    HeaderButton::CenterOnPlaying(SlotList(SlotListPageMessage::CenterOnPlaying)),
                ];
                buttons.push(HeaderButton::Menu(calendar(page)));
                buttons.extend(data.layout_button(HistoryMessage::List));
                buttons.push(HeaderButton::Menu(columns));
                buttons
            },
            sort_actions: Vec::new(),
            on_roulette: None,
            on_hover_enter: autohide.then_some(SlotList(SlotListPageMessage::ToolbarHoverEnter)),
            on_hover_exit: autohide.then_some(SlotList(SlotListPageMessage::ToolbarHoverExit)),
            on_dropdown_open: None,
            on_dropdown_close: None,
            total_duration_secs: None,
            // Without it the collapsed strip shows a direction arrow, as if the
            // order could be turned.
            sort_placeholder: Some(ORDER),
            more: Some(MoreMenu::of(
                View::History,
                HistoryMessage::SetOpenMenu,
                data.more_at,
            )),
            // The log is a user's, and knows no libraries.
            library_picker: None,
        }
    }

    /// `toolbar` is `None` while something outside the page draws it.
    pub fn view<'a>(
        &'a self,
        data: HistoryViewData<'a>,
        toolbar: Option<HistoryToolbarData<'a>>,
    ) -> Element<'a, HistoryMessage> {
        let rows = &data.history.rows;
        let header = toolbar.map_or_else(widgets::view_header::header_left_out, |data| {
            self.toolbar(&data)
        });
        let header = match data.history.one_song() {
            Some(of) => column![header, plays_of_bar(&of.title, data.listens_picked)].boxed(),
            None => header,
        };
        let header = widgets::slot_list::compose_header_with_select(
            data.chrome.select_visible,
            self.select_all_state(data.history),
            HistoryMessage::SlotList(SlotListPageMessage::SelectAllToggle),
            header,
        );
        let layout = BaseSlotListLayoutConfig {
            window_width: data.chrome.pane_width,
            window_height: data.chrome.pane_height,
            show_artwork_column: data.chrome.show_artwork,
            slot_list_chrome: data.chrome.height(),
            bleed: data.bleed,
            in_pane: data.chrome.in_pane,
        };
        let beside_nothing = data.history.cover_song(None).is_none();
        if rows.is_empty() && beside_nothing {
            return widgets::base_slot_list_empty_state(header, self.empty_text(&data), &layout);
        }

        let config =
            SlotListConfig::with_dynamic_slots(data.chrome.pane_height, data.chrome.effective())
                .with_modifiers(data.modifiers);
        let content = match (data.columns, self.common.slot_list.list()) {
            // The song Show Plays was asked for stands beside the words.
            _ if rows.is_empty() => widgets::base_slot_list_empty_content(self.empty_text(&data)),
            (Some(ticks), Some(list)) => self.list(&data, list.viewport(), config, ticks),
            _ => self.slots(&data, &config),
        };
        // Unless the pane layout's Browsing Art pane draws it.
        let artwork = data.chrome.show_artwork.then(|| {
            let (open, position, on_change) = widgets::context_menu::artwork_panel_open_state(
                View::History,
                data.menus.open,
                HistoryMessage::SetOpenMenu,
            );
            self.artwork_panel(&data, PanelShape::FollowColumnMode)
                .with_menu(open, position, on_change)
        });
        base_slot_list_layout_with_handle(
            &layout,
            header,
            content,
            artwork,
            Some(HistoryMessage::ArtworkColumnDrag),
            Some(HistoryMessage::ArtworkColumnVerticalDrag),
        )
    }

    /// Why no row shows.
    pub(crate) fn empty_text(&self, data: &HistoryViewData<'_>) -> String {
        let history = data.history;
        if history.shows_loading() {
            return "Loading...".to_owned();
        }
        if history.known > 0 {
            if history.has_whole_log() {
                return self.common.empty_message(Noun::PLAY);
            }
            let loaded = widgets::count_with_commas(history.known, Noun::PLAY);
            return format!(
                "No match in the {loaded} loaded so far. \
                 Clear the search and scroll down to load more."
            );
        }
        if history.is_listens() {
            if let Some(trouble) = &history.listens.trouble {
                return listens_trouble(trouble);
            }
            // It failed otherwise where the server gave no songs for the plays.
            if history.load != HistoryLoad::Failed {
                return "No plays on ListenBrainz yet.".to_owned();
            }
        }
        if let (HistoryLoad::Ready, Some(of)) = (history.load, history.one_song()) {
            return format!("No plays of \"{}\" in the server's log.", of.title);
        }
        match history.load {
            HistoryLoad::ServerTooOld => {
                let needs = "The history needs Navidrome 0.64 or newer on the server.";
                if history.listens_token.is_none() {
                    needs.to_owned()
                } else {
                    format!(
                        "{needs} For those you have there, pick ListenBrainz in the columns menu."
                    )
                }
            }
            HistoryLoad::Failed => "Couldn't load the history. Refresh to try again.".to_owned(),
            HistoryLoad::Idle | HistoryLoad::Loading | HistoryLoad::Ready => {
                "No plays yet. The server logs each song you play, unless its \
                 EnableScrobbleHistory setting is off. Radio isn't logged."
                    .to_owned()
            }
        }
    }

    fn slots<'a>(
        &'a self,
        data: &HistoryViewData<'a>,
        config: &SlotListConfig,
    ) -> Element<'a, HistoryMessage> {
        let from = DrawnFrom::new(data);
        let rows = &data.history.rows[..];
        let line = self.slot_line(from, config);
        let select = data.chrome.select_visible;
        let stable_viewport = data.stable_viewport;
        let list = slot_list_view_with_scroll(
            &self.common.slot_list,
            rows,
            config,
            HistoryMessage::SlotList(SlotListPageMessage::NavigateUp),
            HistoryMessage::SlotList(SlotListPageMessage::NavigateDown),
            crate::views::scroll_seek_msg(rows.len(), HistoryMessage::SlotList),
            Some(SlotHoverCallback::for_slot_list(HistoryMessage::SlotList)),
            |row, ctx| {
                let content = match row {
                    HistoryRow::Day {
                        day, plays, folded, ..
                    } => day_line(*day, *plays, *folded, from, &ctx),
                    HistoryRow::More => more_line(from, &ctx),
                    HistoryRow::Run { .. } | HistoryRow::Play(_) | HistoryRow::InRun(_) => {
                        let row = *row;
                        by_width(move |width| match row {
                            HistoryRow::Run { open, .. } => {
                                run_slot(&row, open, from, &line, width, &ctx)
                            }
                            HistoryRow::Play(play) => play_slot(play, 0, from, &line, width, &ctx),
                            HistoryRow::InRun(play) => play_slot(play, 1, from, &line, width, &ctx),
                            // Drawn above.
                            HistoryRow::Day { .. } | HistoryRow::More => Space::new().boxed(),
                        })
                    }
                };
                let button =
                    primary_slot_button(content, &ctx, stable_viewport, HistoryMessage::SlotList);
                let button = row_with_menu(row, button, ctx.item_index, from);
                if select && !row.takes_tick() {
                    return beside_select_column(button);
                }
                wrap_with_select_column_for(select, &ctx, HistoryMessage::SlotList, button)
            },
        );
        slot_list_background_container(list)
    }

    /// The columns ticked, sized by the songs near those on screen.
    fn slot_line(&self, from: DrawnFrom<'_>, config: &SlotListConfig) -> SlotLine {
        let history = from.history;
        let vis = self.column_visibility;
        let m = RowChrome::new(config, config.row_height()).metrics;
        let sizes = RowSizes {
            title: m.title_size_lg,
            artist: m.subtitle_size,
            small: m.metadata_size,
            star: m.title_size,
            heart: m.star_size,
            cover: m.artwork_size,
        };
        let plays = vis.plays && !history.is_listens();
        let near = (self.common.slot_list).prefetch_indices(history.rows.len());
        let (longest, most) =
            near.filter_map(|row| history.song_at(row))
                .fold((600, 10), |(longest, most), song| {
                    let count = if plays {
                        history.plays_of(&song.song.id)
                    } else {
                        0
                    };
                    (song.song.duration.max(longest), count.max(most))
                });
        SlotLine {
            ticks: SongTicks {
                index: vis.time,
                cover: vis.thumbnail,
                album: vis.album || vis.genre,
                genre: false,
                stars: vis.stars,
                time: vis.duration,
                plays,
                heart: vis.love,
            },
            album: vis.album,
            genre: vis.genre,
            sizes,
            figures: SongFigures {
                index: sizes.figures("00:00").max(SLOT_LIST_INDEX_WIDTH),
                number: None,
                time: sizes.figures(&formatters::format_time(longest)),
                plays: sizes.figures(&Noun::PLAY.count(most)),
            },
        }
    }

    /// The cover of the play at the cursor over what the log says of it; on a
    /// day's heading the day's newest.
    pub(crate) fn artwork_panel<'a>(
        &'a self,
        data: &HistoryViewData<'a>,
        shape: PanelShape,
    ) -> ArtworkPanelParts<'a, HistoryMessage> {
        let history = data.history;
        let song = history.cover_song(self.common.get_center_item_index(history.rows.len()));
        let key = song.and_then(song_cover_key);
        let cover = key.and_then(|key| {
            crate::views::panel_cover(data.large_artwork, data.album_art, data.placeholders, key)
        });
        let menu = key
            .map(|key| {
                PanelMenuEntry::refresh_artwork(HistoryMessage::RefreshArtwork(key.to_owned()))
            })
            .into_iter()
            .collect();
        let pill = (history.panel())
            .filter(|_| theme::songs_artwork_overlay())
            .map(panel_text);
        ArtworkPanelParts {
            panel: single_artwork_panel_pilled(cover, shape, pill),
            menu,
        }
    }
}

/// A run of an album: when it began, the album, and [`run_tail`].
fn run_slot<'a>(
    row: &HistoryRow,
    open: bool,
    from: DrawnFrom<'a>,
    slot_line: &SlotLine,
    width: f32,
    ctx: &SlotListRowContext,
) -> Element<'a, HistoryMessage> {
    let Some(said) = from.history.run_said(row) else {
        return Space::new().boxed();
    };
    let song = SongUIViewData::from(said.song.clone());
    let columns = slot_line.columns(width);
    let m = ctx.metrics;
    let style = ctx.slot_style(false, false, 0);
    let sizes = &slot_line.sizes;
    // The name needs its room first: the tail stands where the columns do in a
    // play's row, and is wider than those that are left in a narrow one. The
    // artist is on a line of its own, so the name takes less than in a list.
    let lead: f32 = [columns.index, columns.lead]
        .into_iter()
        .flatten()
        .map(|cell| cell + 6.0)
        .sum();
    let around = SLOT_LIST_SLOT_PADDING + lead + 6.0 + 4.0;
    let name = width - around - run_tail_width(&said, sizes, ctx);
    let until = columns.whole && name >= RowSizes::title_least_beside_sorted(sizes.title);
    let mut line = Row::<Element<'a, HistoryMessage>>::new()
        .spacing(6.0)
        .align_y(Alignment::Center);
    if let Some(clock) = columns.index {
        line = line.push(slot_list_clock_column(
            clock_text(said.from),
            clock,
            m.metadata_size,
            style,
            ctx.opacity,
        ));
    }
    if columns.cover {
        line = line.push(slot_list_artwork_column(
            song_cover_key(&song).and_then(|key| from.covers.get(key)),
            m.artwork_size,
            ctx.is_center,
            false,
            ctx.opacity,
        ));
    }
    line = line.push(slot_list_text_column_tagged(
        SlotTextColumn {
            title: song.album.clone(),
            title_on_press: song
                .album_id
                .clone()
                .map(HistoryMessage::NavigateAndExpandAlbum),
            title_size: m.title_size_lg,
            subtitle: said.artist.to_owned(),
            subtitle_on_press: said
                .artist_id
                .map(|id| HistoryMessage::NavigateAndExpandArtist(id.to_owned())),
            subtitle_size: m.subtitle_size,
            is_bold: ctx.is_center,
        },
        Vec::new(),
        style,
        100,
    ));
    let content = line
        .push(run_tail(&said, open, until, ctx))
        .padding(iced::Padding {
            left: SLOT_LIST_SLOT_PADDING,
            right: 4.0,
            top: 4.0,
            bottom: 4.0,
        })
        .height(Length::Fill);
    container(content)
        .style(move |_theme| style.to_container_style())
        .width(Length::Fill)
        .boxed()
}

fn play_slot<'a>(
    play: usize,
    depth: u8,
    from: DrawnFrom<'a>,
    slot_line: &SlotLine,
    width: f32,
    ctx: &SlotListRowContext,
) -> Element<'a, HistoryMessage> {
    let Some(played) = from.history.plays.get(play) else {
        return Space::new().boxed();
    };
    // A listen the library has no song for says its own words, and its
    // cells stay empty.
    let (song, missing, known) = match &played.track {
        PlayTrack::Unmatched(text) => (
            SongUIViewData::from(nokkvi_data::types::song::Song {
                title: text.title.clone(),
                artist: text.artist.clone(),
                album: text.album.clone().unwrap_or_default(),
                ..Default::default()
            }),
            false,
            false,
        ),
        PlayTrack::Library(_) => match from.history.song_of(play) {
            Some(song) => (from.row_song(song), song.file_missing, true),
            None => return Space::new().boxed(),
        },
    };
    let columns = slot_line.columns(width);
    let shows = |cell| columns.shows(cell);
    let sizes = &slot_line.sizes;
    let index = ctx.item_index;
    let m = ctx.metrics;
    let style = ctx.slot_style(false, false, depth);
    // A share of the row, but never less than its figures need.
    let figures = |figures: String, portion: u16, least: f32| {
        container(slot_list_text(
            figures,
            m.metadata_size,
            style.subtext_color,
        ))
        .width(Length::FillPortion(portion).min(least))
        .height(Length::Fill)
        .align_x(Alignment::End)
        .align_y(Alignment::Center)
        .boxed()
    };
    let consumed: u16 = [
        (shows(SongCell::Album), ALBUM_PORTION),
        (shows(SongCell::Stars), STARS_PORTION),
        (shows(SongCell::Plays), PLAYS_PORTION),
        (shows(SongCell::Time), DURATION_PORTION),
        (shows(SongCell::Heart), LOVE_PORTION),
    ]
    .into_iter()
    .filter_map(|(shown, portion)| shown.then_some(portion))
    .sum();

    let mut row = Row::<Element<'a, HistoryMessage>>::new()
        .spacing(6.0)
        .align_y(Alignment::Center);
    if let Some(clock) = columns.index {
        row = row.push(slot_list_clock_column(
            clock_text(played.at),
            clock,
            m.metadata_size,
            style,
            ctx.opacity,
        ));
    }
    if columns.cover {
        row = row.push(slot_list_artwork_column(
            song_cover_key(&song).and_then(|key| from.covers.get(key)),
            m.artwork_size,
            ctx.is_center,
            false,
            ctx.opacity,
        ));
    }
    row = row.push(slot_list_text_column_tagged(
        SlotTextColumn {
            title: song.title.clone(),
            title_on_press: known.then_some(HistoryMessage::ContextMenuAction(
                index,
                LibraryContextEntry::GetInfo,
            )),
            title_size: m.title_size_lg,
            subtitle: song.artist.clone(),
            subtitle_on_press: song
                .artist_id
                .clone()
                .map(HistoryMessage::NavigateAndExpandArtist),
            subtitle_size: m.subtitle_size,
            is_bold: ctx.is_center,
        },
        missing.then(missing_tag).into_iter().collect(),
        style,
        100_u16.saturating_sub(consumed).max(20),
    ));
    if shows(SongCell::Album) {
        let links = theme::is_slot_text_links();
        let link = |label: String, size: f32, press: Option<HistoryMessage>| {
            LinkText::new(label)
                .size(size)
                .color(style.subtext_color)
                .hover_color(style.hover_text_color)
                .font(theme::ui_font())
                .on_press(press.filter(|_| links))
                .boxed()
        };
        let genre = song.genre.clone().filter(|genre| !genre.is_empty());
        let album = slot_line.album.then(|| {
            let press = song
                .album_id
                .clone()
                .map(HistoryMessage::NavigateAndExpandAlbum);
            link(song.album.clone(), m.metadata_size, press)
        });
        let genre = slot_line.genre.then(|| {
            let size = if slot_line.album {
                m.genre_stack_size
            } else {
                m.metadata_size
            };
            let name = genre.clone().unwrap_or_else(|| "Unknown".to_owned());
            link(
                name,
                size,
                genre.map(HistoryMessage::NavigateAndExpandGenre),
            )
        });
        let names = iced::widget::Column::<Element<'a, HistoryMessage>>::new()
            .extend(album.into_iter().chain(genre))
            .spacing(widgets::slot_list::SLOT_LIST_STACK_SPACING);
        row = row.push(
            container(names)
                .width(Length::FillPortion(ALBUM_PORTION))
                .height(Length::Fill)
                .clip(true)
                .align_y(Alignment::Center)
                .boxed(),
        );
    }
    if shows(SongCell::Stars) {
        row = row.push(slot_list_star_rating(
            song.rating.unwrap_or(0).min(5) as usize,
            m.title_size,
            style,
            Some(STARS_PORTION),
            known.then_some(move |star: usize| HistoryMessage::ClickSetRating(index, star)),
        ));
    }
    if shows(SongCell::Plays) {
        let plays = Noun::PLAY.count(song.play_count.unwrap_or(0));
        row = row.push(figures(
            if known { plays } else { String::new() },
            PLAYS_PORTION,
            slot_line.figures.plays,
        ));
    }
    if shows(SongCell::Time) {
        let time = formatters::format_time(song.duration);
        row = row.push(figures(
            if known { time } else { String::new() },
            DURATION_PORTION,
            slot_line.figures.time,
        ));
    }
    if shows(SongCell::Heart) {
        let heart = if known {
            slot_list_favorite_icon(
                song.is_starred,
                style,
                m.star_size,
                FavoriteIconKind::Heart,
                Some(HistoryMessage::ClickToggleStar(index)),
            )
        } else {
            Space::new().boxed()
        };
        row = row.push(
            container(heart)
                .width(Length::FillPortion(LOVE_PORTION).min(sizes.heart + 2.0 * HEART_PADDING))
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
    let content = row
        .padding(iced::Padding {
            left: SLOT_LIST_SLOT_PADDING,
            right: 4.0,
            top: 4.0,
            bottom: 4.0,
        })
        .height(Length::Fill);
    container(content)
        .style(move |_theme| style.to_container_style())
        .width(Length::Fill)
        .boxed()
}

/// The words under the cover, each line cut short where the panel ends.
pub(in crate::views) fn panel_text<'a, M: 'a>(words: &'a PanelText) -> Element<'a, M> {
    let line = |words: &str, size: f32, color: iced::Color| {
        text(words.to_owned())
            .size(size)
            .font(theme::ui_font())
            .color(color)
            .wrapping(text::Wrapping::None)
            .ellipsis(text::Ellipsis::End)
    };
    let title = line(&words.title, 20.0, theme::fg0())
        .font(theme::weighted_ui_font(iced::font::Weight::Bold));
    let subtitle =
        (!words.subtitle.is_empty()).then(|| line(&words.subtitle, 16.0, theme::fg1()).boxed());
    let facts = (words.facts.iter()).map(|fact| line(fact, 13.0, theme::fg2()).boxed());
    let before = (words.before.iter()).map(|before| line(before, 13.0, theme::fg4()).boxed());
    column![title]
        .extend(subtitle)
        .extend(facts)
        .extend(before)
        .spacing(4)
        .align_x(Alignment::Center)
        .boxed()
}
