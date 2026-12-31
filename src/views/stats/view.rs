//! The Stats view's toolbar, its artwork panel and what it says without
//! numbers.

use iced::Element;
use nokkvi_data::{
    types::{
        day_picker::DayPicker,
        history::{Day, HistorySource},
    },
    utils::noun::Noun,
};

use super::{StatsMessage, StatsPage, StatsToolbarData, StatsViewData};
use crate::{
    View,
    app_message::{Message, OpenMenu},
    state::HistoryLoad,
    theme,
    views::{history::panel_text, panel_cover, song_cover_key},
    widgets::{
        self, SlotListPageMessage,
        base_slot_list_layout::{
            ArtworkPanelParts, BaseSlotListLayoutConfig, PanelShape,
            base_slot_list_layout_with_handle, list_column_width, single_artwork_panel_pilled,
        },
        checkbox_dropdown::{HeaderMenu, MenuChoice},
        month_menu::DayMenu,
        slot_list::SlotListConfig,
        view_header::{HeaderButton, MoreMenu, ViewHeaderConfig},
    },
};

impl StatsViewData<'_> {
    /// Where the list and the cover pane go.
    pub(crate) fn layout(&self) -> BaseSlotListLayoutConfig {
        BaseSlotListLayoutConfig {
            window_width: self.chrome.pane_width,
            window_height: self.chrome.pane_height,
            show_artwork_column: self.chrome.show_artwork,
            slot_list_chrome: self.chrome.height(),
            bleed: self.bleed,
            in_pane: self.chrome.in_pane,
        }
    }
}

/// The calendar that picks a span: a press for one end, a press for the other.
fn calendar<'a>(
    page: &StatsToolbarData<'a>,
    (first, last): (Day, Day),
) -> HeaderMenu<'a, StatsMessage> {
    let span = page.span;
    HeaderMenu::days(
        "assets/icons/calendar.svg",
        "Choose Days",
        View::Stats,
        page.open_menu.filter(|menu| !hangs_from_the_name(menu)),
        move || span_menu((first, last), span),
        StatsMessage::SetOpenMenu,
        StatsMessage::DayPicker,
    )
}

/// A calendar over `first` to `last` that shows the days picked in it, `span`
/// marked.
pub(crate) fn span_menu((first, last): (Day, Day), span: Option<(Day, Day)>) -> DayMenu {
    DayMenu {
        picker: DayPicker::for_span(first, last, span),
        on_pick: |from, to| Message::Stats(StatsMessage::ShowDays(from, to)),
        on_ask: |month| Message::Stats(StatsMessage::CountMonth(month)),
    }
}

/// Which of the two calendars of the page `menu` is: the period bar's was
/// opened without a place, as a key knows none.
pub(super) fn hangs_from_the_name(menu: &OpenMenu) -> bool {
    menu.hangs_from(iced::Rectangle::default())
}

impl StatsPage {
    pub(crate) fn toolbar<'a>(data: &StatsToolbarData<'a>) -> Element<'a, StatsMessage> {
        widgets::view_header::view_header(Self::toolbar_config(data))
    }

    pub(crate) fn toolbar_config<'a>(
        page: &StatsToolbarData<'a>,
    ) -> ViewHeaderConfig<'a, String, StatsMessage> {
        use StatsMessage::SlotList;
        let data = &page.base;
        let autohide = theme::is_autohide_toolbar();
        let mut rows = data.list.rows_menu(
            View::Stats,
            StatsMessage::List,
            StatsMessage::SetOpenMenu,
            data.columns_at,
        );
        rows.label = "View options";
        if let Some(shown) = page.source {
            let options = HistorySource::ALL.map(|source| {
                let pick = StatsMessage::PickSource(source);
                (pick, source.as_label().into(), source == shown)
            });
            let title = "Plays From";
            rows = rows.led_by(
                MenuChoice {
                    title,
                    options: options.into(),
                },
                "",
            );
        }
        if let Some(year) = page.your_year {
            let open = (StatsMessage::YourYear, format!("Your {year}").into(), false);
            rows = rows.led_by(
                MenuChoice {
                    title: "Recap",
                    options: vec![open],
                },
                "",
            );
        }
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
            buttons: {
                let refresh = SlotList(SlotListPageMessage::RefreshViewData);
                let days = page.days.map(|days| calendar(page, days));
                [HeaderButton::Refresh(refresh)]
                    .into_iter()
                    .chain(days.map(HeaderButton::Menu))
                    .chain([HeaderButton::Menu(rows)])
                    .collect()
            },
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
        &'a self,
        data: &StatsViewData<'a>,
        toolbar: Option<StatsToolbarData<'a>>,
    ) -> Element<'a, StatsMessage> {
        let header = toolbar.map_or_else(widgets::view_header::header_left_out, |data| {
            Self::toolbar(&data)
        });
        let layout = data.layout();
        let config =
            SlotListConfig::with_dynamic_slots(data.chrome.pane_height, data.chrome.effective())
                .with_modifiers(data.modifiers);
        let width = list_column_width(&layout);
        let page = (self.common.slot_list.list())
            .and_then(|list| self.page(data, list.viewport(), config, width));
        let Some(content) = page else {
            return widgets::base_slot_list_empty_state(header, empty_text(data), &layout);
        };
        // Unless the pane layout's Browsing Art pane draws it.
        let artwork = data.chrome.show_artwork.then(|| {
            let (open, position, on_change) = widgets::context_menu::artwork_panel_open_state(
                View::Stats,
                data.menus.open,
                StatsMessage::SetOpenMenu,
            );
            Self::artwork_panel(data, PanelShape::FollowColumnMode)
                .with_menu(open, position, on_change)
        });
        base_slot_list_layout_with_handle(
            &layout,
            header,
            content,
            artwork,
            Some(StatsMessage::ArtworkColumnDrag),
            Some(StatsMessage::ArtworkColumnVerticalDrag),
        )
    }

    /// The cover of what the ring is on, over its numbers.
    pub(crate) fn artwork_panel<'a>(
        data: &StatsViewData<'a>,
        shape: PanelShape,
    ) -> ArtworkPanelParts<'a, StatsMessage> {
        let panel = data.stats.panel();
        let cover = panel
            .and_then(|panel| data.stats.song(data.history, panel.cover_song.as_deref()?))
            .and_then(|song| song_cover_key(&song.song))
            .and_then(|key| {
                panel_cover(data.large_artwork, data.album_art, data.placeholders, key)
            });
        let pill = panel
            .filter(|_| theme::songs_artwork_overlay())
            .map(|panel| panel_text(&panel.words));
        ArtworkPanelParts {
            panel: single_artwork_panel_pilled(cover, shape, pill),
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
