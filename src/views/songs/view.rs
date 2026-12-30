//! Songs view — `impl SongsPage { fn view }`.
//!
//! Rendering for the songs page. The Stars / Plays / Genre auto-show-on-sort
//! decisions are centralized in `crate::views::auto_show_on_sort`.
//!
//! Update/state logic lives in `update.rs`; types live in `mod.rs`.

use iced::{
    Alignment, Element, Length, Widget as _,
    widget::{Row, container},
};
use nokkvi_data::utils::{formatters, noun::Noun};

use super::{super::ToolbarData, SongsMessage, SongsPage, SongsViewData};
use crate::widgets::{
    self,
    checkbox_dropdown::HeaderMenu,
    view_header::{HeaderButton, SortMode, ViewHeaderConfig},
};

impl SongsPage {
    /// The view's toolbar, drawn by [`Self::view`] in its header's place.
    pub(crate) fn toolbar<'a>(&'a self, data: &ToolbarData) -> Element<'a, SongsMessage> {
        widgets::view_header::view_header(self.toolbar_config(data))
    }

    /// What the view's toolbar ([`Self::toolbar`]) is built from: its sort,
    /// buttons, search and count, which the state side also reads (whether a
    /// line folds them, `Nokkvi::line_tools_folded`).
    pub(crate) fn toolbar_config<'a>(
        &'a self,
        data: &ToolbarData,
    ) -> ViewHeaderConfig<'a, crate::widgets::view_header::SortMode, SongsMessage> {
        let columns = HeaderMenu::view_columns(
            crate::View::Songs,
            self.column_visibility.dropdown_entries(),
            SongsMessage::ToggleColumnVisible,
            SongsMessage::SetOpenMenu,
            data.columns_at,
        );
        let columns = data.list.menu(
            columns,
            &self.list_columns,
            |column| {
                (column == nokkvi_data::types::list_columns::SongsListColumn::AlbumHeaders
                    && !self.sorted_by_album())
                .then_some("(sort by Album or Artist)")
            },
            SongsMessage::List,
        );

        // Auto-hide toolbar: collapse to a hairline when enabled and not
        // currently revealed (hover / active search / hotkey window).
        let autohide = crate::theme::is_autohide_toolbar();

        ViewHeaderConfig {
            room: data.room,
            current_view: self.common.current_sort_mode,
            view_options: crate::views::sort_api::sort_modes_for_view(crate::View::Songs),
            sort_ascending: self.common.sort_ascending,
            search_query: &self.common.search_query,
            filtered_count: data.shown,
            total_count: data.total,
            item_type: Noun::SONG,
            counted: crate::widgets::view_header::Counted::Whole,
            search_input_id: crate::views::SONGS_SEARCH_ID,
            on_view_selected: Box::new(|m| {
                SongsMessage::SlotList(crate::widgets::SlotListPageMessage::SortModeSelected(m))
            }),
            show_search: true,
            on_search_change: Box::new(|q| {
                SongsMessage::SlotList(crate::widgets::SlotListPageMessage::SearchQueryChanged(q))
            }),
            buttons: {
                let mut btns = vec![
                    HeaderButton::SortToggle(SongsMessage::SlotList(
                        crate::widgets::SlotListPageMessage::ToggleSortOrder,
                    )),
                    HeaderButton::Refresh(SongsMessage::SlotList(
                        crate::widgets::SlotListPageMessage::RefreshViewData,
                    )),
                ];
                // Hidden in the browsing panel — the narrower pane needs the
                // header space for sort/refresh/columns/search, and the user
                // already has the main-pane button when they want to center.
                if !data.in_browsing_panel {
                    btns.push(HeaderButton::CenterOnPlaying(SongsMessage::SlotList(
                        crate::widgets::SlotListPageMessage::CenterOnPlaying,
                    )));
                }
                btns.extend(data.layout_button(SongsMessage::List));
                btns.push(HeaderButton::Menu(columns));
                btns
            },
            // Roulette is main-pane only — see Albums view for rationale.
            sort_actions: Vec::new(),
            on_roulette: if data.in_browsing_panel {
                None
            } else {
                Some(SongsMessage::Roulette)
            },
            on_hover_enter: autohide.then_some({
                SongsMessage::SlotList(crate::widgets::SlotListPageMessage::ToolbarHoverEnter)
            }),
            on_hover_exit: autohide.then_some({
                SongsMessage::SlotList(crate::widgets::SlotListPageMessage::ToolbarHoverExit)
            }),
            on_dropdown_open: autohide.then_some(SongsMessage::SlotList(
                crate::widgets::SlotListPageMessage::ToolbarDropdownToggled(true),
            )),
            on_dropdown_close: autohide.then_some(SongsMessage::SlotList(
                crate::widgets::SlotListPageMessage::ToolbarDropdownToggled(false),
            )),
            total_duration_secs: data.duration_secs,
            sort_placeholder: None,
            more: Some(crate::widgets::view_header::MoreMenu::of(
                crate::View::Songs,
                SongsMessage::SetOpenMenu,
                data.more_at,
            )),
            library_picker: data
                .library_picker
                .map(|picker| picker.opening(SongsMessage::SetOpenMenu)),
        }
    }

    /// Build the view
    ///
    /// `toolbar` is `None` while something outside the page draws it
    /// (`header_on_line` in its chrome): the header's slot is then empty.
    pub fn view<'a>(
        &'a self,
        data: SongsViewData<'a>,
        toolbar: Option<ToolbarData>,
    ) -> Element<'a, SongsMessage> {
        let header = toolbar.map_or_else(widgets::view_header::header_left_out, |data| {
            self.toolbar(&data)
        });

        // Compose with the tri-state "select all" header bar when the
        // multi-select column is on. Tri-state derives from the current
        // selection set against the *visible* (filtered) row count.
        let header = crate::widgets::slot_list::compose_header_with_select(
            data.chrome.select_visible,
            self.common.select_all_state(data.songs.len()),
            SongsMessage::SlotList(crate::widgets::SlotListPageMessage::SelectAllToggle),
            header,
        );

        use crate::widgets::slot_list::SlotListConfig;

        let slot_list_chrome = data.chrome.height();

        // Create layout config BEFORE empty checks to route empty states through
        // base_slot_list_layout, preserving the widget tree structure and search focus
        use crate::widgets::base_slot_list_layout::BaseSlotListLayoutConfig;
        let layout_config = BaseSlotListLayoutConfig {
            window_width: data.window_width,
            window_height: data.window_height,
            show_artwork_column: data.chrome.show_artwork,
            slot_list_chrome,
            bleed: data.bleed,
            in_pane: data.chrome.in_pane,
        };

        // If loading, show header with loading message
        if data.loading {
            return widgets::base_slot_list_empty_state(header, "Loading...", &layout_config);
        }

        // Nothing to show: say why, but keep the header
        if data.songs.is_empty() {
            return widgets::base_slot_list_empty_state(
                header,
                self.common.empty_message(Noun::SONG),
                &layout_config,
            );
        }

        // `effective()` adds the artwork stacked above the list at this pane
        // size; `resync_slot_counts` sizes the stored count from the same call.
        let config =
            SlotListConfig::with_dynamic_slots(data.window_height, data.chrome.effective())
                .with_modifiers(data.modifiers);

        let slot_list_content = match (data.columns, self.common.slot_list.list()) {
            (Some(ticks), Some(list)) => self.list(&data, list.viewport(), config, ticks),
            _ => self.slots(&data, &config),
        };

        // The artwork column, unless the pane layout's Browsing Art pane draws
        // this panel in the view's place.
        let artwork_content = data.chrome.show_artwork.then(|| {
            let (menu_open, menu_position, on_menu_change) =
                crate::widgets::context_menu::artwork_panel_open_state(
                    crate::View::Songs,
                    data.menus.open,
                    SongsMessage::SetOpenMenu,
                );
            self.artwork_panel(
                &data,
                crate::widgets::base_slot_list_layout::PanelShape::FollowColumnMode,
            )
            .with_menu(menu_open, menu_position, on_menu_change)
        });

        crate::widgets::base_slot_list_layout::base_slot_list_layout_with_handle(
            &layout_config,
            header,
            slot_list_content,
            artwork_content,
            Some(SongsMessage::ArtworkColumnDrag),
            Some(SongsMessage::ArtworkColumnVerticalDrag),
        )
    }

    /// The view's rows as slots.
    fn slots<'a>(
        &'a self,
        data: &SongsViewData<'a>,
        config: &crate::widgets::slot_list::SlotListConfig,
    ) -> Element<'a, SongsMessage> {
        use crate::widgets::slot_list::slot_list_view_with_scroll;

        let select_header_visible = data.chrome.select_visible;
        let stable_viewport = data.stable_viewport;

        // Capture values needed in closure
        let songs = data.songs;
        let song_artwork = data.album_art;
        let placeholders = data.placeholders;
        let current_sort_mode = self.common.current_sort_mode;
        let menus = data.menus;

        // Render slot list using generic component with item renderer closure
        let slot_list_content = slot_list_view_with_scroll(
            &self.common.slot_list,
            songs,
            config,
            SongsMessage::SlotList(crate::widgets::SlotListPageMessage::NavigateUp),
            SongsMessage::SlotList(crate::widgets::SlotListPageMessage::NavigateDown),
            crate::views::scroll_seek_msg(songs.len(), SongsMessage::SlotList),
            Some(crate::widgets::slot_list::SlotHoverCallback::for_slot_list(
                SongsMessage::SlotList,
            )),
            |song, ctx| {
                // Clone all data from song at the start to avoid lifetime issues
                let song_title = song.title.clone();
                let song_artist = song.artist.clone();
                let song_album = song.album.clone();
                let song_genre = song.genre.clone().unwrap_or_default();
                let cover_key = crate::views::song_cover_key(song);
                let duration = song.duration;
                let is_starred = song.is_starred;
                let rating = song.rating.unwrap_or(0).min(5) as usize;

                // Get extra column value based on current sort mode
                let extra_value = nokkvi_data::backend::songs::SongsService::get_extra_column_data(
                    song,
                    Self::sort_mode_to_api_string(current_sort_mode),
                );

                // Get centralized slot list slot styling
                use crate::widgets::slot_list::{
                    SLOT_LIST_SLOT_PADDING, slot_list_index_column, slot_list_text,
                };
                let style = ctx.slot_style(false, false, 0);

                let m = ctx.metrics;
                let artwork_size = m.artwork_size;
                let title_size = m.title_size_lg;
                let subtitle_size = m.subtitle_size;
                let metadata_size = m.metadata_size;
                let star_size = m.star_size;
                let index_size = m.metadata_size;
                let play_count = song.play_count.unwrap_or(0);

                // Per-column visibility (Stars/Plays/Genre auto-shown by sort mode).
                let vis = self.column_visibility;
                let show_stars = crate::views::auto_show_on_sort(
                    current_sort_mode,
                    vis.stars,
                    &[SortMode::Rating],
                );
                let show_album = vis.album;
                let show_genre = crate::views::auto_show_on_sort(
                    current_sort_mode,
                    vis.genre,
                    &[SortMode::Genre],
                );
                let show_plays = crate::views::auto_show_on_sort(
                    current_sort_mode,
                    vis.plays,
                    &[SortMode::MostPlayed],
                );
                let show_duration = vis.duration;
                let show_love = vis.love;
                // Dynamic slot carries year / BPM / channels / comment /
                // albumArtist for those sort modes. Genre lives in the album
                // column slot via `show_genre`, not here.
                let show_dynamic_slot = !extra_value.is_empty();

                const ALBUM_PORTION: u16 = 22;
                const STARS_PORTION: u16 = 11;
                const PLAYS_PORTION: u16 = 13;
                const DYNAMIC_PORTION: u16 = 18;
                const DURATION_PORTION: u16 = 10;
                const LOVE_PORTION: u16 = 5;
                let mut consumed: u16 = 0;
                if show_album || show_genre {
                    consumed += ALBUM_PORTION;
                }
                if show_stars {
                    consumed += STARS_PORTION;
                }
                if show_plays {
                    consumed += PLAYS_PORTION;
                }
                if show_dynamic_slot {
                    consumed += DYNAMIC_PORTION;
                }
                if show_duration {
                    consumed += DURATION_PORTION;
                }
                if show_love {
                    consumed += LOVE_PORTION;
                }
                let title_portion = 100u16.saturating_sub(consumed).max(20);

                let mut content_row = Row::new().spacing(6.0).align_y(Alignment::Center);
                if vis.index {
                    content_row = content_row.push(slot_list_index_column(
                        ctx.item_index,
                        index_size,
                        style,
                        ctx.opacity,
                    ));
                }
                if vis.thumbnail {
                    use crate::widgets::slot_list::slot_list_artwork_column;
                    let artwork_handle = cover_key.and_then(|key| {
                        crate::views::mini_or_placeholder(song_artwork, placeholders, key)
                    });
                    content_row = content_row.push(slot_list_artwork_column(
                        artwork_handle,
                        artwork_size,
                        ctx.is_center,
                        false,
                        ctx.opacity,
                    ));
                }
                content_row = content_row.push({
                    use crate::widgets::slot_list::{SlotTextColumn, slot_list_text_column};
                    let artist_click = song
                        .artist_id
                        .as_ref()
                        .map(|id| SongsMessage::NavigateAndExpandArtist(id.clone()));
                    let title_click = Some(SongsMessage::ContextMenuAction(
                        ctx.item_index,
                        crate::widgets::context_menu::LibraryContextEntry::GetInfo,
                    ));
                    slot_list_text_column(
                        SlotTextColumn {
                            title: song_title,
                            title_on_press: title_click,
                            title_size,
                            subtitle: song_artist,
                            subtitle_on_press: artist_click,
                            subtitle_size,
                            is_bold: ctx.is_center,
                        },
                        style,
                        title_portion,
                    )
                });

                // Album / genre column — slot renders when either is visible.
                //   Both    → column![album, small_genre]
                //   Album   → album alone (today's behavior)
                //   Genre   → genre alone at album-size font, vertically centered
                if show_album || show_genre {
                    use iced::widget::column;
                    let album_click = song
                        .album_id
                        .as_ref()
                        .map(|id| SongsMessage::NavigateAndExpandAlbum(id.clone()));
                    let genre_click =
                        Some(SongsMessage::NavigateAndExpandGenre(song_genre.clone()));
                    let genre_label = if song_genre.is_empty() {
                        "Unknown".to_string()
                    } else {
                        song_genre
                    };
                    let links_enabled = crate::theme::is_slot_text_links();
                    let make_link = |label: String,
                                     font_size: f32,
                                     click: Option<SongsMessage>|
                     -> Element<'_, SongsMessage> {
                        crate::widgets::link_text::LinkText::new(label)
                            .size(font_size)
                            .color(style.subtext_color)
                            .hover_color(style.hover_text_color)
                            .font(crate::theme::ui_font())
                            .on_press(if links_enabled { click } else { None })
                            .boxed()
                    };
                    let content: Element<'_, SongsMessage> = match (show_album, show_genre) {
                        (true, true) => {
                            let album_widget = make_link(song_album, metadata_size, album_click);
                            let genre_widget =
                                make_link(genre_label, m.genre_stack_size, genre_click);
                            column![album_widget, genre_widget]
                                .spacing(crate::widgets::slot_list::SLOT_LIST_STACK_SPACING)
                                .boxed()
                        }
                        (true, false) => make_link(song_album, metadata_size, album_click),
                        (false, true) => make_link(genre_label, metadata_size, genre_click),
                        (false, false) => unreachable!(),
                    };
                    content_row = content_row.push(
                        container(content)
                            .width(Length::FillPortion(ALBUM_PORTION))
                            .height(Length::Fill)
                            .clip(true)
                            .align_y(Alignment::Center)
                            .boxed(),
                    );
                }

                if show_stars {
                    use crate::widgets::slot_list::slot_list_star_rating;
                    let star_icon_size = m.title_size;
                    let idx = ctx.item_index;
                    content_row = content_row.push(slot_list_star_rating(
                        rating,
                        star_icon_size,
                        style,
                        Some(STARS_PORTION),
                        Some(move |star: usize| SongsMessage::ClickSetRating(idx, star)),
                    ));
                }

                if show_plays {
                    // Right-aligned like the queue's plays column (and the
                    // duration column below) — the two views rendered the same
                    // column with opposite alignments.
                    content_row = content_row.push(
                        container(slot_list_text(
                            Noun::PLAY.count(play_count),
                            metadata_size,
                            style.subtext_color,
                        ))
                        .width(Length::FillPortion(PLAYS_PORTION))
                        .height(Length::Fill)
                        .align_x(Alignment::End)
                        .align_y(Alignment::Center)
                        .boxed(),
                    );
                }

                if show_dynamic_slot {
                    use crate::widgets::slot_list::slot_list_metadata_column;
                    content_row = content_row.push(slot_list_metadata_column(
                        extra_value,
                        None,
                        metadata_size,
                        style,
                        DYNAMIC_PORTION,
                    ));
                }

                if show_duration {
                    let duration_str = formatters::format_time(duration);
                    content_row = content_row.push(
                        container(slot_list_text(
                            duration_str,
                            metadata_size,
                            style.subtext_color,
                        ))
                        .width(Length::FillPortion(DURATION_PORTION))
                        .height(Length::Fill)
                        .align_x(Alignment::End)
                        .align_y(Alignment::Center)
                        .boxed(),
                    );
                }

                if show_love {
                    use crate::widgets::slot_list::{FavoriteIconKind, slot_list_favorite_icon};
                    content_row = content_row.push(
                        container(slot_list_favorite_icon(
                            is_starred,
                            style,
                            star_size,
                            FavoriteIconKind::Heart,
                            Some(SongsMessage::ClickToggleStar(ctx.item_index)),
                        ))
                        .width(Length::FillPortion(LOVE_PORTION))
                        .padding(iced::Padding {
                            left: 4.0,
                            right: 4.0,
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
                        right: 4.0,
                        top: 4.0,
                        bottom: 4.0,
                    })
                    .align_y(Alignment::Center)
                    .height(Length::Fill);

                // Wrap in clickable container
                let clickable = container(content)
                    .style(move |_theme| style.to_container_style())
                    .width(Length::Fill);

                let slot_button = crate::widgets::slot_list::primary_slot_button(
                    clickable,
                    &ctx,
                    stable_viewport,
                    SongsMessage::SlotList,
                );

                use crate::widgets::context_menu::{song_entries_with_folder, wrap_library_row};
                let cm_row = wrap_library_row(
                    crate::View::Songs,
                    ctx.item_index,
                    slot_button,
                    song_entries_with_folder(),
                    menus,
                    SongsMessage::ContextMenuAction,
                    SongsMessage::SetOpenMenu,
                );
                crate::widgets::slot_list::wrap_with_select_column_for(
                    select_header_visible,
                    &ctx,
                    SongsMessage::SlotList,
                    cm_row,
                )
            },
        );

        // Wrap slot list content with standard background
        crate::widgets::slot_list::slot_list_background_container(slot_list_content)
    }

    /// The view's artwork panel: the centred song's cover (its album's, or
    /// its own under Track Artwork), the text overlay and the panel's menu.
    /// Drawn in the view's own artwork column
    /// ([`PanelShape::FollowColumnMode`]) and, with the pane layout's
    /// Browsing Art pane on screen, in that pane instead, at the pane's shape.
    ///
    /// [`PanelShape::FollowColumnMode`]: crate::widgets::base_slot_list_layout::PanelShape::FollowColumnMode
    pub(crate) fn artwork_panel<'a>(
        &'a self,
        data: &SongsViewData<'a>,
        shape: crate::widgets::base_slot_list_layout::PanelShape,
    ) -> crate::widgets::base_slot_list_layout::ArtworkPanelParts<'a, SongsMessage> {
        use crate::widgets::base_slot_list_layout::single_artwork_panel_pilled;

        // Build artwork column component - the centered song's cover (its
        // album's, or its own under Track Artwork). Fall back to the
        // slot-list mini when the large isn't loaded yet — see Albums view
        // for rationale.
        // No panel content while the list says "Loading...".
        let songs = data.songs;
        let centered_song = (!data.loading)
            .then(|| self.common.get_center_item_index(songs.len()))
            .flatten()
            .and_then(|idx| songs.get(idx));
        let centered_key = centered_song.and_then(crate::views::song_cover_key);
        let artwork_handle = centered_key.and_then(|key| {
            crate::views::panel_cover(data.large_artwork, data.album_art, data.placeholders, key)
        });

        let panel_menu_entries: Vec<_> = centered_key
            .map(|key| {
                let id = key.to_owned();
                crate::widgets::context_menu::PanelMenuEntry::refresh_artwork(
                    SongsMessage::RefreshArtwork(id),
                )
            })
            .into_iter()
            .collect();

        let pill_content = centered_song
            .filter(|_| crate::theme::songs_artwork_overlay())
            .map(|song| {
                use iced::widget::{column, text};

                use crate::theme;

                let mut col = column![
                    text(song.title.clone())
                        .size(20)
                        .font(theme::weighted_ui_font(iced::font::Weight::Bold))
                        .color(theme::fg0()),
                    text(song.artist.clone())
                        .size(16)
                        .color(theme::fg1())
                        .font(theme::ui_font()),
                ]
                .spacing(4)
                .align_x(iced::Alignment::Center);

                use crate::widgets::metadata_pill::{
                    auth_status_row, dot_row, play_stats_row, tech_specs_row,
                };

                // Row 1: Track • Year • Genre
                let mut info_stats = Vec::new();
                if let Some(track) = song.track {
                    info_stats.push(format!("Track {track}"));
                }
                if let Some(year) = song.year {
                    info_stats.push(year.to_string());
                }
                if let Some(genre) = &song.genre {
                    info_stats.push(genre.clone());
                }
                if let Some(row) = dot_row::<SongsMessage>(info_stats, 13.0, theme::fg2()) {
                    col = col.push(row);
                }

                // Row 2: Plays • Last played
                if let Some(row) =
                    play_stats_row::<SongsMessage>(song.play_count, song.play_date.as_deref())
                {
                    col = col.push(row);
                }

                // Row 3: Favorited / Rating
                if let Some(row) = auth_status_row::<SongsMessage>(song.is_starred, song.rating) {
                    col = col.push(row);
                }

                // Row 4: Tech specs
                if let Some(row) = tech_specs_row::<SongsMessage>(
                    song.suffix.as_deref(),
                    song.bit_depth,
                    song.sample_rate,
                    song.bitrate,
                    song.bpm,
                ) {
                    col = col.push(row);
                }

                col.boxed()
            });

        crate::widgets::base_slot_list_layout::ArtworkPanelParts {
            panel: single_artwork_panel_pilled(artwork_handle, shape, pill_content),
            menu: panel_menu_entries,
        }
    }
}
