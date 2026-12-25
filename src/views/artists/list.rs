//! Artists as a list: an artist's row, closed and open, its albums' under it
//! and the lines between them that name a release type.

use iced::{
    Alignment, Element, Length, Widget as _,
    widget::{Row, Space, container, mouse_area},
};
use nokkvi_data::{
    backend::{albums::AlbumUIViewData, artists::ArtistUIViewData},
    types::{discography::DiscographyGroup, filter::LibraryFilter},
    utils::noun::Noun,
};

use super::{
    super::{
        RowCovers,
        expansion::SlotListEntry,
        library_cells::{AlbumCells, BesideAlbum, ListChildAlbum, list_child_album_row},
        library_list::{ChildRows, LibraryListView, ListLines},
        library_row::{LibraryCell, LibraryRow, Longest, RowForm, RowNames, RowTicks},
        one_line_row::{LineCell, NameLink, RowCover, RowLead},
        song_list_pane::SONG_ROW_COLUMN_SPACING,
    },
    ArtistsMessage, ArtistsPage, ArtistsViewData, DiscographyRow, SectionHeader, discography,
};
use crate::{
    View, theme,
    widgets::{
        context_menu::{LibraryContextEntry, RowHolds, with_unfold, wrap_library_row},
        list_layout::ListViewport,
        slot_list::{
            SLOT_LIST_SLOT_PADDING, SlotListConfig, SlotListRowContext,
            slot_list_static_icon_color, slot_list_text,
        },
    },
};

impl ArtistsPage {
    /// The menu of an artist's row in the list: the slots', and what shows or
    /// hides its albums.
    pub(crate) fn list_menu(open: bool) -> Vec<LibraryContextEntry> {
        with_unfold(&Self::parent_menu(), RowHolds::Albums, open)
    }

    /// The view's rows as a list with the columns `ticks`.
    pub(super) fn list<'a>(
        &'a self,
        data: &ArtistsViewData<'a>,
        viewport: &'a ListViewport,
        config: SlotListConfig,
        ticks: RowTicks,
    ) -> Element<'a, ArtistsMessage> {
        let artists = data.artists;
        let covers = |minis| RowCovers {
            minis,
            placeholders: data.placeholders,
        };
        let (pictures, covers) = (covers(data.artist_art), covers(data.album_art));
        let open_menu = data.open_menu;
        let layout = viewport.layout();
        let list = LibraryListView {
            slot_list: &self.common.slot_list,
            viewport,
            config,
            longest: Longest::of(layout, artists.len() + layout.missing()),
            ticks,
            child: ChildRows::Covered(data.album_columns),
            stable_viewport: data.stable_viewport,
            on_list: ArtistsMessage::SlotList,
        };
        list.view(
            self.expansion.build_flattened_list(artists, |a| &a.id),
            move |entry, lines, ctx| match entry {
                SlotListEntry::Parent(artist) => {
                    let number = layout.own_row(ctx.item_index) + 1;
                    self.list_artist_row(artist, number, pictures, lines, ctx)
                }
                SlotListEntry::Child(DiscographyRow::Section(header), _) => {
                    section_line(header, lines, ctx)
                }
                SlotListEntry::Child(DiscographyRow::Album(album), _) => {
                    let child =
                        self.expansion
                            .count_children_before(ctx.item_index, artists, |a| &a.id);
                    self.list_album_row(album, child, covers, lines, ctx)
                }
            },
            move |entry, button, ctx| {
                let menu = match entry {
                    SlotListEntry::Parent(artist) => {
                        Self::list_menu(self.expansion.is_expanded_parent(&artist.id))
                    }
                    SlotListEntry::Child(DiscographyRow::Section(_), _) => Self::section_menu(),
                    SlotListEntry::Child(DiscographyRow::Album(_), _) => Self::child_menu(),
                };
                wrap_library_row(
                    View::Artists,
                    ctx.item_index,
                    button,
                    menu,
                    open_menu,
                    ArtistsMessage::ContextMenuAction,
                    ArtistsMessage::SetOpenMenu,
                )
            },
        )
    }

    /// An artist's row, the `number`th of the view. Open, its counts are its
    /// second line, and a click on them closes it.
    fn list_artist_row<'a>(
        &self,
        artist: &ArtistUIViewData,
        number: usize,
        pictures: RowCovers<'a>,
        lines: &ListLines,
        ctx: &SlotListRowContext,
    ) -> Element<'a, ArtistsMessage> {
        let item = ctx.item_index;
        let open = self.expansion.is_expanded_parent(&artist.id);
        let albums = Noun::ALBUM.count(artist.album_count);
        let songs = Noun::SONG.count(artist.song_count);
        let unfold = ArtistsMessage::FocusAndExpand(item);
        let counts =
            open.then(|| NameLink::to(format!("{albums} · {songs}"), Some(unfold.clone())));
        let row = LibraryRow {
            form: if open { RowForm::Open } else { RowForm::Closed },
            index: number.to_string(),
            lead: RowLead::Cover(RowCover::One(
                pictures.get(&artist.id),
                artist.image.loading_fill(),
            )),
            names: RowNames::new(
                NameLink::to(
                    artist.name.clone(),
                    Some(ArtistsMessage::ContextMenuAction(
                        item,
                        LibraryContextEntry::GetInfo,
                    )),
                ),
                counts,
            ),
            note: None,
        };
        let cell = |cell| {
            Some(match cell {
                LibraryCell::AlbumCount if !open => {
                    LineCell::Count(NameLink::to(albums.clone(), Some(unfold.clone())))
                }
                LibraryCell::SongCount if !open => LineCell::Count(NameLink::to(
                    songs.clone(),
                    Some(ArtistsMessage::NavigateAndFilter(
                        View::Songs,
                        LibraryFilter::ArtistId {
                            id: artist.id.clone(),
                            name: artist.name.clone(),
                        },
                    )),
                )),
                LibraryCell::Plays => {
                    LineCell::Figures(Noun::PLAY.count(artist.play_count.unwrap_or(0)))
                }
                LibraryCell::Stars => LineCell::Stars {
                    rating: artist.rating.unwrap_or(0).min(5) as usize,
                    rate: Box::new(move |star| ArtistsMessage::ClickSetRating(item, star)),
                },
                LibraryCell::Heart => LineCell::Heart {
                    loved: artist.is_starred,
                    toggle: ArtistsMessage::ClickToggleStar(item),
                },
                // The counts of an open row stand under its name, and no
                // artist has the rest.
                LibraryCell::AlbumCount
                | LibraryCell::SongCount
                | LibraryCell::Year
                | LibraryCell::Album
                | LibraryCell::Genre
                | LibraryCell::Updated
                | LibraryCell::Sorted
                | LibraryCell::Time => return None,
            })
        };
        (lines.rows).row(row, &lines.columns, cell, ctx)
    }

    /// An album under its open artist, the `child`th row there.
    fn list_album_row<'a>(
        &self,
        album: &AlbumUIViewData,
        child: usize,
        covers: RowCovers<'a>,
        lines: &ListLines,
        ctx: &SlotListRowContext,
    ) -> Element<'a, ArtistsMessage> {
        let item = ctx.item_index;
        let section = discography::section_of(&self.expansion.children, child);
        // Its place among the artist's albums, the lines between them not
        // counted.
        let number = discography::album_ordinal(&self.expansion.children, child);
        let page = ArtistsMessage::NavigateAndExpandAlbum(album.id.clone());
        let child = ListChildAlbum {
            index: number.to_string(),
            cover: covers.get(&album.id),
            // Appears On lists other artists' albums, so each names its own.
            beside: if section == Some(DiscographyGroup::AppearsOn) {
                let artist = ArtistsMessage::NavigateAndExpandArtist(album.artist_id.clone());
                BesideAlbum::Artist(Some(artist))
            } else {
                BesideAlbum::Year
            },
            on_name_click: Some(page.clone()),
            tags: section.map_or_else(Vec::new, |section| discography::title_tags(album, section)),
            cells: AlbumCells {
                album,
                sort: None,
                songs: Some(page),
                genre: None,
                rate: move |star| ArtistsMessage::ClickSetRating(item, star),
                love: ArtistsMessage::ClickToggleStar(item),
            },
        };
        list_child_album_row(
            &lines.rows,
            &lines.child_columns,
            lines.child.ticks(),
            child,
            ctx,
        )
    }
}

/// The line that opens a release type's albums: the Queue's disc line, but a
/// row like the ones it leads, with its cursor, menu and Enter. The chevron
/// before its name folds them, over the whole room up to the name, which
/// starts where their covers do.
fn section_line<'a>(
    header: &SectionHeader,
    lines: &ListLines,
    ctx: &SlotListRowContext,
) -> Element<'a, ArtistsMessage> {
    let style = ctx.slot_style(false, false, 1);
    let ink = slot_list_static_icon_color(style, theme::fg4(), 1.0);
    // The theme's border all but vanishes on a row's ground.
    let line = slot_list_static_icon_color(style, theme::fg4(), 0.35);
    // It is as tall as the rows it leads, so its letters are their small ones.
    let small = ctx.metrics.metadata_size;
    let text = |text: String| slot_list_text(text, small, ink);
    let arrow = (small * 1.25).round();
    let chevron = crate::embedded_svg::svg_widget(if header.is_collapsed() {
        "assets/icons/chevron-right.svg"
    } else {
        "assets/icons/chevron-down.svg"
    })
    .width(Length::Fixed(arrow))
    .height(Length::Fixed(arrow))
    .style(move |_theme, _status| iced::widget::svg::Style { color: Some(ink) });
    let columns = &lines.child_columns;
    let index = columns
        .index
        .map_or(0.0, |width| width + SONG_ROW_COLUMN_SPACING);
    let before = (index + columns.indent).max(arrow + SONG_ROW_COLUMN_SPACING);
    let fold = container(chevron)
        .width(Length::Fixed(SLOT_LIST_SLOT_PADDING + before))
        .height(Length::Fill)
        .padding(iced::Padding {
            right: SONG_ROW_COLUMN_SPACING,
            ..iced::Padding::ZERO
        })
        .align_x(Alignment::End)
        .align_y(Alignment::Center);
    let fold = mouse_area(fold)
        .on_press(ArtistsMessage::ToggleSection(ctx.item_index))
        .interaction(iced::mouse::Interaction::Pointer);
    let rule = container(Space::new())
        .width(Length::Fill)
        .height(Length::Fixed(1.0))
        .style(move |_| container::Style {
            background: Some(line.into()),
            ..Default::default()
        });
    let mut note = header.group.count_label(header.count);
    if let Some(years) = header.years_label() {
        note = format!("{note} · {years}");
    }
    let named = Row::<Element<'a, ArtistsMessage>>::new()
        .push(text(header.group.label().to_string()).boxed())
        .push(rule.boxed())
        .push(text(note).boxed())
        .spacing(8.0)
        .align_y(Alignment::Center)
        .width(Length::Fill)
        .padding(iced::Padding {
            // Where the hearts end.
            right: SLOT_LIST_SLOT_PADDING,
            ..iced::Padding::ZERO
        });
    container(
        Row::<Element<'a, ArtistsMessage>>::new()
            .push(fold.boxed())
            .push(named.boxed())
            .align_y(Alignment::Center)
            .height(Length::Fill),
    )
    .style(move |_theme| style.to_container_style())
    .width(Length::Fill)
    .boxed()
}
