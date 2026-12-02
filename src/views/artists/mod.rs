//! Artists Page Component
//!
//! Self-contained artists view with slot list navigation, search, and filtering.
//! Uses message bubbling pattern to communicate global actions to root.
//! Supports inline album expansion (Shift+Enter) using flattened SlotListEntry list.
//!
//! Module layout:
//! - `mod.rs`: types (Page, Message, Action, ViewData), trait impls, tests
//!   for column declarations
//! - `discography.rs`: the rows under an expanded artist (albums plus the
//!   release-type section headers) and the walks over them
//! - `update.rs`: `impl ArtistsPage { fn update }` + the toggle-column test
//! - `view.rs`: `impl ArtistsPage { fn view, fn render_artist_row,
//!   fn render_album_child_row }`. The Stars / Plays auto-show-on-sort
//!   decision is centralized in `crate::views::auto_show_on_sort`.

use std::collections::{HashMap, HashSet};

use iced::widget::image;
use nokkvi_data::{
    backend::{albums::AlbumUIViewData, artists::ArtistUIViewData},
    types::{ItemKind, discography::DiscographyGroup},
};

use super::expansion::ExpansionState;
use crate::{
    app_message::Message,
    widgets::{SlotListPageState, view_header::SortMode},
};

pub(crate) mod discography;
mod update;
mod view;

pub(crate) use discography::{DiscographyRow, SectionHeader};

/// Artists page local state
#[derive(Debug)]
pub struct ArtistsPage {
    pub common: SlotListPageState,
    /// Inline expansion state (artist → albums, under release-type section
    /// headers when the artist's discography has more than plain albums)
    pub expansion: ExpansionState<DiscographyRow>,
    /// Per-column visibility toggles surfaced via the columns-cog dropdown.
    pub column_visibility: ArtistsColumnVisibility,
    /// Sort an expanded artist's albums into release-type sections (General →
    /// Group Artist Albums by Release Type). Off keeps the server's flat
    /// list. The root hands the setting in on every settings load
    /// ([`Self::set_grouping`]).
    pub group_by_release_type: bool,
    /// The sections the user folded this session, by kind: the next artist's
    /// albums (and a reload of this one's) arrive with those sections folded.
    pub collapsed_sections: HashSet<DiscographyGroup>,
    /// The expanded artist's album ids in the order the server sent them
    /// (newest first), so a grouping change can rebuild the flat list.
    server_order: Vec<String>,
}

// Toggleable artists columns. The artist name is always shown; everything
// else is user-toggleable through the columns-cog dropdown.
//
// All-on matches today's permanent layout (after the Plays-column commit) —
// no surprise visual change on first launch. Select defaults off — opt-in
// discovery affordance for multi-selection.
super::define_view_columns! {
    ArtistsColumn => ArtistsColumnVisibility {
        Select("Select"): select = false => set_artists_show_select @ artists_show_select,
        Index("Index"): index = true => set_artists_show_index @ artists_show_index,
        Thumbnail("Thumbnail"): thumbnail = true => set_artists_show_thumbnail @ artists_show_thumbnail,
        Stars("Stars"): stars = true => set_artists_show_stars @ artists_show_stars,
        AlbumCount("Album Count"): albumcount = true => set_artists_show_albumcount @ artists_show_albumcount,
        SongCount("Song Count"): songcount = true => set_artists_show_songcount @ artists_show_songcount,
        Plays("Plays"): plays = true => set_artists_show_plays @ artists_show_plays,
        Love("Love"): love = true => set_artists_show_love @ artists_show_love,
    }
}

/// View data passed from root (read-only, borrows from app state to avoid allocations)
pub struct ArtistsViewData<'a> {
    pub artists: &'a [ArtistUIViewData],
    pub artist_art: &'a HashMap<String, image::Handle>,
    /// Album artwork cache, keyed by album_id. Used by nested child album
    /// rows in the artist→album expansion when `column_visibility.thumbnail`
    /// is enabled.
    pub album_art: &'a HashMap<String, image::Handle>,
    /// Blurred stand-ins for covers on their way, artists' and albums' alike
    /// (`ArtworkState::placeholders`).
    pub placeholders: &'a HashMap<String, crate::state::Placeholder>,
    pub large_artwork: &'a HashMap<String, image::Handle>,
    /// `getArtistInfo2` answers by artist id; the pill's biography and link
    /// prefer them over the native row's fields.
    pub artist_info: &'a HashMap<String, nokkvi_data::types::artist::ArtistInfo>,
    /// ListenBrainz's and Deezer's similar artists by artist id, each stamped with its
    /// library standing; the pill lists them under the biography.
    pub artist_recs: &'a HashMap<String, Vec<nokkvi_data::types::artist_recs::ArtistRec>>,
    pub window_width: f32,
    pub window_height: f32,
    /// Slot-list chrome inputs (header collapse, select-all bar, pane size),
    /// shared with `resync_slot_counts` so the stored `slot_count` equals the
    /// rendered one. `window_width` / `window_height` above carry its pane size.
    pub chrome: crate::widgets::slot_list::SlotListChrome,
    pub scale_factor: f32,
    pub modifiers: iced::keyboard::Modifiers,
    pub total_artist_count: usize,
    pub loading: bool,
    pub stable_viewport: bool,
    /// True when this view is rendered inside the library browsing panel
    /// (split-view, right pane). Used to suppress chrome that doesn't fit
    /// the narrower pane — e.g. the "Center on Playing" header button.
    pub in_browsing_panel: bool,
    /// Where the artwork column runs past the chrome this frame (the lowered
    /// layout, `Nokkvi::artwork_bleed`). Forwarded into
    /// `BaseSlotListLayoutConfig.bleed`. Always `NONE` in split-view.
    pub bleed: crate::widgets::base_slot_list_layout::ArtworkBleed,
    /// Shared overlay-menu plumbing (column-dropdown open/bounds + borrowed
    /// `open_menu` reference). See `super::OverlayMenuViewData`.
    pub overlay: super::OverlayMenuViewData<'a>,
}

/// Messages for local artist page interactions
#[derive(Debug, Clone)]
pub enum ArtistsMessage {
    // Slot list navigation, activation, selection, queue, refresh, center
    SlotList(crate::widgets::SlotListPageMessage),

    // Mouse click on star/heart (item_index, value)
    ClickSetRating(usize, usize), // (item_index, rating 1-5)
    ClickToggleStar(usize),       // item_index

    // Context menu
    ContextMenuAction(usize, crate::widgets::context_menu::LibraryContextEntry),

    // Inline expansion (Shift+Enter on artist)
    ExpandCenter,
    FocusAndExpand(usize), // Clicked 'X albums' — focus that row and expand it
    CollapseExpansion,
    /// Click on a release-type section header's chevron (the header's
    /// flattened row index): fold or unfold that section.
    ToggleSection(usize),
    /// Albums loaded for expanded artist (artist_id, albums)
    AlbumsLoaded(String, Vec<AlbumUIViewData>),

    /// Click on a child album row's "X songs" / album-name link, or
    /// Shift+Enter on a centered child album row. Bubbles up as
    /// `ArtistsAction::NavigateAndExpandAlbum`, which the root translates
    /// into a top- or browsing-pane Albums-view switch with the album
    /// already primed for expansion.
    NavigateAndExpandAlbum(String),

    // View header
    SortModeSelected(crate::widgets::view_header::SortMode),
    ToggleSortOrder,
    SearchQueryChanged(String),
    SearchFocused(bool),
    ToggleColumnVisible(ArtistsColumn),
    /// Sort dropdown's "Roulette" entry was selected — intercepted at the
    /// root handler before the page's `update` runs.
    Roulette,

    NavigateAndFilter(crate::View, nokkvi_data::types::filter::LibraryFilter), // Navigate to target view and filter

    /// Click on a similar artist the library has: find and expand that
    /// artist, as an artist-text click does in any other view. Bubbles up as
    /// `ArtistsAction::NavigateAndExpandArtist`.
    NavigateAndExpandArtist(String),

    // Open external URL
    OpenExternalUrl(String),

    /// Column-dropdown open/close request — bubbled to root
    /// `Message::SetOpenMenu`. Intercepted in `handle_artists` before the
    /// page's `update` runs.
    SetOpenMenu(Option<crate::app_message::OpenMenu>),
    /// Artwork column drag handle event — intercepted at root, page never sees it.
    ArtworkColumnDrag(crate::widgets::artwork_split_handle::DragEvent),
    /// Always-Vertical artwork drag handle event — intercepted at root.
    ArtworkColumnVerticalDrag(crate::widgets::artwork_split_handle::DragEvent),
}

/// Actions that bubble up to root for global state mutation
#[derive(Debug, Clone)]
pub enum ArtistsAction {
    PlayArtist(String, bool), // (artist_id, force_shuffle) - replace queue and play
    /// Context-menu Shuffle Play: replace the queue with the clicked row, or
    /// the selection it belongs to, and play it shuffled once (`true`).
    PlayBatch(nokkvi_data::types::batch::BatchPayload, bool),
    /// Enter / Ctrl+Enter on a multi-selection: play it (`true` shuffles once,
    /// `false` honors `enter_shuffle`), or add it to the queue from the split
    /// view's library pane, like Enter on one row there.
    PlaySelection(nokkvi_data::types::batch::BatchPayload, bool),
    AddBatchToQueue(nokkvi_data::types::batch::BatchPayload),
    PlayAlbum(String, bool), // (album_id, force_shuffle) - play child album
    StarArtist(String),      // artist_id - star the artist
    UnstarArtist(String),    // artist_id - unstar the artist
    /// Set absolute rating on item (item_id, kind, rating)
    SetRating(String, ItemKind, usize),
    /// Star/unstar item by click (item_id, kind, new_starred)
    ToggleStar(String, ItemKind, bool),
    /// Expand artist inline — root should load albums (artist_id)
    ExpandArtist(String),
    /// Switch to Albums view and prime the named album for inline expansion.
    /// Carries the album id so the root can route to top vs browsing pane.
    NavigateAndExpandAlbum(String),
    /// Find and expand another artist of this view (a similar-artist chip).
    /// Routed by `handle_common_view_action`, which picks the pane.
    NavigateAndExpandArtist(String),
    LoadPage(usize),       // offset - trigger fetch of next page
    SearchChanged(String), // trigger reload
    SortModeChanged(crate::widgets::view_header::SortMode), // trigger reload
    SortOrderChanged(bool), // trigger reload
    RefreshViewData,       // trigger reload
    PlayNextBatch(nokkvi_data::types::batch::BatchPayload), // artist_id or album_id - insert after currently playing
    AddBatchToPlaylist(nokkvi_data::types::batch::BatchPayload),
    /// Add the resolved selection to the Trawl crate as labeled seeds.
    AddBatchToMix(Vec<nokkvi_data::types::trawl::TrawlSeed>),
    ShowInfo(Box<nokkvi_data::types::info_modal::InfoModalItem>), // Open info modal
    ShowAlbumInFolder(String), // album_id - fetch a song path and open containing folder
    ShowSongInFolder(String),  // song path - open containing folder directly
    FindSimilar(String, String), // (entity_id, seed_name) - open similar tab
    TopSongs(String, Option<String>), // (artist_name, artist_id) - open similar tab for top songs
    /// The row's artist, for the Similar Artists modal (a row menu entry).
    SimilarArtists(crate::views::ArtistRef),
    /// A mix like the rows a row menu's Instant Mix resolved.
    InstantMix(crate::app_message::MixRequest),
    CenterOnPlaying,
    NavigateAndFilter(crate::View, nokkvi_data::types::filter::LibraryFilter),
    ColumnVisibilityChanged(ArtistsColumn, bool),
    /// Refresh the artists viewport: prefetch mini artwork, fetch the 500px
    /// artwork for the new center artist, and chain a page-fetch if the
    /// viewport is near the loaded edge.
    ///
    /// Emitted from settled-scroll and hotkey navigation paths only.
    /// `SlotListPageMessage::ScrollSeek` (mid-drag) deliberately does NOT emit this —
    /// rapid scrollbar drag previously hung the app by spawning hundreds
    /// of in-flight 500px fetches per drag.
    LoadLargeArtwork,
    None,
}

super::impl_has_common_action!(ArtistsAction {
    NavigateAndExpandAlbum,
    NavigateAndExpandArtist,
    SimilarArtists,
});

impl Default for ArtistsPage {
    fn default() -> Self {
        Self {
            common: SlotListPageState::new(
                crate::widgets::view_header::SortMode::Name,
                true, // sort_ascending
            ),
            expansion: ExpansionState::default(),
            column_visibility: ArtistsColumnVisibility::default(),
            group_by_release_type: true,
            collapsed_sections: HashSet::new(),
            server_order: Vec::new(),
        }
    }
}

impl ArtistsPage {
    pub fn new() -> Self {
        Self::default()
    }

    /// Every album under the expanded artist, in display order, the ones
    /// folded into a collapsed section included.
    pub fn expanded_albums(&self) -> impl Iterator<Item = &AlbumUIViewData> {
        discography::albums(&self.expansion.children)
    }

    /// [`Self::expanded_albums`], mutably, for star / rating / play-count sync.
    pub fn expanded_albums_mut(&mut self) -> impl Iterator<Item = &mut AlbumUIViewData> {
        discography::albums_mut(&mut self.expansion.children)
    }

    /// The rows to store for `artist_id`'s freshly loaded `albums` (the
    /// server's order, newest first): grouped by release type when the
    /// setting says so, with the sections the user folded this session
    /// folded again.
    pub(crate) fn rows_for_loaded(
        &mut self,
        artist_id: &str,
        albums: Vec<AlbumUIViewData>,
    ) -> Vec<DiscographyRow> {
        self.server_order = albums.iter().map(|album| album.id.clone()).collect();
        discography::build_rows(
            albums,
            artist_id,
            self.group_by_release_type,
            &self.collapsed_sections,
        )
    }

    /// Turn release-type grouping on or off (the root hands the setting in
    /// on every settings load). A change rebuilds the rows of the artist
    /// that is expanded right now, from the albums already held, put back in
    /// the server's order first; the same value again does nothing.
    pub fn set_grouping(&mut self, grouped: bool, artists: &[ArtistUIViewData]) {
        if self.group_by_release_type == grouped {
            return;
        }
        self.group_by_release_type = grouped;
        let Some(artist_id) = self.expansion.expanded_id.clone() else {
            return;
        };
        let mut albums: Vec<AlbumUIViewData> = std::mem::take(&mut self.expansion.children)
            .into_iter()
            .flat_map(|row| match row {
                DiscographyRow::Album(album) => vec![album],
                DiscographyRow::Section(header) => header.hidden,
            })
            .collect();
        let place = |album: &AlbumUIViewData| {
            self.server_order
                .iter()
                .position(|id| *id == album.id)
                .unwrap_or(usize::MAX)
        };
        albums.sort_by_key(place);
        self.expansion.children =
            discography::build_rows(albums, &artist_id, grouped, &self.collapsed_sections);
        // Every child row moved: positions held by the selection, the focus
        // marker and (past the new end) the viewport no longer name them.
        self.common
            .settle_after_shrink(self.expansion.flattened_len(artists));
    }

    /// Convert sort mode to API string for server requests.
    /// Thin shim — the unified mapping lives in `views/sort_api.rs`.
    pub fn sort_mode_to_api_string(
        sort_mode: crate::widgets::view_header::SortMode,
    ) -> &'static str {
        super::sort_api::sort_mode_to_api_string(crate::View::Artists, sort_mode)
    }
}

// ============================================================================
// ViewPage trait implementation
// ============================================================================

impl super::ViewPage for ArtistsPage {
    fn common(&self) -> &SlotListPageState {
        &self.common
    }
    fn common_mut(&mut self) -> &mut SlotListPageState {
        &mut self.common
    }

    fn is_expanded(&self) -> bool {
        self.expansion.is_expanded()
    }
    fn collapse_expansion_message(&self) -> Option<Message> {
        Some(Message::Artists(ArtistsMessage::CollapseExpansion))
    }

    fn search_input_id(&self) -> &'static str {
        super::ARTISTS_SEARCH_ID
    }

    fn sort_mode_options(&self) -> Option<&'static [SortMode]> {
        Some(super::sort_api::sort_modes_for_view(crate::View::Artists))
    }
    fn sort_mode_selected_message(&self, mode: SortMode) -> Option<Message> {
        Some(Message::Artists(ArtistsMessage::SortModeSelected(mode)))
    }
    fn toggle_sort_order_message(&self) -> Message {
        Message::Artists(ArtistsMessage::ToggleSortOrder)
    }

    fn add_to_queue_message(&self) -> Option<Message> {
        Some(Message::Artists(ArtistsMessage::SlotList(
            crate::widgets::SlotListPageMessage::AddCenterToQueue,
        )))
    }
    fn expand_center_message(&self) -> Option<Message> {
        // ExpandCenter on a 2nd-tier album row routes through `update()`'s
        // pre-check to NavigateAndExpandAlbum (cross-view drill-down);
        // parent rows toggle inline expansion via the macro.
        Some(Message::Artists(ArtistsMessage::ExpandCenter))
    }
    fn reload_message(&self) -> Option<Message> {
        Some(Message::LoadArtists)
    }

    fn synth_set_offset_message(&self, offset: usize) -> Option<Message> {
        Some(Message::Artists(ArtistsMessage::SlotList(
            crate::widgets::SlotListPageMessage::SetOffset(
                offset,
                iced::keyboard::Modifiers::default(),
            ),
        )))
    }

    fn slot_list_message(&self, msg: crate::widgets::SlotListPageMessage) -> Message {
        Message::Artists(ArtistsMessage::SlotList(msg))
    }

    fn uses_horizontal_artwork_column(&self) -> bool {
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn artists_column_visibility_default_all_on() {
        let v = ArtistsColumnVisibility::default();
        assert!(v.stars);
        assert!(v.albumcount);
        assert!(v.songcount);
        assert!(v.plays);
        assert!(v.love);
    }

    #[test]
    fn artists_column_visibility_get_set_round_trip() {
        let mut v = ArtistsColumnVisibility::default();
        v.set(ArtistsColumn::Stars, false);
        v.set(ArtistsColumn::Plays, false);
        assert!(!v.get(ArtistsColumn::Stars));
        assert!(v.get(ArtistsColumn::AlbumCount));
        assert!(v.get(ArtistsColumn::SongCount));
        assert!(!v.get(ArtistsColumn::Plays));
        assert!(v.get(ArtistsColumn::Love));
    }
}
