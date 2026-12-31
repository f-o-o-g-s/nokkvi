//! The Stats view's toolbar, its artwork panel and what it says without
//! numbers.

use iced::Element;
use nokkvi_data::utils::noun::Noun;

use super::{StatsMessage, StatsPage, StatsViewData};
use crate::{
    View,
    state::HistoryLoad,
    theme,
    views::ToolbarData,
    widgets::{
        self, SlotListPageMessage,
        base_slot_list_layout::{
            ArtworkPanelParts, BaseSlotListLayoutConfig, PanelShape, single_artwork_panel_pilled,
        },
        view_header::{HeaderButton, MoreMenu, ViewHeaderConfig},
    },
};

impl StatsPage {
    pub(crate) fn toolbar<'a>(data: &ToolbarData) -> Element<'a, StatsMessage> {
        widgets::view_header::view_header(Self::toolbar_config(data))
    }

    pub(crate) fn toolbar_config<'a>(
        data: &ToolbarData,
    ) -> ViewHeaderConfig<'a, String, StatsMessage> {
        use StatsMessage::SlotList;
        let autohide = theme::is_autohide_toolbar();
        let rows = data.list.rows_menu(
            View::Stats,
            StatsMessage::List,
            StatsMessage::SetOpenMenu,
            data.columns_at,
        );
        ViewHeaderConfig {
            room: data.room,
            current_view: String::new(),
            view_options: &[],
            sort_ascending: false,
            search_query: "",
            filtered_count: data.shown,
            total_count: data.total,
            item_type: Noun::PLAY,
            counted: data.counted,
            search_input_id: crate::views::STATS_SEARCH_ID,
            // Never sent: there is nothing to pick and nothing to search.
            on_view_selected: Box::new(|_| StatsMessage::SetOpenMenu(None)),
            show_search: false,
            on_search_change: Box::new(|_| StatsMessage::SetOpenMenu(None)),
            buttons: vec![
                HeaderButton::Refresh(SlotList(SlotListPageMessage::RefreshViewData)),
                HeaderButton::Menu(rows),
            ],
            sort_actions: Vec::new(),
            on_roulette: None,
            on_hover_enter: autohide.then_some(SlotList(SlotListPageMessage::ToolbarHoverEnter)),
            on_hover_exit: autohide.then_some(SlotList(SlotListPageMessage::ToolbarHoverExit)),
            on_dropdown_open: None,
            on_dropdown_close: None,
            total_duration_secs: None,
            sort_placeholder: None,
            more: Some(MoreMenu::of(
                View::Stats,
                StatsMessage::SetOpenMenu,
                data.more_at,
            )),
            // The log is a user's, and knows no libraries.
            library_picker: None,
        }
    }

    /// `toolbar` is `None` while something outside the page draws it.
    pub fn view<'a>(
        data: &StatsViewData<'a>,
        toolbar: Option<ToolbarData>,
    ) -> Element<'a, StatsMessage> {
        let header = toolbar.map_or_else(widgets::view_header::header_left_out, |data| {
            Self::toolbar(&data)
        });
        let layout = BaseSlotListLayoutConfig {
            window_width: data.chrome.pane_width,
            window_height: data.chrome.pane_height,
            show_artwork_column: data.chrome.show_artwork,
            slot_list_chrome: data.chrome.height(),
            bleed: data.bleed,
            in_pane: data.chrome.in_pane,
        };
        widgets::base_slot_list_empty_state(header, empty_text(data), &layout)
    }

    /// The cover of what the ring is on, over its numbers.
    pub(crate) fn artwork_panel<'a>(shape: PanelShape) -> ArtworkPanelParts<'a, StatsMessage> {
        ArtworkPanelParts {
            panel: single_artwork_panel_pilled(None, shape, None),
            menu: Vec::new(),
        }
    }
}

/// Why there are no numbers.
fn empty_text(data: &StatsViewData<'_>) -> String {
    match data.history.server_load() {
        HistoryLoad::ServerTooOld => {
            "The stats need Navidrome 0.64 or newer on the server.".to_owned()
        }
        HistoryLoad::Failed => "Couldn't load the plays. Refresh to try again.".to_owned(),
        HistoryLoad::Ready if data.history.server_log().is_none() => {
            "No plays yet. The server logs each song you play, unless its \
             EnableScrobbleHistory setting is off. Radio isn't logged."
                .to_owned()
        }
        HistoryLoad::Ready if data.stats.failed.is_some() => {
            "The numbers couldn't be worked out. Refresh to try again.".to_owned()
        }
        HistoryLoad::Idle | HistoryLoad::Loading | HistoryLoad::Ready => "Loading...".to_owned(),
    }
}
