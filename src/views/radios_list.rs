//! Radios as a list: a station's logo and name, with its address after it on
//! one line and under it on two. The columns are fixed.

use std::borrow::Cow;

use iced::Element;
use nokkvi_data::types::radio_station::RadioStation;

use super::{
    library_list::{ChildRows, LibraryListView},
    library_row::{LibraryRow, Longest, RowForm, RowNames, RowTicks},
    one_line_row::{NameLink, RowCover, RowLead},
    radios::{RadiosMessage, RadiosPage, RadiosViewData, station_address, with_station_menu},
};
use crate::widgets::{
    list_layout::ListViewport,
    slot_list::{SlotListConfig, glow_overlay},
    track_info_strip::RADIO_TOWER_ICON_PATH,
};

impl RadiosPage {
    /// The view's stations as a list.
    pub(super) fn list<'a>(
        &'a self,
        data: &RadiosViewData<'a>,
        viewport: &'a ListViewport,
        config: SlotListConfig,
    ) -> Element<'a, RadiosMessage> {
        let stations: Vec<Cow<'a, RadioStation>> = match &data.stations {
            Cow::Borrowed(stations) => stations.iter().map(Cow::Borrowed).collect(),
            Cow::Owned(stations) => stations.iter().cloned().map(Cow::Owned).collect(),
        };
        let (logos, open_menu) = (data.radio_art, data.open_menu);
        let playing = data.playing_station.map(|station| station.id.as_str());
        let plays = move |station: &RadioStation| playing == Some(station.id.as_str());
        let list = LibraryListView {
            slot_list: &self.common.slot_list,
            viewport,
            config,
            longest: Longest::of(viewport.layout(), stations.len()),
            ticks: RowTicks::names_alone(),
            // No station opens.
            child: ChildRows::Covered(RowTicks::default()),
            stable_viewport: data.stable_viewport,
            on_list: RadiosMessage::SlotList,
        };
        list.view(
            stations,
            move |station, lines, ctx| {
                let plays = plays(station);
                let ink = ctx.slot_style(plays, plays, 0).text_color;
                let logo = logos.get(&station.id);
                let row = LibraryRow {
                    form: RowForm::Closed,
                    index: String::new(),
                    lead: RowLead::Cover(if logo.is_some() {
                        RowCover::One(logo, None)
                    } else {
                        RowCover::Glyph(RADIO_TOWER_ICON_PATH, ink)
                    }),
                    names: RowNames::new(
                        NameLink::plain(station.name.clone()),
                        Some(NameLink::plain(station_address(station).to_owned())),
                    ),
                    note: None,
                };
                if plays {
                    (lines.rows).playing_row(row, &lines.columns, |_| None, ctx)
                } else {
                    (lines.rows).row(row, &lines.columns, |_| None, ctx)
                }
            },
            move |station, button, ctx| {
                let plays = plays(station);
                let button = glow_overlay(button, ctx.slot_style(plays, plays, 0), ctx);
                with_station_menu(station, ctx.item_index, button, open_menu)
            },
        )
    }
}
