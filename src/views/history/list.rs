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
        one_line_row::{NameLink, RowCover, RowLead},
        song_cover_key,
    },
    HistoryMessage, HistoryPage, HistoryViewData,
};
use crate::{
    View, theme,
    widgets::{
        self,
        context_menu::{
            LibraryContextEntry, RowMenus, day_entries, song_entries_with_folder, wrap_library_row,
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
            // No row of this view opens.
            child: ChildRows::Covered(ticks),
            stable_viewport: data.stable_viewport,
            on_list: HistoryMessage::SlotList,
        };
        list.view_with(
            &data.history.rows[..],
            RowPress::Plays,
            None,
            move |row: &HistoryRow, lines, ctx| match row {
                HistoryRow::Day {
                    day, plays, folded, ..
                } => day_line(*day, *plays, *folded, from.today, ctx),
                HistoryRow::Play(play) => play_row(*play, from, lines, ctx),
            },
            move |row, button, ctx| row_with_menu(row, button, ctx.item_index, from.menus),
            HistoryRow::takes_tick,
        )
    }
}

/// `button` with the menu of the row it draws.
pub(super) fn row_with_menu<'a>(
    row: &HistoryRow,
    button: Element<'a, HistoryMessage>,
    index: usize,
    menus: RowMenus<'a>,
) -> Element<'a, HistoryMessage> {
    let entries = match row {
        HistoryRow::Day { .. } => day_entries(),
        HistoryRow::Play(_) => song_entries_with_folder(),
    };
    wrap_library_row(
        View::History,
        index,
        button,
        entries,
        menus,
        HistoryMessage::ContextMenuAction,
        HistoryMessage::SetOpenMenu,
    )
}

/// The line over a day's plays: a row like them, with a cursor, a menu and an
/// Enter that folds it. A click on the chevron folds it at once.
pub(super) fn day_line<'a>(
    day: Day,
    plays: usize,
    folded: bool,
    today: Day,
    ctx: &SlotListRowContext,
) -> Element<'a, HistoryMessage> {
    let style = ctx.slot_style(false, false, 0);
    let dim = slot_list_static_icon_color(style, theme::fg4(), 1.0);
    let letters = ctx.metrics.title_size;
    let arrow = letters.round();
    let chevron = crate::embedded_svg::svg_widget(if folded {
        "assets/icons/chevron-right.svg"
    } else {
        "assets/icons/chevron-down.svg"
    })
    .width(Length::Fixed(arrow))
    .height(Length::Fixed(arrow))
    .style(move |_theme, _status| iced::widget::svg::Style { color: Some(dim) });
    let fold = mouse_area(
        container(chevron)
            .padding(iced::Padding {
                left: SLOT_LIST_SLOT_PADDING,
                right: SLOT_LIST_SLOT_PADDING,
                ..iced::Padding::ZERO
            })
            .height(Length::Fill)
            .align_y(Alignment::Center),
    )
    .on_press(HistoryMessage::ToggleSection(ctx.item_index))
    .interaction(iced::mouse::Interaction::Pointer);

    let (title, date) = day_label(day, today);
    let mut note = widgets::count_with_commas(plays, Noun::PLAY);
    if !date.is_empty() {
        note = format!("{date} · {note}");
    }
    let title = slot_list_text(title, letters, style.text_color)
        .font(theme::weighted_ui_font(iced::font::Weight::Bold));
    let line = Row::<Element<'a, HistoryMessage>>::new()
        .push(fold.boxed())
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
        form: RowForm::Closed,
        index: time,
        lead: RowLead::Cover(RowCover::One(
            song_cover_key(&song).and_then(|key| from.covers.get(key)),
            None,
        )),
        names,
        note: None,
    };
    (lines.rows.on_the_clock()).row(row, &lines.columns, |cell| cells.say(cell), ctx)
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
