//! The history as a list, and the line over a day's plays, which the slots
//! draw too.

use iced::{
    Alignment, Element, Length, Widget as _,
    widget::{Row, Space, container, mouse_area},
};
use nokkvi_data::{
    backend::songs::SongUIViewData,
    types::{
        history::{Day, HistorySong, ListenText, PlayTrack, clock_text, day_label},
        history_rows::HistoryRow,
    },
    utils::noun::Noun,
};

use super::{
    super::{
        RowCovers,
        library_cells::SongCells,
        library_list::{ChildRows, LibraryListView, ListLines, RowPress},
        library_row::{LibraryRow, Longest, RowForm, RowNames, RowTicks},
        one_line_row::{NameLink, RowCover, RowLead, RowSizes},
        song_cover_key,
    },
    HistoryMessage, HistoryPage, HistoryViewData,
};
use crate::{
    View,
    state::RunSaid,
    theme,
    widgets::{
        self,
        context_menu::{
            LibraryContextEntry, RowMenus, day_entries, listen_entries, song_entries_with_folder,
            wrap_library_row,
        },
        list_layout::ListViewport,
        slot_list::{
            SLOT_LIST_SLOT_PADDING, SlotListConfig, SlotListRowContext, TitleTag,
            slot_list_static_icon_color, slot_list_text,
        },
    },
};

/// Rows enough for the Index column's cell to hold a clock time: "00:00" is
/// as wide as five figures.
const CLOCK_ROWS: usize = 99_999;

/// What a song without its file says after its title.
pub(super) const MISSING_TAG: &str = "File Missing";

/// What the plays in view are drawn from.
#[derive(Clone, Copy)]
pub(super) struct DrawnFrom<'a> {
    pub history: &'a crate::state::HistoryState,
    pub covers: RowCovers<'a>,
    pub menus: RowMenus<'a>,
    pub today: Day,
}

impl<'a> DrawnFrom<'a> {
    pub(super) fn new(data: &HistoryViewData<'a>) -> Self {
        Self {
            history: data.history,
            covers: RowCovers {
                minis: data.album_art,
                placeholders: data.placeholders,
            },
            menus: data.menus,
            today: Day::today(),
        }
    }
}

impl DrawnFrom<'_> {
    /// `song` as a row draws it, counted by the log shown.
    pub(super) fn row_song(&self, song: &HistorySong) -> SongUIViewData {
        let mut row = SongUIViewData::from(song.song.clone());
        row.play_count = Some(self.history.plays_of(&song.song.id));
        row
    }
}

impl HistoryPage {
    pub(super) fn list<'a>(
        &'a self,
        data: &HistoryViewData<'a>,
        viewport: &'a ListViewport,
        config: SlotListConfig,
        ticks: RowTicks,
    ) -> Element<'a, HistoryMessage> {
        let from = DrawnFrom::new(data);
        let list = LibraryListView {
            slot_list: &self.common.slot_list,
            viewport,
            config,
            longest: Longest::of(viewport.layout(), CLOCK_ROWS),
            ticks,
            // A run's own plays, once it is open.
            child: ChildRows::Covered(ticks),
            stable_viewport: data.stable_viewport,
            on_list: HistoryMessage::SlotList,
        };
        list.view_with(
            &data.history.rows[..],
            |_| RowPress::Plays,
            None,
            move |row: &HistoryRow, lines, ctx| match row {
                HistoryRow::Day {
                    day, plays, folded, ..
                } => day_line(*day, *plays, *folded, from, ctx),
                HistoryRow::More => more_line(from, ctx),
                HistoryRow::Run { open, .. } => run_row(row, *open, from, lines, ctx),
                HistoryRow::Play(play) => play_row(*play, RowForm::Closed, from, lines, ctx),
                HistoryRow::InRun(play) => play_row(*play, RowForm::Child, from, lines, ctx),
            },
            move |row, button, ctx| row_with_menu(row, button, ctx.item_index, from),
            HistoryRow::takes_tick,
        )
    }
}

/// `button` with the menu of the row it draws.
pub(super) fn row_with_menu<'a>(
    row: &HistoryRow,
    button: Element<'a, HistoryMessage>,
    index: usize,
    from: DrawnFrom<'a>,
) -> Element<'a, HistoryMessage> {
    let entries = match row {
        HistoryRow::More => return button,
        _ if from.history.words_at(index).is_some() => listen_entries(),
        HistoryRow::Day { .. } | HistoryRow::Run { .. } => day_entries(),
        HistoryRow::Play(_) | HistoryRow::InRun(_) => song_entries_with_folder(),
    };
    wrap_library_row(
        View::History,
        index,
        button,
        entries,
        from.menus,
        // The row's number can be another play's before the pick is heard.
        |_, entry| HistoryMessage::MenuPick(entry),
        HistoryMessage::SetOpenMenu,
    )
}

/// The arrow that folds the plays of a day or a run, and unfolds them.
fn chevron<'a>(
    open: bool,
    beside: f32,
    ink: iced::Color,
    ctx: &SlotListRowContext,
) -> Element<'a, HistoryMessage> {
    let size = ctx.metrics.title_size.round();
    let arrow = crate::embedded_svg::svg_widget(if open {
        "assets/icons/chevron-down.svg"
    } else {
        "assets/icons/chevron-right.svg"
    })
    .width(Length::Fixed(size))
    .height(Length::Fixed(size))
    .style(move |_theme, _status| iced::widget::svg::Style { color: Some(ink) });
    mouse_area(
        container(arrow)
            .padding(iced::Padding {
                left: beside,
                right: beside,
                ..iced::Padding::ZERO
            })
            .height(Length::Fill)
            .align_y(Alignment::Center),
    )
    .on_press(HistoryMessage::ToggleSection(ctx.item_index))
    .interaction(iced::mouse::Interaction::Pointer)
    .boxed()
}

/// The width of a whole [`run_tail`].
pub(super) fn run_tail_width(
    said: &RunSaid<'_>,
    sizes: &RowSizes,
    ctx: &SlotListRowContext,
) -> f32 {
    let glyph = (ctx.metrics.metadata_size * 1.2).round();
    let arrow = ctx.metrics.title_size.round() + 12.0;
    let words = sizes.figures(&said.count) + 8.0 + sizes.figures("until 00:00");
    glyph + words + arrow + 3.0 * 5.0
}

/// What a run says in the place of the columns: how many plays it is, when the
/// last one began (`until`, given up first), and the arrow that opens it.
pub(super) fn run_tail<'a>(
    said: &RunSaid<'_>,
    open: bool,
    until: bool,
    ctx: &SlotListRowContext,
) -> Element<'a, HistoryMessage> {
    let style = ctx.slot_style(false, false, 0);
    let letters = ctx.metrics.metadata_size;
    let accent = slot_list_static_icon_color(style, theme::accent_bright(), 1.0);
    let dim = slot_list_static_icon_color(style, theme::fg4(), 1.0);
    let glyph = (letters * 1.2).round();
    let disc = crate::embedded_svg::svg_widget("assets/icons/disc-3.svg")
        .width(Length::Fixed(glyph))
        .height(Length::Fixed(glyph))
        .style(move |_theme, _status| iced::widget::svg::Style {
            color: Some(accent),
        });
    let until = until.then(|| {
        let text = format!("until {}", clock_text(said.until));
        container(slot_list_text(text, letters, dim))
            .padding(iced::Padding {
                left: 8.0,
                ..iced::Padding::ZERO
            })
            .boxed()
    });
    Row::<Element<'a, HistoryMessage>>::new()
        .push(disc.boxed())
        .push(slot_list_text(said.count.clone(), letters, accent).boxed())
        .extend(until)
        .push(chevron(open, 6.0, dim, ctx))
        .spacing(5.0)
        .align_y(Alignment::Center)
        .height(Length::Fill)
        .boxed()
}

/// A run of an album: when it began, the album, and [`run_tail`].
fn run_row<'a>(
    row: &HistoryRow,
    open: bool,
    from: DrawnFrom<'a>,
    lines: &ListLines,
    ctx: &SlotListRowContext,
) -> Element<'a, HistoryMessage> {
    let Some(said) = from.history.run_said(row) else {
        return Space::new().boxed();
    };
    let song = SongUIViewData::from(said.song.clone());
    let artist = (lines.ticks.artist).then(|| {
        NameLink::to(
            said.artist.to_owned(),
            (said.artist_id.map(str::to_owned)).map(HistoryMessage::NavigateAndExpandArtist),
        )
    });
    let album = NameLink::to(
        song.album.clone(),
        (song.album_id.clone()).map(HistoryMessage::NavigateAndExpandAlbum),
    );
    let row = LibraryRow {
        form: RowForm::Closed,
        index: clock_text(said.from),
        lead: RowLead::Cover(RowCover::One(
            song_cover_key(&song).and_then(|key| from.covers.get(key)),
            None,
        )),
        names: RowNames::by(album, artist),
        note: None,
    };
    let tail = run_tail(&said, open, lines.columns.whole, ctx);
    (lines.rows.on_the_clock()).row_ending_in(row, &lines.columns, tail, ctx)
}

/// The line under the plays read so far while there are older ones.
pub(super) fn more_line<'a>(
    from: DrawnFrom<'_>,
    ctx: &SlotListRowContext,
) -> Element<'a, HistoryMessage> {
    let listens = &from.history.listens;
    let failed = listens.trouble.is_some() && listens.reading.is_none();
    let says = if failed {
        "Couldn't load more. Refresh to try again."
    } else {
        "Loading..."
    };
    let style = ctx.slot_style(false, false, 0);
    let dim = slot_list_static_icon_color(style, theme::fg4(), 1.0);
    let line = slot_list_text(says.to_owned(), ctx.metrics.metadata_size, dim);
    container(line)
        .style(move |_theme| container::Style {
            background: None,
            ..style.to_container_style()
        })
        .center_x(Length::Fill)
        .center_y(Length::Fill)
        .clip(true)
        .boxed()
}

/// The line over a day's plays: a row like them, with a cursor, a menu and an
/// Enter that folds it. A click on the chevron folds it at once.
pub(super) fn day_line<'a>(
    day: Day,
    plays: usize,
    folded: bool,
    from: DrawnFrom<'_>,
    ctx: &SlotListRowContext,
) -> Element<'a, HistoryMessage> {
    let style = ctx.slot_style(false, false, 0);
    let dim = slot_list_static_icon_color(style, theme::fg4(), 1.0);
    let letters = ctx.metrics.title_size;
    let fold = chevron(!folded, SLOT_LIST_SLOT_PADDING, dim, ctx);

    let (title, date) = day_label(day, from.today);
    // Where a page of listens ends in the day, its plays are not all here yet.
    let count =
        (from.history.has_whole_day(day)).then(|| widgets::count_with_commas(plays, Noun::PLAY));
    let note = (Some(date).filter(|date| !date.is_empty()).into_iter())
        .chain(count)
        .collect::<Vec<_>>()
        .join(" · ");
    let title = slot_list_text(title, letters, style.text_color)
        .font(theme::weighted_ui_font(iced::font::Weight::Bold));
    let line = Row::<Element<'a, HistoryMessage>>::new()
        .push(fold)
        .push(title.boxed())
        .push(Space::new().width(Length::Fixed(10.0)).boxed())
        .push(slot_list_text(note, ctx.metrics.metadata_size, dim).boxed())
        .align_y(Alignment::Center)
        .height(Length::Fill);
    container(line)
        .style(move |_theme| container::Style {
            // On the page, where the plays stand on cards of their own.
            background: None,
            ..style.to_container_style()
        })
        .width(Length::Fill)
        .clip(true)
        .boxed()
}

fn play_row<'a>(
    play: usize,
    form: RowForm,
    from: DrawnFrom<'a>,
    lines: &ListLines,
    ctx: &SlotListRowContext,
) -> Element<'a, HistoryMessage> {
    let Some(played) = from.history.plays.get(play) else {
        return Space::new().boxed();
    };
    let time = clock_text(played.at);
    let item = ctx.item_index;
    let (song, missing) = match &played.track {
        PlayTrack::Unmatched(text) => return listen_row(text, time, lines, ctx),
        PlayTrack::Library(_) => match from.history.song_of(play) {
            Some(song) => (from.row_song(song), song.file_missing),
            None => return Space::new().boxed(),
        },
    };
    let genre = song.genre.clone().filter(|genre| !genre.is_empty());
    let cells = SongCells {
        song: &song,
        sort: None,
        album: (song.album_id.clone()).map(HistoryMessage::NavigateAndExpandAlbum),
        genre: genre.map(HistoryMessage::NavigateAndExpandGenre),
        rate: move |star| HistoryMessage::ClickSetRating(item, star),
        love: HistoryMessage::ClickToggleStar(item),
    };
    let artist = (lines.ticks.artist).then(|| {
        NameLink::to(
            song.artist.clone(),
            (song.artist_id.clone()).map(HistoryMessage::NavigateAndExpandArtist),
        )
    });
    let info = HistoryMessage::ContextMenuAction(item, LibraryContextEntry::GetInfo);
    let mut names = RowNames::by(NameLink::to(song.title.clone(), Some(info)), artist);
    names.tags.extend(missing.then(missing_tag));
    let row = LibraryRow {
        form,
        index: time,
        lead: RowLead::Cover(RowCover::One(
            song_cover_key(&song).and_then(|key| from.covers.get(key)),
            None,
        )),
        names,
        note: None,
    };
    let columns = if form == RowForm::Child {
        &lines.child_columns
    } else {
        &lines.columns
    };
    (lines.rows.on_the_clock()).row(row, columns, |cell| cells.say(cell), ctx)
}

pub(super) fn missing_tag() -> TitleTag {
    TitleTag {
        text: MISSING_TAG.to_owned(),
        accent: false,
    }
}

/// A listen the library has no song for: its own words, and nothing to press.
fn listen_row<'a>(
    text: &ListenText,
    time: String,
    lines: &ListLines,
    ctx: &SlotListRowContext,
) -> Element<'a, HistoryMessage> {
    let artist = (lines.ticks.artist).then(|| NameLink::to(text.artist.clone(), None));
    let row = LibraryRow {
        form: RowForm::Closed,
        index: time,
        lead: RowLead::Cover(RowCover::One(None, None)),
        names: RowNames::by(NameLink::to(text.title.clone(), None), artist),
        note: None,
    };
    (lines.rows.on_the_clock()).row(row, &lines.columns, |_| None, ctx)
}
