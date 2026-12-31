//! The page's rows: the period bar, the tiles, the chart and Most Played.

use iced::{
    Alignment, Border, Color, Element, Length, Padding, Widget as _,
    widget::{Column, Row, Space, container, mouse_area, responsive},
};
use nokkvi_data::{
    types::{
        history::Day,
        stats::{PeriodKind, Ranked, Stats},
    },
    utils::noun::Noun,
};

use super::{StatsMessage, StatsPage, StatsViewData, sizes::StatsSizes};
use crate::{
    View,
    state::{
        BarSpan, PeriodPick, StatsRow, StatsStamp, StatsState, Tile, TopTab, bar_labels, bar_name,
    },
    theme,
    views::{
        RowCovers,
        library_list::{ChildRows, LibraryListView, ListLines, RowPress},
        library_row::{LibraryRow, Longest, RowForm, RowNames, RowTicks},
        one_line_row::{NameLink, RowCover, RowLead},
        song_cover_key,
        song_list_pane::SONG_ROW_COLUMN_SPACING,
    },
    widgets::{
        self,
        chart::{BarLabel, Bars, ChartLook, Hands, bars},
        context_menu::{
            artist_entries, batch_entries, day_entries, library_entries_with_folder,
            song_entries_with_folder, wrap_library_row,
        },
        hover_overlay::HoverOverlay,
        list_layout::ListViewport,
        slot_list::{
            SLOT_LIST_SLOT_PADDING, SlotListConfig, SlotListRowContext,
            slot_list_static_icon_color, slot_list_text,
        },
        text_measure::{TextFace, text_width},
    },
};

/// The rows a long list shows once it is unfolded.
pub(crate) const TOP_ALL: usize = 100;

/// What the rows are drawn from.
#[derive(Clone, Copy)]
struct Drawn<'a> {
    state: &'a StatsState,
    stamp: StatsStamp,
    stats: &'a Stats,
    history: &'a crate::state::HistoryState,
    covers: RowCovers<'a>,
    menus: widgets::context_menu::RowMenus<'a>,
    today: Day,
    sizes: StatsSizes,
    /// The bars of Most Played, and the widest count after them.
    top_bar: f32,
    count: f32,
}

impl StatsPage {
    /// The page's rows as a list `width` px wide; `None` before there are any
    /// numbers.
    pub(super) fn page<'a>(
        &'a self,
        data: &StatsViewData<'a>,
        viewport: &'a ListViewport,
        config: SlotListConfig,
        width: f32,
    ) -> Option<Element<'a, StatsMessage>> {
        let (stamp, stats) = data.stats.shown.as_ref()?;
        let sizes = StatsSizes::of(&viewport.layout().metrics());
        let most = data.stats.top().first().map_or(0, |top| top.plays);
        let face = TextFace::new(sizes.small, theme::ui_font());
        let share = if sizes.tiles_in_a_row(width) == 2 {
            0.12
        } else {
            0.18
        };
        let drawn = Drawn {
            state: data.stats,
            stamp: *stamp,
            stats,
            history: data.history,
            covers: RowCovers {
                minis: data.album_art,
                placeholders: data.placeholders,
            },
            menus: data.menus,
            today: Day::today(),
            sizes,
            top_bar: (width * share).round(),
            count: text_width(&widgets::format_count_with_commas(most), face).ceil(),
        };
        let mut ticks = RowTicks::names_alone();
        ticks.index = true;
        let list = LibraryListView {
            slot_list: &self.common.slot_list,
            viewport,
            config,
            longest: Longest::of(viewport.layout(), TOP_ALL),
            ticks,
            // No row opens.
            child: ChildRows::Covered(RowTicks::default()),
            stable_viewport: data.stable_viewport,
            on_list: StatsMessage::SlotList,
        };
        Some(list.view_with(
            &data.stats.rows[..],
            RowPress::Plays,
            None,
            move |row: &StatsRow, lines, ctx| match row {
                StatsRow::Period => drawn.period_bar(ctx),
                StatsRow::Tiles => drawn.tiles(ctx),
                StatsRow::Chart => drawn.chart(ctx),
                StatsRow::MostPlayed => drawn.most_played(ctx),
                StatsRow::Top(place) => drawn.top_row(*place, lines, ctx),
                StatsRow::ShowMore => drawn.show_more(lines, ctx),
                StatsRow::Note(says) => drawn.note(says),
            },
            move |row, button, ctx| drawn.with_menu(*row, button, ctx.item_index),
            |_| false,
        ))
    }
}

impl<'a> Drawn<'a> {
    fn face(&self) -> TextFace {
        TextFace::new(self.sizes.small, theme::ui_font())
    }

    fn bold(words: String, size: f32, ink: Color) -> Element<'a, StatsMessage> {
        slot_list_text(words, size, ink)
            .font(theme::weighted_ui_font(iced::font::Weight::Bold))
            .boxed()
    }

    fn period_bar(&self, ctx: &SlotListRowContext) -> Element<'a, StatsMessage> {
        let state = self.state;
        let reach = self.history.log_reach();
        let there = state.period_picks(reach, self.today);
        let picked = state.period_picked().filter(|_| ctx.is_center);
        let kinds = PeriodKind::ALL.map(|kind| {
            let pick = PeriodPick::Kind(kind);
            self.chip(
                kind_label(kind),
                state.period.kind() == Some(kind),
                picked == Some(pick),
                StatsMessage::PressPeriod(pick),
            )
        });
        let step = |pick, icon| self.step(icon, picked == Some(pick), there.contains(&pick), pick);
        let label = Self::bold(state.period.label(), self.sizes.title, theme::fg0());
        // As much room for every month's name, so the arrows stand still.
        let widest = self.label_width();
        let row = Row::<Element<'a, StatsMessage>>::new()
            .extend(kinds)
            .spacing(2.0)
            .align_y(Alignment::Center);
        let row = container(row)
            .padding(2.0)
            .style(|_theme| container::Style {
                background: Some(theme::bg0_hard().into()),
                border: Border {
                    radius: theme::ui_radius_md(),
                    ..Border::default()
                },
                ..container::Style::default()
            });
        let steps = Row::<Element<'a, StatsMessage>>::new()
            .push(step(PeriodPick::Earlier, "assets/icons/chevron-left.svg"))
            .push(
                container(label)
                    .width(Length::Fixed(widest))
                    .align_x(Alignment::Center)
                    .boxed(),
            )
            .push(step(PeriodPick::Later, "assets/icons/chevron-right.svg"))
            .align_y(Alignment::Center);
        // All of the log has no neighbours.
        let steps = if state.period.kind() == Some(PeriodKind::AllTime) {
            Space::new().boxed()
        } else {
            steps.boxed()
        };
        let line = Row::<Element<'a, StatsMessage>>::new()
            .push(row.boxed())
            .push(Space::new().width(Length::Fill).boxed())
            .push(steps)
            .align_y(Alignment::Center);
        Self::ringed(line.boxed(), Some(theme::bg0()), ctx)
    }

    /// Room for the longest name a period of this kind has.
    fn label_width(&self) -> f32 {
        let face = TextFace::new(
            self.sizes.title,
            theme::weighted_ui_font(iced::font::Weight::Bold),
        );
        let own = self.state.period.label();
        let least = match self.state.period.kind() {
            Some(PeriodKind::Month) => "September 2026",
            Some(PeriodKind::Year) => "2026",
            Some(PeriodKind::Week | PeriodKind::AllTime) | None => "",
        };
        text_width(&own, face).max(text_width(least, face)).ceil() + 8.0
    }

    /// A line of controls on `fill`, in the ring while the cursor is on it.
    fn ringed(
        line: Element<'a, StatsMessage>,
        fill: Option<Color>,
        ctx: &SlotListRowContext,
    ) -> Element<'a, StatsMessage> {
        let on = ctx.is_center;
        container(line)
            .padding([0.0, SLOT_LIST_SLOT_PADDING])
            .style(move |_theme| ground(on, fill))
            .width(Length::Fill)
            .height(Length::Fill)
            .align_y(Alignment::Center)
            .clip(true)
            .boxed()
    }

    /// One of a few to choose from. `picked` is where Left and Right stand.
    fn chip(
        &self,
        label: &str,
        on: bool,
        picked: bool,
        press: StatsMessage,
    ) -> Element<'a, StatsMessage> {
        let (fill, line, ink) = if on {
            (
                theme::accent_fill(),
                theme::accent_fill(),
                theme::on_accent_fill(),
            )
        } else if picked {
            (
                Color::TRANSPARENT,
                theme::accent_bright(),
                theme::accent_bright(),
            )
        } else {
            (Color::TRANSPARENT, Color::TRANSPARENT, theme::fg2())
        };
        let radius = theme::ui_radius_sm();
        let chip = container(slot_list_text(label, self.sizes.small, ink))
            .padding([self.sizes.small * 0.35, self.sizes.small * 0.9])
            .style(move |_theme| container::Style {
                background: Some(fill.into()),
                border: Border {
                    color: line,
                    width: 1.0,
                    radius,
                },
                ..container::Style::default()
            });
        let chip = HoverOverlay::new(chip)
            .border_radius(radius)
            .on_accent_surface(on);
        mouse_area(chip)
            .on_press(press)
            .interaction(iced::mouse::Interaction::Pointer)
            .boxed()
    }

    /// The arrow to the period before or after; dimmed where there is none.
    fn step(
        &self,
        icon: &'static str,
        picked: bool,
        there: bool,
        pick: PeriodPick,
    ) -> Element<'a, StatsMessage> {
        let ink = if picked {
            theme::accent_bright()
        } else if there {
            theme::fg1()
        } else {
            theme::bg3()
        };
        let size = (self.sizes.title * 1.3).round();
        let arrow = crate::embedded_svg::svg_widget(icon)
            .width(Length::Fixed(size))
            .height(Length::Fixed(size))
            .style(move |_theme, _status| iced::widget::svg::Style { color: Some(ink) });
        let radius = theme::ui_radius_sm();
        let line = if picked {
            theme::accent_bright()
        } else {
            Color::TRANSPARENT
        };
        let button = container(arrow)
            .padding([3.0, 8.0])
            .style(move |_theme| container::Style {
                border: Border {
                    color: line,
                    width: 1.0,
                    radius,
                },
                ..container::Style::default()
            });
        let button = HoverOverlay::new(button)
            .border_radius(radius)
            .wash_enabled(there);
        if !there {
            return button.boxed();
        }
        mouse_area(button)
            .on_press(StatsMessage::PressPeriod(pick))
            .interaction(iced::mouse::Interaction::Pointer)
            .boxed()
    }

    fn tiles(&self, ctx: &SlotListRowContext) -> Element<'a, StatsMessage> {
        // The layout knew the width when it gave the row its height.
        let lines = (ctx.row_height / (self.sizes.tile + self.sizes.gap)).round();
        let in_a_row = if lines > 2.0 { 2 } else { 4 };
        let on = ctx.is_center.then_some(self.state.tile);
        let rows = Tile::ALL.chunks(in_a_row).map(|tiles| {
            Row::<Element<'a, StatsMessage>>::new()
                .extend(tiles.iter().map(|tile| self.tile(*tile, on == Some(*tile))))
                .spacing(self.sizes.gap)
                .height(Length::Fill)
                .boxed()
        });
        Column::<Element<'a, StatsMessage>>::new()
            .extend(rows)
            .spacing(self.sizes.gap)
            .height(Length::Fill)
            .boxed()
    }

    fn tile(&self, tile: Tile, on: bool) -> Element<'a, StatsMessage> {
        let totals = &self.stats.totals;
        let figure = if tile.needs_songs() && self.state.waits_for_songs {
            "…".to_owned()
        } else {
            tile.figure(totals)
        };
        let says = tile.says(totals, self.stamp.period, self.today);
        let (sizes, face) = (self.sizes, self.face());
        let number = Self::bold(figure, sizes.figure, theme::fg0());
        let words = responsive(move |room| {
            let fits = says
                .iter()
                .find(|says| text_width(says, face) <= room.width);
            let says = fits.or_else(|| says.last()).cloned().unwrap_or_default();
            slot_list_text(says, sizes.small, theme::fg3()).boxed()
        });
        let words = container(words)
            .width(Length::Fill)
            .height(Length::Fixed((sizes.small * 1.4).ceil()));
        let inside = Column::<Element<'a, StatsMessage>>::new()
            .push(number)
            .push(words.boxed())
            .width(Length::Fill);
        let card = container(inside)
            .padding([0.0, 10.0])
            .style(move |_theme| ground(on, Some(theme::bg0())))
            .width(Length::Fill)
            .height(Length::Fill)
            .align_y(Alignment::Center)
            .clip(true);
        let opens = !matches!(tile, Tile::Hours | Tile::NewArtists | Tile::DaysInARow);
        let card = HoverOverlay::new(card)
            .border_radius(theme::ui_radius_md())
            .wash_enabled(opens);
        let card = mouse_area(card).on_press(StatsMessage::PressTile(tile));
        if opens {
            card.interaction(iced::mouse::Interaction::Pointer).boxed()
        } else {
            card.boxed()
        }
    }

    fn chart(&self, ctx: &SlotListRowContext) -> Element<'a, StatsMessage> {
        let (stats, period) = (self.stats, self.stamp.period);
        let title = (stats.bars.first()).map_or("Plays", |bar| BarSpan::of(bar).title());
        let picked = self.state.bar_picked().filter(|_| ctx.is_center);
        let pointed = self.state.pointed;
        let value = (pointed.or(picked)).and_then(|bar| stats.bars.get(bar));
        let value = value.map(|bar| {
            let plays = widgets::count_with_commas(bar.plays as usize, Noun::PLAY);
            let words = format!("{}: {plays}", bar_name(bar, period));
            slot_list_text(words, self.sizes.small, theme::fg3()).boxed()
        });
        let heading = Row::<Element<'a, StatsMessage>>::new()
            .push(Self::bold(title.to_owned(), self.sizes.title, theme::fg0()))
            .extend(value)
            .spacing(12.0)
            .align_y(Alignment::Center);
        let heading = container(heading)
            .padding([0.0, SLOT_LIST_SLOT_PADDING])
            .height(Length::Fixed(self.sizes.heading))
            .align_y(Alignment::Center);

        let labels = stats.bars.iter().map(|bar| {
            let (full, short) = bar_labels(bar, period);
            BarLabel { full, short }
        });
        const PADDING: Padding = Padding {
            top: 10.0,
            right: 12.0,
            bottom: 6.0,
            left: 12.0,
        };
        let drawn = bars(
            Bars {
                values: stats.bars.iter().map(|bar| bar.plays).collect(),
                labels: labels.collect(),
            },
            self.sizes.chart - PADDING.y(),
            ChartLook::themed(self.sizes.small),
            picked,
            Hands {
                press: Some(StatsMessage::PressBar),
                point: Some(StatsMessage::PointBar),
                pointed,
            },
        );
        let on = ctx.is_center;
        let chart = container(drawn)
            .padding(PADDING)
            .style(move |_theme| ground(on, Some(theme::bg0())))
            .width(Length::Fill)
            .height(Length::Fill);
        Column::<Element<'a, StatsMessage>>::new()
            .push(heading.boxed())
            .push(chart.boxed())
            .boxed()
    }

    fn most_played(&self, ctx: &SlotListRowContext) -> Element<'a, StatsMessage> {
        let tabs = TopTab::ALL.map(|tab| {
            self.chip(
                tab.label(),
                self.state.tab == tab,
                false,
                StatsMessage::PickTab(tab),
            )
        });
        let tabs = Row::<Element<'a, StatsMessage>>::new()
            .extend(tabs)
            .spacing(2.0)
            .align_y(Alignment::Center);
        let title = Self::bold("Most Played".to_owned(), self.sizes.title, theme::fg0());
        let line = Row::<Element<'a, StatsMessage>>::new()
            .push(container(title).width(Length::Fill).boxed())
            .push(tabs.boxed())
            .align_y(Alignment::Center);
        Self::ringed(line.boxed(), None, ctx)
    }

    fn top_row(
        &self,
        place: usize,
        lines: &ListLines,
        ctx: &SlotListRowContext,
    ) -> Element<'a, StatsMessage> {
        let Some(entry) = self.state.top().get(place) else {
            return Space::new().boxed();
        };
        let song = (entry.cover_song.as_deref()).and_then(|id| self.history.server_song(id));
        let cover = song.and_then(|song| self.covers.get(song_cover_key(&song.song)?));
        let by = (!entry.by.is_empty()).then(|| NameLink::plain(entry.by.clone()));
        let row = LibraryRow {
            form: RowForm::Closed,
            index: (place + 1).to_string(),
            lead: RowLead::Cover(RowCover::One(cover, None)),
            names: RowNames::by(NameLink::plain(entry.name.clone()), by),
            note: None,
        };
        let tail = self.top_tail(entry, ctx);
        lines.rows.row_ending_in(row, &lines.columns, tail, ctx)
    }

    /// The bar of an entry beside the others', and its plays.
    fn top_tail(&self, entry: &Ranked, ctx: &SlotListRowContext) -> Element<'a, StatsMessage> {
        let most = (self.state.top().first()).map_or(1, |top| top.plays.max(1));
        let length = (self.top_bar * entry.plays as f32 / most as f32).max(2.0);
        let thick = (self.sizes.small * 0.7).round();
        let radius = theme::ui_radius_xs().top_left.min(thick / 2.0);
        let bar = container(Space::new())
            .width(Length::Fixed(length.round()))
            .height(Length::Fixed(thick))
            .style(move |_theme| container::Style {
                background: Some(theme::accent().into()),
                border: Border {
                    radius: iced::border::Radius::default().right(radius),
                    ..Border::default()
                },
                ..container::Style::default()
            });
        let bar = container(bar).width(Length::Fixed(self.top_bar));
        let style = ctx.slot_style(false, false, 0);
        let plays = widgets::format_count_with_commas(entry.plays);
        let count = container(slot_list_text(plays, self.sizes.small, style.text_color))
            .width(Length::Fixed(self.count + 1.0))
            .align_x(Alignment::End);
        Row::<Element<'a, StatsMessage>>::new()
            .push(bar.boxed())
            .push(count.boxed())
            .spacing(10.0)
            .align_y(Alignment::Center)
            .height(Length::Fill)
            .boxed()
    }

    fn show_more(&self, lines: &ListLines, ctx: &SlotListRowContext) -> Element<'a, StatsMessage> {
        let says = if self.state.whole_list {
            format!("Show {}", crate::state::TOP_FIRST)
        } else {
            format!("Show {}", self.state.top().len())
        };
        let style = ctx.slot_style(false, false, 0);
        let dim = slot_list_static_icon_color(style, theme::fg4(), 1.0);
        // Under the names.
        let past = |column: Option<f32>| column.map_or(0.0, |it| it + SONG_ROW_COLUMN_SPACING);
        let before = past(lines.columns.index) + past(lines.columns.lead);
        container(slot_list_text(says, self.sizes.small, dim))
            .padding(Padding {
                left: SLOT_LIST_SLOT_PADDING + before,
                ..Padding::ZERO
            })
            .style(move |_theme| style.to_container_style())
            .width(Length::Fill)
            .height(Length::Fill)
            .align_y(Alignment::Center)
            .boxed()
    }

    fn note(&self, says: &'static str) -> Element<'a, StatsMessage> {
        container(slot_list_text(says, self.sizes.small, theme::fg4()))
            .center_x(Length::Fill)
            .center_y(Length::Fill)
            .clip(true)
            .boxed()
    }

    /// `button` with the menu of what the row stands for.
    fn with_menu(
        &self,
        row: StatsRow,
        button: Element<'a, StatsMessage>,
        index: usize,
    ) -> Element<'a, StatsMessage> {
        let entries = match row {
            StatsRow::MostPlayed if !self.state.top_on_show().is_empty() => day_entries(),
            StatsRow::Top(place) => {
                let known = self
                    .state
                    .top()
                    .get(place)
                    .is_some_and(|top| top.id.is_some());
                if !known {
                    return button;
                }
                top_entries(self.state.tab)
            }
            StatsRow::Period
            | StatsRow::Tiles
            | StatsRow::Chart
            | StatsRow::MostPlayed
            | StatsRow::ShowMore
            | StatsRow::Note(_) => return button,
        };
        wrap_library_row(
            View::Stats,
            index,
            button,
            entries,
            self.menus,
            StatsMessage::ContextMenuAction,
            StatsMessage::SetOpenMenu,
        )
    }
}

/// The menu of an entry, as in the view of its kind. Get Info wants the whole
/// album or artist, which the log doesn't have.
pub(crate) fn top_entries(tab: TopTab) -> Vec<widgets::context_menu::LibraryContextEntry> {
    use widgets::context_menu::LibraryContextEntry::{GetInfo, Separator};
    let mut entries = match tab {
        TopTab::Songs => return song_entries_with_folder(),
        TopTab::Artists => artist_entries(),
        TopTab::Albums => library_entries_with_folder(),
        TopTab::Genres => return batch_entries(),
    };
    entries.retain(|entry| !matches!(entry, GetInfo));
    if matches!(entries.last(), Some(Separator)) {
        entries.pop();
    }
    entries
}

fn kind_label(kind: PeriodKind) -> &'static str {
    match kind {
        PeriodKind::Week => "Week",
        PeriodKind::Month => "Month",
        PeriodKind::Year => "Year",
        PeriodKind::AllTime => "All Time",
    }
}

/// What a tile, the chart and a heading stand on: a list row's card, or the
/// page itself (`None`), and the cursor's ring.
fn ground(on: bool, fill: Option<Color>) -> container::Style {
    let (color, width) = if on {
        (
            theme::selection_ring_on(fill.unwrap_or_else(theme::bg0)),
            2.0,
        )
    } else if fill.is_some() {
        (theme::border(), 1.0)
    } else {
        (Color::TRANSPARENT, 0.0)
    };
    container::Style {
        background: fill.map(Into::into),
        border: Border {
            color,
            width,
            radius: theme::ui_radius_md(),
        },
        ..container::Style::default()
    }
}
