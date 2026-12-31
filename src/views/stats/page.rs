//! The page's rows, from the period bar down to nokkvi's own play record.

use iced::{
    Alignment, Border, Color, Element, Length, Padding, Widget as _,
    widget::{Column, Row, Space, container, mouse_area, responsive},
};
use nokkvi_data::{
    types::{
        day_picker::Month,
        history::{Day, day_of},
        stats::{Period, PeriodKind, Ranked, Stats, long_date},
    },
    utils::noun::Noun,
};

use super::{
    StatsMessage, StatsPage, StatsViewData,
    sizes::StatsSizes,
    view::{hangs_from_the_name, span_menu},
};
use crate::{
    View,
    state::{
        BarSpan, Entry, PartState, PeriodPick, StatsRow, StatsStamp, StatsState, Tile, TopTab,
        bar_labels, bar_name, hour_name, new_artists_note, time_heard,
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
        chart::{BarLabel, Bars, ChartLook, Hands, HourGrid, bars, hour_grid},
        checkbox_dropdown::HeaderMenu,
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

/// Between a chart and its box.
const CHART_PADDING: Padding = Padding {
    top: 10.0,
    right: 12.0,
    bottom: 6.0,
    left: 12.0,
};

/// How strongly an entry stands there that the library lacks.
const MISSING_OPACITY: f32 = 0.5;

/// The sides of a chip and of the recap's button, in its letters.
const CHIP_SIDE: f32 = 0.9;
/// The sides of an arrow of the period bar.
const STEP_SIDE: f32 = 8.0;
/// The recap's button: its glyph in its letters, what stands between the two,
/// and what keeps it off the arrows.
const YEAR_GLYPH: f32 = 1.2;
const YEAR_GAP: f32 = 6.0;
const YEAR_APART: f32 = 12.0;

/// An arrow of the period bar.
fn step_size(sizes: &StatsSizes) -> f32 {
    (sizes.title * 1.3).round()
}

/// How the period bar is laid out in the width it has: every name of a kind in
/// the same place, so that the arrows stay where they are.
pub(crate) struct PeriodBar {
    /// The period's name, or what stands there for all of the log.
    pub name: String,
    pub name_width: f32,
    /// There is room for the recap's button beside everything else.
    pub has_your_year: bool,
}

impl PeriodBar {
    /// `first` is the day of the log's first play, `width` the page's.
    pub(crate) fn new(
        state: &StatsState,
        sizes: &StatsSizes,
        first: Option<Day>,
        width: f32,
    ) -> Self {
        let small = TextFace::new(sizes.small, theme::ui_font());
        let bold = theme::weighted_ui_font(iced::font::Weight::Bold);
        let chip = |says: &str| text_width(says, small) + 2.0 * sizes.small * CHIP_SIDE + 2.0;
        let kinds: f32 = PeriodKind::ALL
            .map(|kind| chip(kind_label(kind)) + 2.0)
            .iter()
            .sum();
        let year = YEAR_APART + chip("Your 2026") + sizes.small * YEAR_GLYPH + YEAR_GAP;
        let room = width - 2.0 * SLOT_LIST_SLOT_PADDING - kinds - 8.0;

        // All of the log has no neighbours, but a beginning.
        let (face, arrows) = if state.period == Period::AllTime {
            (small, 0.0)
        } else {
            let arrows = 2.0 * (step_size(sizes) + 2.0 * STEP_SIDE);
            (TextFace::new(sizes.title, bold), arrows)
        };
        let names = match (state.period, first) {
            // ListenBrainz counts all time by years.
            (Period::AllTime, Some(first)) if state.is_listens() => {
                let since = format!("Since {}", first.year);
                [since.clone(), since.clone(), since]
            }
            (Period::AllTime, Some(first)) => {
                let [_, _, short] = Period::Month(Month::of(first)).short_labels();
                let short = short.get(..3).unwrap_or(&short);
                let short = format!("Since {short} {}, {}", first.day, first.year);
                [format!("Since {}", long_date(first)), short.clone(), short]
            }
            (Period::AllTime, None) => Default::default(),
            (period, _) => period.short_labels(),
        };
        let widest = |which: usize| {
            let others = (state.period.alike().into_iter())
                .filter(|other| *other != Period::AllTime)
                .map(|other| other.short_labels()[which].clone());
            others
                .chain([names[which].clone()])
                .map(|name| text_width(&name, face))
                .fold(0.0, f32::max)
                + 8.0
        };
        let which = (0..2)
            .find(|which| arrows + widest(*which) <= room)
            .unwrap_or(2);
        // Even the shortest is cut before an arrow goes.
        let name_width = widest(which).min((room - arrows).max(0.0));
        Self {
            has_your_year: arrows + name_width + year <= room,
            name: names[which].clone(),
            name_width,
        }
    }
}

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
    width: f32,
    /// How many tiles stand side by side.
    in_a_row: usize,
    /// The bars of Most Played, and the widest count after them.
    top_bar: f32,
    count: f32,
    keeps_record: bool,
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
        let in_a_row = sizes.tiles_in_a_row(width);
        let share = if in_a_row == 2 { 0.12 } else { 0.18 };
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
            width,
            in_a_row,
            keeps_record: data.keeps_record,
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
            row_press,
            None,
            move |row: &StatsRow, lines, ctx| match row {
                StatsRow::Period => drawn.period_bar(ctx),
                StatsRow::Tiles => drawn.tiles(ctx),
                StatsRow::Chart => drawn.chart(ctx),
                StatsRow::MostPlayed => drawn.most_played(ctx),
                StatsRow::Top(place) => drawn.top_row(*place, lines, ctx),
                StatsRow::ShowMore => drawn.quiet_row(drawn.show_more(), lines, ctx),
                StatsRow::Hours => drawn.hours(ctx),
                StatsRow::NewArtists => {
                    let says = new_artists_note(drawn.stats.totals.new_artists);
                    drawn.heading_row("New Artists", vec![says], ctx)
                }
                StatsRow::NewArtist(place) => drawn.new_artist(*place, lines, ctx),
                StatsRow::Record => drawn.record(ctx),
                StatsRow::MostSkipped => {
                    let says = [
                        "you went to another song before 90 % of it",
                        "left before 90 %",
                    ];
                    drawn.heading_row("Most Skipped", says.map(str::to_owned).into(), ctx)
                }
                StatsRow::Skipped(place) => drawn.skipped(*place, lines, ctx),
                StatsRow::ClearRecord => {
                    drawn.quiet_row("Clear This Record...".to_owned(), lines, ctx)
                }
            },
            move |row, button, ctx| drawn.with_menu(*row, button, ctx.item_index),
            |_| false,
        ))
    }
}

/// What a click on a row does once the ring is on it. What is inside a row has
/// presses of its own, and the ground around that none: `ActivateCenter`, a
/// click on the ring's row, is Enter too, which presses what was picked last.
fn row_press(row: &StatsRow) -> RowPress {
    match row {
        StatsRow::Top(_) | StatsRow::NewArtist(_) | StatsRow::Skipped(_) => RowPress::Plays,
        StatsRow::ShowMore | StatsRow::ClearRecord => RowPress::Acts,
        StatsRow::Period
        | StatsRow::Tiles
        | StatsRow::Chart
        | StatsRow::MostPlayed
        | StatsRow::Hours
        | StatsRow::NewArtists
        | StatsRow::Record
        | StatsRow::MostSkipped => RowPress::Marks,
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
        let PeriodBar {
            name,
            name_width: widest,
            has_your_year,
        } = PeriodBar::new(state, &self.sizes, state.since(reach), self.width);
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
        // All of the log has no neighbours.
        let on_name = picked == Some(PeriodPick::Days);
        let steps = if state.period == Period::AllTime {
            let label = container(slot_list_text(name, self.sizes.small, theme::fg3()))
                .width(Length::Fixed(widest))
                .align_x(Alignment::End);
            self.named_days(label.boxed(), on_name)
        } else {
            let label = container(Self::bold(name, self.sizes.title, theme::fg0()))
                .width(Length::Fixed(widest))
                .align_x(Alignment::Center);
            Row::<Element<'a, StatsMessage>>::new()
                .push(step(PeriodPick::Earlier, "assets/icons/chevron-left.svg"))
                .push(self.named_days(label.boxed(), on_name))
                .push(step(PeriodPick::Later, "assets/icons/chevron-right.svg"))
                .align_y(Alignment::Center)
                .boxed()
        };
        let year = (state.your_year()).filter(|_| has_your_year);
        let year = year.map(|year| {
            let button = self.your_year(year, picked == Some(PeriodPick::YourYear));
            container(button)
                .padding(Padding::ZERO.left(YEAR_APART))
                .boxed()
        });
        let line = Row::<Element<'a, StatsMessage>>::new()
            .push(row.boxed())
            .push(Space::new().width(Length::Fill).boxed())
            .push(steps)
            .extend(year)
            .align_y(Alignment::Center);
        let bar = Self::ringed(line.boxed(), Some(theme::bg0()), ctx);
        self.over_note(StatsRow::Period, bar)
    }

    /// The period's name, under which the calendar opens where days can be
    /// picked.
    fn named_days(
        &self,
        name: Element<'a, StatsMessage>,
        picked: bool,
    ) -> Element<'a, StatsMessage> {
        if self.state.is_listens() {
            return name;
        }
        let radius = theme::ui_radius_sm();
        let line = if picked {
            theme::accent_bright()
        } else {
            Color::TRANSPARENT
        };
        let name = container(name)
            .padding([3.0, 0.0])
            .style(move |_theme| container::Style {
                border: Border {
                    color: line,
                    width: 1.0,
                    radius,
                },
                ..container::Style::default()
            });
        let mut menu = HeaderMenu::days(
            "",
            "",
            View::Stats,
            self.menus.open.filter(|menu| hangs_from_the_name(menu)),
            // The press below opens it.
            || span_menu((Day::today(), Day::today()), None),
            StatsMessage::SetOpenMenu,
            StatsMessage::DayPicker,
        );
        menu.on_open_change = Box::new(|opens| {
            opens.map_or(StatsMessage::SetOpenMenu(None), |_| {
                StatsMessage::PressPeriod(PeriodPick::Days)
            })
        });
        menu.under(HoverOverlay::new(name).border_radius(radius).boxed())
            .boxed()
    }

    /// The `row` as it is drawn, over the plain words that belong to it.
    fn over_note(
        &self,
        row: StatsRow,
        drawn: Element<'a, StatsMessage>,
    ) -> Element<'a, StatsMessage> {
        let Some(says) = self.state.note_under(row) else {
            return drawn;
        };
        // Trouble takes a sentence or two.
        let says = slot_list_text(says, self.sizes.small, theme::fg4())
            .wrapping(iced::widget::text::Wrapping::Word)
            .align_x(Alignment::Center);
        let note = container(says)
            .padding([0.0, SLOT_LIST_SLOT_PADDING])
            .center_x(Length::Fill)
            .center_y(Length::Fixed(self.sizes.note()))
            .clip(true);
        Column::<Element<'a, StatsMessage>>::new()
            .push(container(drawn).height(Length::Fill).boxed())
            .push(note.boxed())
            .boxed()
    }

    /// The button that opens the recap of `year`.
    fn your_year(&self, year: i32, picked: bool) -> Element<'a, StatsMessage> {
        let glyph = (self.sizes.small * YEAR_GLYPH).round();
        let icon = crate::embedded_svg::svg_widget("assets/icons/sparkles.svg")
            .width(Length::Fixed(glyph))
            .height(Length::Fixed(glyph))
            .style(|_theme, _status| iced::widget::svg::Style {
                color: Some(theme::accent_bright()),
            });
        let words = slot_list_text(format!("Your {year}"), self.sizes.small, theme::fg0());
        let line = Row::<Element<'a, StatsMessage>>::new()
            .push(icon.boxed())
            .push(words.boxed())
            .spacing(YEAR_GAP)
            .align_y(Alignment::Center);
        let radius = theme::ui_radius_sm();
        let edge = if picked {
            theme::accent_bright()
        } else {
            theme::bg2()
        };
        let button = container(line)
            .padding([self.sizes.small * 0.35, self.sizes.small * CHIP_SIDE])
            .style(move |_theme| container::Style {
                background: Some(theme::bg2().into()),
                border: Border {
                    color: edge,
                    width: 1.0,
                    radius,
                },
                ..container::Style::default()
            });
        mouse_area(HoverOverlay::new(button).border_radius(radius))
            .on_press(StatsMessage::YourYear)
            .interaction(iced::mouse::Interaction::Pointer)
            .boxed()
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
            .padding([self.sizes.small * 0.35, self.sizes.small * CHIP_SIDE])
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
        let size = step_size(&self.sizes);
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
            .padding([3.0, STEP_SIDE])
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
        let on = ctx.is_center.then_some(self.state.tile);
        let tiles = self.state.tiles();
        let tiles = tiles.into_iter();
        self.side_by_side(
            tiles
                .map(|tile| self.tile(tile, on == Some(tile)))
                .collect(),
        )
    }

    /// Tiles in lines of as many as fit.
    fn side_by_side(&self, tiles: Vec<Element<'a, StatsMessage>>) -> Element<'a, StatsMessage> {
        let mut tiles = tiles.into_iter().peekable();
        let mut lines = Column::<Element<'a, StatsMessage>>::new()
            .spacing(self.sizes.gap)
            .height(Length::Fill);
        while tiles.peek().is_some() {
            let line = Row::<Element<'a, StatsMessage>>::new()
                .extend(tiles.by_ref().take(self.in_a_row))
                .spacing(self.sizes.gap)
                .height(Length::Fill);
            lines = lines.push(line.boxed());
        }
        lines.boxed()
    }

    fn tile(&self, tile: Tile, on: bool) -> Element<'a, StatsMessage> {
        let totals = &self.stats.totals;
        let figure = if self.state.tile_state(tile) == PartState::Waiting {
            "…".to_owned()
        } else {
            tile.figure(totals)
        };
        let says = tile.says(totals, self.stamp.period, self.state.is_running(self.today));
        let card = self.figure_card(figure, says, on);
        let opens = match tile {
            Tile::Hours | Tile::DaysInARow => false,
            Tile::NewArtists => !self.stats.new_artists.is_empty(),
            Tile::Plays | Tile::Songs | Tile::Artists | Tile::Albums | Tile::BusiestDay => true,
        };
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

    /// A number over the first of the words that fits.
    fn figure_card(
        &self,
        figure: String,
        says: Vec<String>,
        on: bool,
    ) -> Element<'a, StatsMessage> {
        let sizes = self.sizes;
        let inside = Column::<Element<'a, StatsMessage>>::new()
            .push(Self::bold(figure, sizes.figure, theme::fg0()))
            .push(self.fitting(says, theme::fg3(), true))
            .width(Length::Fill);
        container(inside)
            .padding([0.0, 10.0])
            .style(move |_theme| ground(on, Some(theme::bg0())))
            .width(Length::Fill)
            .height(Length::Fill)
            .align_y(Alignment::Center)
            .clip(true)
            .boxed()
    }

    /// The first of `says` that fits its place in one line. Where none does,
    /// the last one as far as it goes, or nothing at all.
    fn fitting(&self, says: Vec<String>, ink: Color, always: bool) -> Element<'a, StatsMessage> {
        let (small, face) = (self.sizes.small, self.face());
        let words = responsive(move |room| {
            let fits = (says.iter()).find(|says| text_width(says, face) <= room.width);
            let says = fits.or_else(|| says.last().filter(|_| always));
            slot_list_text(says.cloned().unwrap_or_default(), small, ink).boxed()
        });
        container(words)
            .width(Length::Fill)
            .height(Length::Fixed((small * 1.4).ceil()))
            .boxed()
    }

    /// The name of a part of the page, and the first of `says` that fits.
    fn heading(&self, title: &str, says: Vec<String>) -> Element<'a, StatsMessage> {
        let line = Row::<Element<'a, StatsMessage>>::new()
            .push(Self::bold(title.to_owned(), self.sizes.title, theme::fg0()))
            .push(self.fitting(says, theme::fg3(), false))
            .spacing(12.0)
            .align_y(Alignment::Center);
        container(line)
            .padding([0.0, SLOT_LIST_SLOT_PADDING])
            .height(Length::Fixed(self.sizes.heading))
            .align_y(Alignment::Center)
            .boxed()
    }

    /// A heading that is a row of its own.
    fn heading_row(
        &self,
        title: &str,
        says: Vec<String>,
        ctx: &SlotListRowContext,
    ) -> Element<'a, StatsMessage> {
        let line = Row::<Element<'a, StatsMessage>>::new()
            .push(Self::bold(title.to_owned(), self.sizes.title, theme::fg0()))
            .push(self.fitting(says, theme::fg3(), false))
            .spacing(12.0)
            .align_y(Alignment::Center);
        Self::ringed(line.boxed(), None, ctx)
    }

    /// A chart in its box, under its heading.
    fn boxed_chart(
        heading: Element<'a, StatsMessage>,
        chart: Element<'a, StatsMessage>,
        ctx: &SlotListRowContext,
    ) -> Element<'a, StatsMessage> {
        let on = ctx.is_center;
        let chart = container(chart)
            .padding(CHART_PADDING)
            .style(move |_theme| ground(on, Some(theme::bg0())))
            .width(Length::Fill)
            .height(Length::Fill);
        Column::<Element<'a, StatsMessage>>::new()
            .push(heading)
            .push(chart.boxed())
            .boxed()
    }

    fn hours(&self, ctx: &SlotListRowContext) -> Element<'a, StatsMessage> {
        let Some(plays) = self.stats.hours else {
            return Space::new().boxed();
        };
        let picked = self.state.hour_picked().filter(|_| ctx.is_center);
        let pointed = self.state.hour_pointed;
        let named = self.state.hour_named(ctx.is_center);
        let says = match (named, self.state.most_hour()) {
            (Some(hour), _) => {
                let plays = self.state.plays_at(hour) as usize;
                let plays = widgets::count_with_commas(plays, Noun::PLAY);
                Some(format!("{}: {plays}", hour_name(hour)))
            }
            (None, Some(most)) => Some(format!("Most on {}", hour_name(most))),
            (None, None) => None,
        };
        let grid = hour_grid(
            HourGrid { plays },
            self.sizes.hours - CHART_PADDING.y(),
            ChartLook::themed(self.sizes.small),
            picked,
            Hands {
                press: Some(StatsMessage::PressHour),
                point: Some(StatsMessage::PointHour),
                pointed,
            },
        );
        let heading = self.heading("When You Listen", says.into_iter().collect());
        Self::boxed_chart(heading, grid, ctx)
    }

    /// nokkvi's own numbers, or why there are none.
    fn record(&self, ctx: &SlotListRowContext) -> Element<'a, StatsMessage> {
        let Some(record) = self.state.own_record() else {
            return Space::new().boxed();
        };
        let since = record.since.map(long_date);
        let notes = since.map_or_else(Vec::new, |since| {
            let off = if self.keeps_record {
                ""
            } else {
                ". Nothing is added while Keep Listening Time is off"
            };
            vec![
                format!("Since {since}, on this PC{off}. Other apps are not in here."),
                format!("Since {since}, on this PC{off}"),
                format!("Since {since}"),
            ]
        });
        let heading = self.heading("Heard in nokkvi", notes);
        let on = ctx.is_center;
        let below = if self.state.record_has_numbers() {
            let finished = widgets::format_count_with_commas(record.finished);
            let skipped = widgets::format_count_with_commas(record.skipped);
            let tiles = [
                (time_heard(record.heard), "really heard"),
                (finished, "heard to the end"),
                (skipped, "skipped"),
                (time_heard(record.radio), "radio"),
            ];
            let tiles =
                tiles.map(|(figure, says)| self.figure_card(figure, vec![says.to_owned()], false));
            // Nothing is picked among them: one ring round the four.
            let ring = container(Space::new())
                .style(move |_theme| ground(on, None))
                .width(Length::Fill)
                .height(Length::Fill);
            iced::widget::stack![self.side_by_side(tiles.into()), ring].boxed()
        } else {
            let says = match (record.since, self.keeps_record) {
                (Some(_), _) => "Nothing heard in nokkvi in this period.",
                (None, true) => "Nothing here yet. It fills up as you listen in nokkvi.",
                (None, false) => "Keep Listening Time is off, in Settings under Playback.",
            };
            container(self.fitting(vec![says.to_owned()], theme::fg3(), true))
                .padding([0.0, SLOT_LIST_SLOT_PADDING])
                .style(move |_theme| ground(on, Some(theme::bg0())))
                .width(Length::Fill)
                .height(Length::Fill)
                .align_y(Alignment::Center)
                .boxed()
        };
        Column::<Element<'a, StatsMessage>>::new()
            .push(heading)
            .push(below)
            .boxed()
    }

    fn new_artist(
        &self,
        place: usize,
        lines: &ListLines,
        ctx: &SlotListRowContext,
    ) -> Element<'a, StatsMessage> {
        let Some(new) = self.stats.new_artists.get(place) else {
            return Space::new().boxed();
        };
        let since = day_of(new.first).map(|day| {
            let said = long_date(day);
            // A year or less shows one year alone.
            let said = match self.stamp.period {
                Period::Week(_) | Period::Month(_) | Period::Year(_) => {
                    said.split(',').next().unwrap_or(&said).to_owned()
                }
                Period::AllTime | Period::Days { .. } => said,
            };
            format!("since {said}")
        });
        let plays = widgets::count_with_commas(new.artist.plays as usize, Noun::PLAY);
        self.entry_row(&new.artist, since, plays, lines, ctx)
    }

    fn skipped(
        &self,
        place: usize,
        lines: &ListLines,
        ctx: &SlotListRowContext,
    ) -> Element<'a, StatsMessage> {
        let song = (self.state.own_record()).and_then(|record| record.most_skipped.get(place));
        let Some((song, skips)) = song else {
            return Space::new().boxed();
        };
        let skips = Noun::new("skip", "skips").count(*skips as usize);
        let by = (!song.by.is_empty()).then(|| song.by.clone());
        self.entry_row(song, by, skips, lines, ctx)
    }

    /// A row without a place in a list: a cover, a name, `beside` it, and
    /// `says` at its end.
    fn entry_row(
        &self,
        entry: &Ranked,
        beside: Option<String>,
        says: String,
        lines: &ListLines,
        ctx: &SlotListRowContext,
    ) -> Element<'a, StatsMessage> {
        let row = LibraryRow {
            form: RowForm::Closed,
            index: String::new(),
            lead: RowLead::Cover(RowCover::One(self.cover(entry), None)),
            names: RowNames::by(
                NameLink::plain(entry.name.clone()),
                beside.map(NameLink::plain),
            ),
            note: None,
        };
        let style = ctx.slot_style(false, false, 0);
        let tail = container(slot_list_text(says, self.sizes.small, style.text_color))
            .height(Length::Fill)
            .align_y(Alignment::Center);
        lines
            .rows
            .row_ending_in(row, &lines.columns, tail.boxed(), ctx)
    }

    fn cover(&self, entry: &Ranked) -> Option<&'a iced::widget::image::Handle> {
        let song = (self.state).song(self.history, entry.cover_song.as_deref()?)?;
        self.covers.get(song_cover_key(&song.song)?)
    }

    fn chart(&self, ctx: &SlotListRowContext) -> Element<'a, StatsMessage> {
        let (stats, period) = (self.stats, self.stamp.period);
        let title = (stats.bars.first()).map_or("Plays", |bar| BarSpan::of(bar).title());
        let picked = self.state.bar_picked().filter(|_| ctx.is_center);
        let pointed = self.state.pointed;
        let value = (self.state.bar_named(ctx.is_center)).and_then(|bar| stats.bars.get(bar));
        let value = value.map(|bar| {
            let plays = widgets::count_with_commas(bar.plays as usize, Noun::PLAY);
            format!("{}: {plays}", bar_name(bar, period))
        });
        let value = value.or_else(|| self.state.chart_words(self.today));
        let heading = self.heading(title, value.into_iter().collect());

        let labels = stats.bars.iter().map(|bar| {
            let (full, short) = bar_labels(bar, period);
            BarLabel { full, short }
        });
        let drawn = bars(
            Bars {
                values: stats.bars.iter().map(|bar| bar.plays).collect(),
                labels: labels.collect(),
            },
            self.sizes.chart - CHART_PADDING.y(),
            ChartLook::themed(self.sizes.small),
            picked,
            Hands {
                press: Some(StatsMessage::PressBar),
                point: Some(StatsMessage::PointBar),
                pointed,
            },
        );
        Self::boxed_chart(heading, drawn, ctx)
    }

    fn most_played(&self, ctx: &SlotListRowContext) -> Element<'a, StatsMessage> {
        let tabs = self.state.tabs().iter().map(|&tab| {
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
        self.over_note(StatsRow::MostPlayed, Self::ringed(line.boxed(), None, ctx))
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
        // The library lacks it: there is nothing to open.
        let faint = SlotListRowContext {
            opacity: ctx.opacity * MISSING_OPACITY,
            ..*ctx
        };
        let ctx = if entry.id.is_some() { ctx } else { &faint };
        let by = (!entry.by.is_empty()).then(|| NameLink::plain(entry.by.clone()));
        let row = LibraryRow {
            form: RowForm::Closed,
            index: (place + 1).to_string(),
            lead: RowLead::Cover(RowCover::One(self.cover(entry), None)),
            names: RowNames::by(NameLink::plain(entry.name.clone()), by),
            note: None,
        };
        let tail = self.top_tail(entry, ctx);
        (lines.rows.by_place()).row_ending_in(row, &lines.columns, tail, ctx)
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

    fn show_more(&self) -> String {
        if self.state.whole_list {
            format!("Show {}", crate::state::TOP_FIRST)
        } else {
            format!("Show {}", self.state.top().len())
        }
    }

    /// A dim line under the names of the rows over it.
    fn quiet_row(
        &self,
        says: String,
        lines: &ListLines,
        ctx: &SlotListRowContext,
    ) -> Element<'a, StatsMessage> {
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

    /// `button` with the menu of what the row stands for.
    fn with_menu(
        &self,
        row: StatsRow,
        button: Element<'a, StatsMessage>,
        index: usize,
    ) -> Element<'a, StatsMessage> {
        let entries = match row {
            StatsRow::MostPlayed | StatsRow::NewArtists | StatsRow::MostSkipped
                if (self.state.entries_under(row).iter())
                    .any(|entry| entry.ranked.id.is_some()) =>
            {
                day_entries()
            }
            StatsRow::Top(_) | StatsRow::NewArtist(_) | StatsRow::Skipped(_) => {
                match self.state.entry_of(row) {
                    Some(Entry { kind, ranked }) if ranked.id.is_some() => top_entries(kind),
                    Some(_) | None => return button,
                }
            }
            StatsRow::Period
            | StatsRow::Tiles
            | StatsRow::Chart
            | StatsRow::MostPlayed
            | StatsRow::ShowMore
            | StatsRow::Hours
            | StatsRow::NewArtists
            | StatsRow::Record
            | StatsRow::MostSkipped
            | StatsRow::ClearRecord => return button,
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
/// album or artist, which the log doesn't have. An artist has Show Plays in its
/// place: the row counts their plays, and Enter goes to the Artists view.
pub(crate) fn top_entries(tab: TopTab) -> Vec<widgets::context_menu::LibraryContextEntry> {
    use widgets::context_menu::LibraryContextEntry::{GetInfo, Separator, ShowPlays};
    let mut entries = match tab {
        TopTab::Songs => return song_entries_with_folder(),
        TopTab::Artists => {
            let entries = artist_entries().into_iter();
            return entries
                .map(|entry| if entry == GetInfo { ShowPlays } else { entry })
                .collect();
        }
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
