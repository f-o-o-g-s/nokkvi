//! Genres view — `impl GenresPage { fn view, fn render_genre_row, fn render_album_row }`.
//!
//! Rendering for the genres page. Update/state logic lives in `update.rs`;
//! types live in `mod.rs`.

use std::collections::HashMap;

use iced::{
    Alignment, Element, Length,
    widget::{container, image},
};
use nokkvi_data::{
    backend::{albums::AlbumUIViewData, genres::GenreUIViewData},
    utils::noun::Noun,
};

use super::{
    super::{ToolbarData, expansion::SlotListEntry},
    GenresMessage, GenresPage, GenresViewData,
};
use crate::widgets::{
    self,
    checkbox_dropdown::HeaderMenu,
    context_menu::LibraryContextEntry,
    view_header::{HeaderButton, ViewHeaderConfig},
};

impl GenresPage {
    /// Right-click entries for a genre row. The row renderer and the
    /// menu-coverage tests (`update/tests/row_menus.rs`) both read this, so
    /// an entry offered without a handler fails a test.
    pub(crate) fn parent_menu() -> Vec<LibraryContextEntry> {
        crate::widgets::context_menu::batch_entries()
    }

    /// Right-click entries for an expanded album row (see [`Self::parent_menu`]).
    pub(crate) fn child_menu() -> Vec<LibraryContextEntry> {
        crate::widgets::context_menu::library_entries_with_folder()
    }

    /// The view's toolbar, drawn by [`Self::view`] in its header's place.
    pub(crate) fn toolbar<'a>(&'a self, data: &ToolbarData) -> Element<'a, GenresMessage> {
        widgets::view_header::view_header(self.toolbar_config(data))
    }

    /// What the view's toolbar ([`Self::toolbar`]) is built from: its sort,
    /// buttons, search and count, which the state side also reads (whether a
    /// line folds them, `Nokkvi::line_tools_folded`).
    pub(crate) fn toolbar_config<'a>(
        &'a self,
        data: &ToolbarData,
    ) -> ViewHeaderConfig<'a, crate::widgets::view_header::SortMode, GenresMessage> {
        let columns = HeaderMenu::view_columns(
            crate::View::Genres,
            self.column_visibility.dropdown_entries(),
            GenresMessage::ToggleColumnVisible,
            GenresMessage::SetOpenMenu,
            data.columns_at,
        );
        let columns = data
            .list
            .menu(columns, &self.list_columns, |_| None, GenresMessage::List);

        // Auto-hide toolbar: collapse to a hairline when enabled and not
        // currently revealed (hover / active search / hotkey window).
        let autohide = crate::theme::is_autohide_toolbar();

        ViewHeaderConfig {
            room: data.room,
            current_view: self.common.current_sort_mode,
            view_options: crate::views::sort_api::sort_modes_for_view(crate::View::Genres),
            sort_ascending: self.common.sort_ascending,
            search_query: &self.common.search_query,
            filtered_count: data.shown,
            total_count: data.total,
            item_type: Noun::GENRE,
            counted: crate::widgets::view_header::Counted::Whole,
            search_input_id: crate::views::GENRES_SEARCH_ID,
            on_view_selected: Box::new(GenresMessage::SortModeSelected),
            show_search: true,
            on_search_change: Box::new(GenresMessage::SearchQueryChanged),
            buttons: {
                let mut btns = vec![
                    HeaderButton::SortToggle(GenresMessage::ToggleSortOrder),
                    HeaderButton::Refresh(GenresMessage::SlotList(
                        crate::widgets::SlotListPageMessage::RefreshViewData,
                    )),
                ];
                // Hidden in the browsing panel — the narrower pane needs the
                // header space for sort/refresh/columns/search, and the user
                // already has the main-pane button when they want to center.
                if !data.in_browsing_panel {
                    btns.push(HeaderButton::CenterOnPlaying(GenresMessage::SlotList(
                        crate::widgets::SlotListPageMessage::CenterOnPlaying,
                    )));
                }
                btns.extend(data.layout_button(GenresMessage::List));
                btns.push(HeaderButton::Menu(columns));
                btns
            },
            // Roulette is main-pane only — see Albums view for rationale.
            sort_actions: Vec::new(),
            on_roulette: if data.in_browsing_panel {
                None
            } else {
                Some(GenresMessage::Roulette)
            },
            on_hover_enter: autohide.then_some({
                GenresMessage::SlotList(crate::widgets::SlotListPageMessage::ToolbarHoverEnter)
            }),
            on_hover_exit: autohide.then_some({
                GenresMessage::SlotList(crate::widgets::SlotListPageMessage::ToolbarHoverExit)
            }),
            on_dropdown_open: autohide.then_some(GenresMessage::SlotList(
                crate::widgets::SlotListPageMessage::ToolbarDropdownToggled(true),
            )),
            on_dropdown_close: autohide.then_some(GenresMessage::SlotList(
                crate::widgets::SlotListPageMessage::ToolbarDropdownToggled(false),
            )),
            // Genres carry no aggregate duration — count only.
            total_duration_secs: None,
            sort_placeholder: None,
            more: Some(crate::widgets::view_header::MoreMenu::of(
                crate::View::Genres,
                GenresMessage::SetOpenMenu,
                data.more_at,
            )),
            library_picker: data
                .library_picker
                .map(|picker| picker.opening(GenresMessage::SetOpenMenu)),
        }
    }

    /// Build the view
    ///
    /// `toolbar` is `None` while something outside the page draws it
    /// (`header_on_line` in its chrome): the header's slot is then empty.
    pub fn view<'a>(
        &'a self,
        data: GenresViewData<'a>,
        toolbar: Option<ToolbarData>,
    ) -> Element<'a, GenresMessage> {
        let header = toolbar.map_or_else(widgets::view_header::header_left_out, |data| {
            self.toolbar(&data)
        });

        // Compose with the tri-state "select all" header bar when the
        // multi-select column is on. Tri-state derives from the current
        // selection set against the *flattened* (visible) row count.
        let header = {
            let flattened_len = self.expansion.flattened_len(data.genres);
            crate::widgets::slot_list::compose_header_with_select(
                data.chrome.select_visible,
                self.common.select_all_state(flattened_len),
                GenresMessage::SlotList(crate::widgets::SlotListPageMessage::SelectAllToggle),
                header,
            )
        };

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
        if data.genres.is_empty() {
            return widgets::base_slot_list_empty_state(
                header,
                self.common.empty_message(Noun::GENRE),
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
            self.artwork_panel(
                &data,
                crate::widgets::base_slot_list_layout::PanelShape::FollowColumnMode,
            )
            .panel
        });

        crate::widgets::base_slot_list_layout::base_slot_list_layout_with_handle(
            &layout_config,
            header,
            slot_list_content,
            artwork_content,
            Some(GenresMessage::ArtworkColumnDrag),
            Some(GenresMessage::ArtworkColumnVerticalDrag),
        )
    }

    /// The view's rows as slots.
    fn slots<'a>(
        &'a self,
        data: &GenresViewData<'a>,
        config: &crate::widgets::slot_list::SlotListConfig,
    ) -> Element<'a, GenresMessage> {
        use crate::widgets::slot_list::slot_list_view_with_scroll;

        // Capture values needed in closure
        let genres = data.genres; // Borrow slice to extend lifetime
        let genre_artwork = data.genre_artwork;
        let menus = data.menus;

        // Build flattened list (genres + injected albums when expanded)
        let flattened = self.expansion.build_flattened_list(genres, |g| &g.id);

        // Render slot list using generic component with item renderer closure
        let slot_list_content = slot_list_view_with_scroll(
            &self.common.slot_list,
            &flattened,
            config,
            GenresMessage::SlotList(crate::widgets::SlotListPageMessage::NavigateUp),
            GenresMessage::SlotList(crate::widgets::SlotListPageMessage::NavigateDown),
            crate::views::scroll_seek_msg(flattened.len(), GenresMessage::SlotList),
            Some(crate::widgets::slot_list::SlotHoverCallback::for_slot_list(
                GenresMessage::SlotList,
            )),
            |entry, ctx| match entry {
                SlotListEntry::Parent(genre) => {
                    let row = self.render_genre_row(
                        genre,
                        &ctx,
                        genre_artwork,
                        data.album_art,
                        data.stable_viewport,
                        menus,
                    );
                    crate::widgets::slot_list::wrap_with_select_column_for(
                        data.chrome.select_visible,
                        &ctx,
                        GenresMessage::SlotList,
                        row,
                    )
                }
                SlotListEntry::Child(album, _parent_genre_id) => {
                    let sub_index_label =
                        self.expansion
                            .child_sub_index_label(ctx.item_index, genres, |g| &g.id);
                    let row = self.render_album_row(
                        album,
                        &ctx,
                        &sub_index_label,
                        crate::views::RowCovers {
                            minis: data.album_art,
                            placeholders: data.placeholders,
                        },
                        data.stable_viewport,
                        menus,
                    );
                    crate::widgets::slot_list::wrap_with_select_column_for(
                        data.chrome.select_visible,
                        &ctx,
                        GenresMessage::SlotList,
                        row,
                    )
                }
            },
        );

        // Wrap slot list content with standard background (prevents color bleed-through)
        crate::widgets::slot_list::slot_list_background_container(slot_list_content)
    }

    /// The view's artwork panel: the centred genre's collage (the parent
    /// genre's under an expanded album), or one cover for a genre of one
    /// album. Drawn in the view's own artwork column
    /// ([`PanelShape::FollowColumnMode`]) and, with the pane layout's
    /// Browsing Art pane on screen, in that pane instead, at the pane's shape (a
    /// collage stays a square in both).
    ///
    /// [`PanelShape::FollowColumnMode`]: crate::widgets::base_slot_list_layout::PanelShape::FollowColumnMode
    pub(crate) fn artwork_panel<'a>(
        &'a self,
        data: &GenresViewData<'a>,
        shape: crate::widgets::base_slot_list_layout::PanelShape,
    ) -> crate::widgets::base_slot_list_layout::ArtworkPanelParts<'a, GenresMessage> {
        use crate::widgets::base_slot_list_layout::{collage_artwork_panel, single_artwork_panel};

        let genres = data.genres;
        let genre_artwork = data.genre_artwork;
        // The parent genre's art even when a child album is centred. No
        // panel content while the list says "Loading...".
        let centered_genre = (!data.loading)
            .then(|| {
                self.expansion
                    .resolve_center(genres, &self.common, |g| &g.id)
            })
            .flatten()
            .and_then(|entry| match entry {
                SlotListEntry::Parent(genre) => Some(genre),
                SlotListEntry::Child(_, parent_id) => genres.iter().find(|g| g.id == parent_id),
            });
        let genre_id = centered_genre.map(|g| g.id.clone()).unwrap_or_default();

        // Get collage handles for centered genre (borrow, don't clone)
        let collage_handles = data.genre_collage_artwork.get(&genre_id);

        // Show single full-res when 0-1 albums, collage when 2+ albums
        let album_count = centered_genre.map_or(0, |g| g.album_count);

        // The Genres panel has no menu of its own.
        crate::widgets::base_slot_list_layout::ArtworkPanelParts::bare(if album_count <= 1 {
            // Show single artwork full-size (use collage[0] if available, else mini)
            let handle = collage_handles
                .and_then(|v| v.first())
                .or_else(|| genre_artwork.get(&genre_id));
            single_artwork_panel::<GenresMessage>(handle, shape)
        } else if let Some(handles) = collage_handles.filter(|v| !v.is_empty()) {
            // Render 3x3 collage grid (2+ albums)
            collage_artwork_panel::<GenresMessage>(handles)
        } else {
            // Multi-album genre with no collage cached — fall back to the
            // slot-list mini at single-image size. Lets the panel track
            // the centered slot during a roulette spin's fast cruise where
            // the 9-tile fetch can't keep up with offset changes.
            single_artwork_panel::<GenresMessage>(genre_artwork.get(&genre_id), shape)
        })
    }

    /// Render a parent genre row in the slot list
    fn render_genre_row<'a>(
        &self,
        genre: &GenreUIViewData,
        ctx: &crate::widgets::slot_list::SlotListRowContext,
        genre_artwork: &'a HashMap<String, image::Handle>,
        album_art: &'a HashMap<String, image::Handle>,
        stable_viewport: bool,
        menus: crate::widgets::context_menu::RowMenus<'a>,
    ) -> Element<'a, GenresMessage> {
        use crate::widgets::slot_list::{SLOT_LIST_SLOT_PADDING, slot_list_index_column};

        let is_expanded = self.expansion.is_expanded_parent(&genre.id);
        let style = ctx.slot_style(is_expanded, false, 0);

        let m = ctx.metrics;
        let artwork_size = m.artwork_size;
        let title_size = m.title_size;
        let metadata_size = m.metadata_size;
        let index_size = m.metadata_size;

        // Layout: [Index? (5%)] [Artwork?] [Genre Name (45%)] [Album Count? (20%)] [Song Count? (20%)]
        let mut content = iced::widget::Row::new();
        if self.column_visibility.index {
            content = content.push(slot_list_index_column(
                ctx.item_index,
                index_size,
                style,
                ctx.opacity,
            ));
        }
        if self.column_visibility.thumbnail {
            use crate::widgets::slot_list::slot_list_artwork_column;
            // 2×2 quad of the genre's first distinct album covers; while any
            // tile is still cold (or the genre spans ≤1 album) the column
            // keeps the single first-album mini, mirroring the large panel's
            // mini→collage upgrade. Same treatment as the playlists rows.
            let quad_tiles = crate::services::collage_artwork::resolve_quad_handles(
                &genre.artwork_album_ids,
                album_art,
            );
            content = content.push(match quad_tiles {
                Some(tiles) => crate::widgets::slot_list::slot_list_artwork_quad_column(
                    &tiles,
                    artwork_size,
                    ctx.is_center,
                    false,
                    ctx.opacity,
                ),
                None => slot_list_artwork_column(
                    genre_artwork.get(&genre.id),
                    artwork_size,
                    ctx.is_center,
                    false,
                    ctx.opacity,
                ),
            });
        }
        // Shared text chassis (title-only branch) so the centered row bolds
        // like every other view — the prior hand-built slot_list_text had no
        // weight path and a centered genre could never bold.
        content = content.push(crate::widgets::slot_list::slot_list_text_column(
            crate::widgets::slot_list::SlotTextColumn {
                title: genre.name.clone(),
                title_on_press: None,
                title_size,
                subtitle: String::new(),
                subtitle_on_press: None,
                subtitle_size: m.subtitle_size,
                is_bold: ctx.is_center,
            },
            style,
            45,
        ));
        if self.column_visibility.albumcount {
            use crate::widgets::slot_list::slot_list_metadata_column;
            let album_text = Noun::ALBUM.count(genre.album_count);
            let idx = ctx.item_index;
            content = content.push(slot_list_metadata_column(
                album_text,
                Some(GenresMessage::FocusAndExpand(idx)),
                metadata_size,
                style,
                20,
            ));
        }
        // Click → scoped Songs view filtered to this genre (tag id on the
        // wire, name in the search box).
        if self.column_visibility.songcount {
            use crate::widgets::slot_list::slot_list_metadata_column;
            let scope_msg =
                GenresMessage::NavigateAndFilter(crate::View::Songs, genre.songs_filter());
            content = content.push(slot_list_metadata_column(
                Noun::SONG.count(genre.song_count),
                Some(scope_msg),
                metadata_size,
                style,
                20,
            ));
        }
        let content = content
            .spacing(6.0)
            .padding(iced::Padding {
                left: SLOT_LIST_SLOT_PADDING,
                right: 4.0,
                top: 4.0,
                bottom: 4.0,
            })
            .align_y(Alignment::Center)
            .height(Length::Fill);

        let clickable = container(content)
            .style(move |_theme| style.to_container_style())
            .width(Length::Fill);

        let slot_button = crate::widgets::slot_list::primary_slot_button(
            clickable,
            ctx,
            stable_viewport,
            GenresMessage::SlotList,
        );

        use crate::widgets::context_menu::wrap_library_row;
        wrap_library_row(
            crate::View::Genres,
            ctx.item_index,
            slot_button,
            Self::parent_menu(),
            menus,
            GenresMessage::ContextMenuAction,
            GenresMessage::SetOpenMenu,
        )
    }

    /// Render a child album row in the slot list (indented, simpler layout)
    fn render_album_row<'a>(
        &self,
        album: &AlbumUIViewData,
        ctx: &crate::widgets::slot_list::SlotListRowContext,
        sub_index_label: &str,
        covers: crate::views::RowCovers<'a>,
        stable_viewport: bool,
        menus: crate::widgets::context_menu::RowMenus<'a>,
    ) -> Element<'a, GenresMessage> {
        let navigate_msg = GenresMessage::NavigateAndExpandAlbum(album.id.clone());
        let album_el = super::super::expansion::render_child_album_row(
            album,
            ctx,
            sub_index_label,
            covers.get(&album.id),
            GenresMessage::SlotList,
            super::super::expansion::ChildAlbumRowOptions {
                show_artwork: self.column_visibility.thumbnail,
                show_artist: true, // a genre groups albums from different artists
                stable_viewport,
                depth: 1, // child albums under genre
                on_star_click: Some(GenresMessage::ClickToggleStar(ctx.item_index)),
                on_song_count_click: Some(navigate_msg.clone()),
                on_album_click: Some(navigate_msg),
                on_artist_click: Some(GenresMessage::NavigateAndExpandArtist(
                    album.artist_id.clone(),
                )),
                title_tags: Vec::new(),
            },
        );

        use crate::widgets::context_menu::wrap_library_row;
        wrap_library_row(
            crate::View::Genres,
            ctx.item_index,
            album_el,
            Self::child_menu(),
            menus,
            GenresMessage::ContextMenuAction,
            GenresMessage::SetOpenMenu,
        )
    }
}
