//! The pane layout's rendering: the `pane_grid` of panels, and the layout
//! editor's chrome (the banner above the panes, each pane's title bar, the
//! picker an empty pane draws). State and handlers: `update/layout.rs`.

use iced::{
    Alignment, Element, Length, Widget as _,
    widget::{
        Space, column, container, mouse_area,
        pane_grid::{self, PaneGrid},
        row, scrollable, stack, svg, text, tooltip,
    },
};
use nokkvi_data::types::pane_layout::{LAYOUT_PRESETS, PaneView, PanelKind, SplitAxis};

use crate::{
    Nokkvi, View,
    app_message::{LayoutMessage, Message},
    embedded_svg,
    state::{EDIT_BANNER_HEIGHT, PANE_MIN_SIZE, PANE_SPACING, PANE_TITLE_HEIGHT, view_of},
    theme,
    update::layout::PlayingSurface,
    widgets::{
        base_slot_list_layout::{ArtworkBleed, artwork_outer_bg, cover_backdrop},
        hover_overlay::HoverOverlay,
        press_first::PressFirst,
    },
};

/// Side of a title-bar icon button.
const BAR_BUTTON_SIZE: f32 = 24.0;
/// Side of the glyph inside it.
const BAR_ICON_SIZE: f32 = 14.0;
/// Width of the ring around the pane the keyboard steers.
const FOCUS_RING_WIDTH: f32 = 2.0;

/// The icon a panel's title and picker row carry.
const fn panel_icon(kind: PanelKind) -> &'static str {
    match kind {
        PanelKind::Main => "assets/icons/panels-top-left.svg",
        PanelKind::View(PaneView::Queue) => "assets/icons/list-music.svg",
        PanelKind::View(PaneView::Albums) => "assets/icons/library-big.svg",
        PanelKind::View(PaneView::Artists) => "assets/icons/mic.svg",
        PanelKind::View(PaneView::Songs) => "assets/icons/music.svg",
        PanelKind::View(PaneView::Genres) => "assets/icons/tags.svg",
        PanelKind::View(PaneView::Playlists) => "assets/icons/list-video.svg",
        PanelKind::View(PaneView::Radios) => "assets/icons/radio-tower.svg",
        PanelKind::View(PaneView::Harbour) => "assets/icons/anchor.svg",
        PanelKind::NowPlaying => "assets/icons/circle-play.svg",
        PanelKind::Cover => "assets/icons/disc-3.svg",
        PanelKind::Visualizer => "assets/icons/audio-lines.svg",
        PanelKind::Lyrics => "assets/icons/captions.svg",
        PanelKind::Empty => "assets/icons/plus.svg",
    }
}

/// The panels a picker offers, in its order: every view, then Now Playing
/// and its three layers as panels of their own.
fn picker_kinds() -> impl Iterator<Item = PanelKind> {
    PaneView::ALL.into_iter().map(PanelKind::View).chain([
        PanelKind::NowPlaying,
        PanelKind::Cover,
        PanelKind::Visualizer,
        PanelKind::Lyrics,
    ])
}

fn tinted_icon<'a>(path: &'static str, size: f32, color: iced::Color) -> svg::Svg<'a> {
    embedded_svg::svg_widget(path)
        .width(Length::Fixed(size))
        .height(Length::Fixed(size))
        .style(move |_theme, _status| svg::Style { color: Some(color) })
}

fn hint<'a>(content: Element<'a, Message>, label: &'static str) -> Element<'a, Message> {
    tooltip(
        content,
        container(text(label).size(11.0).font(theme::ui_font())).padding(4),
        tooltip::Position::Bottom,
    )
    .gap(4)
    .style(theme::container_tooltip)
    .boxed()
}

/// A title-bar icon button. `quarter_turn` draws the glyph rotated 90°
/// clockwise (the split-right icon doubles as split-down).
fn bar_button<'a>(
    icon: &'static str,
    quarter_turn: bool,
    label: &'static str,
    on_press: Message,
) -> Element<'a, Message> {
    let mut glyph = tinted_icon(icon, BAR_ICON_SIZE, theme::fg2());
    if quarter_turn {
        glyph = glyph.rotation(iced::Radians(std::f32::consts::FRAC_PI_2));
    }
    let button = mouse_area(
        HoverOverlay::new(
            container(glyph)
                .width(Length::Fixed(BAR_BUTTON_SIZE))
                .height(Length::Fixed(BAR_BUTTON_SIZE))
                .center(Length::Fixed(BAR_BUTTON_SIZE)),
        )
        .border_radius(theme::ui_radius_sm()),
    )
    .on_press(on_press)
    .interaction(iced::mouse::Interaction::Pointer)
    .boxed();
    hint(button, label)
}

/// A text chip: the banner's presets and Done, the picker's rows.
fn chip<'a>(
    icon: Option<&'static str>,
    label: &'static str,
    active: bool,
    fill_width: bool,
    on_press: Message,
) -> Element<'a, Message> {
    let (ink, fill, edge) = if active {
        (
            theme::on_accent_fill(),
            theme::accent_fill(),
            theme::accent_fill(),
        )
    } else {
        (theme::fg1(), theme::bg1(), theme::border())
    };
    let label = text(label)
        .size(12.0)
        .font(theme::weighted_ui_font(iced::font::Weight::Medium))
        .color(ink);
    let content: Element<'a, Message> = match icon {
        Some(path) => row![tinted_icon(path, 14.0, ink), label]
            .spacing(8)
            .align_y(Alignment::Center)
            .boxed(),
        None => label.boxed(),
    };
    let width = if fill_width {
        Length::Fill
    } else {
        Length::Shrink
    };
    mouse_area(
        HoverOverlay::new(
            container(content)
                .width(width)
                .padding([5, 11])
                .style(move |_theme| container::Style {
                    background: Some(fill.into()),
                    border: iced::Border {
                        color: edge,
                        width: 1.0,
                        radius: theme::ui_radius_sm(),
                    },
                    ..Default::default()
                }),
        )
        .border_radius(theme::ui_radius_sm())
        .on_accent_surface(active),
    )
    .on_press(on_press)
    .interaction(iced::mouse::Interaction::Pointer)
    .boxed()
}

impl Nokkvi {
    /// The content area as a grid of panes (`layout_active`).
    ///
    /// One shape whether the editor is open or not: a banner slot (empty
    /// while closed) over the grid, and a title bar on every pane (zero-high
    /// while closed), so opening the editor rebuilds no pane's widgets.
    pub(crate) fn layout_content(&self) -> Element<'_, Message> {
        let editing = self.layout.editing;
        let focused = self.focused_pane();
        // The ring says which pane has the keyboard; with one view on screen
        // there is nothing to tell apart.
        let several_views = self
            .layout
            .grid
            .iter()
            .filter(|(_, kind)| matches!(kind, PanelKind::Main | PanelKind::View(_)))
            .count()
            > 1;
        // What an empty pane may become, worked out once for every picker.
        let layout = self.layout.layout();
        let placeable: Vec<PanelKind> = picker_kinds()
            .filter(|kind| layout.can_place(*kind, PanelKind::Empty).is_ok())
            .collect();

        let mut grid = PaneGrid::new(&self.layout.grid, |pane, kind, _maximized| {
            let ringed = several_views && focused == Some(pane);
            // The press that lands in a pane focuses it first, so the row or
            // button under it is handled with the keyboard already there.
            let body = PressFirst::new(
                stack![
                    self.panel_content(pane, *kind, &placeable),
                    focus_ring(ringed)
                ],
                Message::Layout(LayoutMessage::PaneClicked(pane)),
            )
            .boxed();
            pane_grid::Content::new(body).title_bar(self.pane_title_bar(pane, *kind))
        })
        .width(Length::Fill)
        .height(Length::Fill)
        .spacing(PANE_SPACING)
        .min_size(PANE_MIN_SIZE)
        // No leeway: the gap between two panes is the whole grab strip, so a
        // press on a pane's own edge (its scrollbar) never starts a resize.
        .on_resize(0.0, |event| Message::Layout(LayoutMessage::Resized(event)))
        .style(|_theme| pane_grid::Style {
            hovered_region: pane_grid::Highlight {
                background: iced::Color {
                    a: 0.25,
                    ..theme::accent()
                }
                .into(),
                border: iced::Border {
                    color: theme::accent_bright(),
                    width: 2.0,
                    radius: theme::ui_border_radius(),
                },
            },
            hovered_split: pane_grid::Line {
                color: theme::accent(),
                width: PANE_SPACING,
            },
            picked_split: pane_grid::Line {
                color: theme::accent_bright(),
                width: PANE_SPACING,
            },
        });
        if editing {
            grid = grid.on_drag(|event| Message::Layout(LayoutMessage::Dragged(event)));
        }

        let banner: Element<'_, Message> = if editing {
            layout_edit_banner(&layout.to_spec())
        } else {
            Space::new().width(Length::Fill).height(0.0).boxed()
        };
        // The gaps between the panes show this background.
        let grid = container(grid)
            .width(Length::Fill)
            .height(Length::Fill)
            .style(|_theme| container::Style {
                background: Some(theme::bg0_hard().into()),
                ..Default::default()
            });
        column![banner, grid]
            .width(Length::Fill)
            .height(Length::Fill)
            .boxed()
    }

    /// What one pane shows.
    fn panel_content(
        &self,
        pane: pane_grid::Pane,
        kind: PanelKind,
        placeable: &[PanelKind],
    ) -> Element<'_, Message> {
        if self.layout.dragging == Some(pane) {
            return carried_pane_slab();
        }
        match kind {
            PanelKind::Main => self.view_panel(self.layout.main_view),
            PanelKind::View(pane_view) => self.view_panel(view_of(pane_view)),
            PanelKind::NowPlaying
            | PanelKind::Cover
            | PanelKind::Visualizer
            | PanelKind::Lyrics => match PlayingSurface::of_panel(kind) {
                Some(surface) => self.playing_pane(surface),
                // Unreachable: the four panels above each have a surface.
                None => empty_pane_picker(pane, placeable),
            },
            PanelKind::Empty => empty_pane_picker(pane, placeable),
        }
    }

    /// A panel showing the playing song ([`Nokkvi::playing_panel`]), centred
    /// on its field as Theater Mode centres it: a cover is a square and its
    /// pane rarely is. A Visualizer or Lyrics pane with nothing to draw says
    /// why (`playing_panel_hint`).
    fn playing_pane(&self, surface: PlayingSurface) -> Element<'_, Message> {
        let field = if Self::playing_cover_hidden(surface) {
            cover_backdrop()
        } else {
            artwork_outer_bg()
        };
        let panel = container(self.playing_panel(surface))
            .center(Length::Fill)
            .style(move |_theme| container::Style {
                background: Some(field.into()),
                ..Default::default()
            });
        // Always two layers, so a hint coming or going rebuilds nothing.
        let hint: Element<'_, Message> = match self.playing_panel_hint(surface) {
            Some(message) => container(
                text(message)
                    .size(12.0)
                    .font(theme::ui_font())
                    .color(theme::fg3()),
            )
            .center(Length::Fill)
            .boxed(),
            None => Space::new()
                .width(Length::Fill)
                .height(Length::Fill)
                .boxed(),
        };
        stack![panel, hint].boxed()
    }

    /// A view's page inside a pane. The queue brings the browsing panel with
    /// it when that is open.
    fn view_panel(&self, view: View) -> Element<'_, Message> {
        if view == View::Queue && self.split_view_active() {
            self.split_view_content()
        } else {
            self.page_content(view, ArtworkBleed::NONE)
        }
    }

    /// A pane's title bar: the panel's name, and the editor's controls. The
    /// bar's empty stretch between the two is the handle a pane is dragged
    /// by. Zero-high while the editor is closed.
    fn pane_title_bar(
        &self,
        pane: pane_grid::Pane,
        kind: PanelKind,
    ) -> pane_grid::TitleBar<'_, Message, Element<'_, Message>> {
        if !self.layout.editing {
            return pane_grid::TitleBar::new(Space::new().width(0.0).height(0.0).boxed());
        }
        let label: &str = match kind {
            PanelKind::Main => "Main View",
            PanelKind::View(_)
            | PanelKind::NowPlaying
            | PanelKind::Cover
            | PanelKind::Visualizer
            | PanelKind::Lyrics
            | PanelKind::Empty => kind.label(),
        };
        let title = container(
            row![
                tinted_icon(panel_icon(kind), 14.0, theme::fg2()),
                text(label)
                    .size(12.0)
                    .font(theme::weighted_ui_font(iced::font::Weight::Medium))
                    .color(theme::fg1()),
            ]
            .spacing(8)
            .align_y(Alignment::Center),
        )
        .height(Length::Fixed(PANE_TITLE_HEIGHT))
        .padding([0, 10])
        .align_y(Alignment::Center)
        .boxed();

        let mut controls = row![
            bar_button(
                "assets/icons/panel-right-open.svg",
                false,
                "Split right",
                Message::Layout(LayoutMessage::Split(pane, SplitAxis::Row)),
            ),
            bar_button(
                "assets/icons/panel-right-open.svg",
                true,
                "Split down",
                Message::Layout(LayoutMessage::Split(pane, SplitAxis::Column)),
            ),
        ]
        .spacing(2)
        .align_y(Alignment::Center);
        match kind {
            // The main view stays: it can be split and moved, nothing else.
            PanelKind::Main => {}
            PanelKind::View(_)
            | PanelKind::NowPlaying
            | PanelKind::Cover
            | PanelKind::Visualizer
            | PanelKind::Lyrics => {
                controls = controls
                    .push(bar_button(
                        "assets/icons/rotate-ccw.svg",
                        false,
                        "Choose another panel",
                        Message::Layout(LayoutMessage::SetPanel(pane, PanelKind::Empty)),
                    ))
                    .push(bar_button(
                        "assets/icons/x.svg",
                        false,
                        "Close pane",
                        Message::Layout(LayoutMessage::Close(pane)),
                    ));
            }
            PanelKind::Empty => {
                controls = controls.push(bar_button(
                    "assets/icons/x.svg",
                    false,
                    "Close pane",
                    Message::Layout(LayoutMessage::Close(pane)),
                ));
            }
        }
        let controls = container(controls)
            .height(Length::Fixed(PANE_TITLE_HEIGHT))
            .padding([0, 6])
            .align_y(Alignment::Center)
            .boxed();

        pane_grid::TitleBar::new(title)
            .controls(pane_grid::Controls::new(controls))
            .always_show_controls()
            .style(|_theme| container::Style {
                background: Some(theme::bg1().into()),
                ..Default::default()
            })
    }
}

/// The banner the editor docks above the panes: the built-in layouts,
/// a line on how to edit, and Done. `spec` is the layout on screen.
fn layout_edit_banner<'a>(spec: &str) -> Element<'a, Message> {
    let mut presets = row![].spacing(6).align_y(Alignment::Center);
    for preset in LAYOUT_PRESETS {
        presets = presets.push(chip(
            None,
            preset.label,
            preset.spec == spec,
            false,
            Message::Layout(LayoutMessage::ApplyPreset(preset.key)),
        ));
    }
    let title = row![
        tinted_icon("assets/icons/panels-top-left.svg", 16.0, theme::accent()),
        text("Layout")
            .size(13.0)
            .font(theme::weighted_ui_font(iced::font::Weight::Bold))
            .color(theme::fg0()),
    ]
    .spacing(8)
    .align_y(Alignment::Center);
    let how = text("Drag a title bar to move a pane, a gap to resize")
        .size(11.0)
        .font(theme::ui_font())
        .color(theme::fg3());
    let bar = row![
        title,
        // The presets give way first in a narrow window; Done stays.
        container(presets).width(Length::Fill).clip(true),
        how,
        chip(
            Some("assets/icons/check.svg"),
            "Done",
            true,
            false,
            Message::Layout(LayoutMessage::ToggleEdit),
        ),
    ]
    .spacing(14)
    .align_y(Alignment::Center);
    container(bar)
        .width(Length::Fill)
        .height(Length::Fixed(EDIT_BANNER_HEIGHT))
        .padding([0, 12])
        .align_y(Alignment::Center)
        .style(|_theme| container::Style {
            background: Some(theme::bg0_soft().into()),
            border: iced::Border {
                color: theme::accent(),
                width: 1.0,
                radius: 0.0.into(),
            },
            ..Default::default()
        })
        .boxed()
}

/// What a pane draws while it is carried by its title bar: a tinted slab
/// (see `LayoutState::dragging`).
fn carried_pane_slab<'a>() -> Element<'a, Message> {
    let fill = iced::Color {
        a: 0.35,
        ..theme::accent()
    };
    container(Space::new().width(Length::Fill).height(Length::Fill))
        .width(Length::Fill)
        .height(Length::Fill)
        .style(move |_theme| container::Style {
            background: Some(fill.into()),
            border: iced::Border {
                color: theme::accent_bright(),
                width: 2.0,
                radius: 0.0.into(),
            },
            ..Default::default()
        })
        .boxed()
}

/// The ring over the pane the keyboard steers. Always a layer of the pane's
/// stack (transparent when off), drawing no fill and taking no pointer.
fn focus_ring<'a>(on: bool) -> Element<'a, Message> {
    let color = if on {
        theme::accent()
    } else {
        iced::Color::TRANSPARENT
    };
    container(Space::new().width(Length::Fill).height(Length::Fill))
        .width(Length::Fill)
        .height(Length::Fill)
        .style(move |_theme| container::Style {
            border: iced::Border {
                color,
                width: FOCUS_RING_WIDTH,
                radius: 0.0.into(),
            },
            ..Default::default()
        })
        .boxed()
}

/// Width of one picker chip.
const PICKER_CHIP_WIDTH: f32 = 150.0;
/// Gap between two picker chips.
const PICKER_CHIP_GAP: f32 = 6.0;
/// The most chips the picker puts side by side.
const PICKER_COLUMNS: f32 = 3.0;

/// What an empty pane draws: one chip per panel it may become, wrapped into
/// as many columns as the pane has room for (three at most), and scrolling
/// when even one column is taller than the pane.
fn empty_pane_picker<'a>(pane: pane_grid::Pane, placeable: &[PanelKind]) -> Element<'a, Message> {
    let mut chips = row![].spacing(PICKER_CHIP_GAP);
    for kind in placeable {
        chips = chips.push(
            container(chip(
                Some(panel_icon(*kind)),
                kind.label(),
                false,
                true,
                Message::Layout(LayoutMessage::SetPanel(pane, *kind)),
            ))
            .width(Length::Fixed(PICKER_CHIP_WIDTH)),
        );
    }
    let chips = chips
        .wrap()
        .vertical_spacing(PICKER_CHIP_GAP)
        .align_x(iced::alignment::Horizontal::Center);
    let picker = column![
        text("Empty pane")
            .size(14.0)
            .font(theme::weighted_ui_font(iced::font::Weight::Bold))
            .color(theme::fg1()),
        text("Choose what goes here")
            .size(11.0)
            .font(theme::ui_font())
            .color(theme::fg3()),
        Space::new().height(6.0),
        chips,
    ]
    .spacing(6)
    .width(
        Length::Fill
            .max(PICKER_COLUMNS * PICKER_CHIP_WIDTH + (PICKER_COLUMNS - 1.0) * PICKER_CHIP_GAP),
    )
    .align_x(Alignment::Center);
    container(
        scrollable(container(picker).padding(12).center_x(Length::Fill))
            .style(theme::settings_scrollable_style),
    )
    .center(Length::Fill)
    .style(|_theme| container::Style {
        background: Some(theme::bg0_soft().into()),
        ..Default::default()
    })
    .boxed()
}
