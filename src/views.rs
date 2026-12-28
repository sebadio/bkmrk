//! Composed view fragments and shared presentation helpers.

mod add_dialog;
mod cards;
mod feed;
mod import_dialog;
mod settings;
mod sidebar;
mod toolbar;

use iced::widget::text::{Ellipsis, Wrapping};
use iced::widget::{column, container, mouse_area, opaque, pin, row, space, stack, text};
use iced::{Center, Color, Element, Length, Padding, Theme, Widget};
use uuid::Uuid;

use crate::core::bookmark::Kind;
use crate::style;
use crate::widgets::{Icon, icon, kind_icon, spinner};
use crate::{
    App, CONTROL_HEIGHT, DROPDOWN_OFFSET, DROPDOWN_WIDTH, Message, TOOLBAR_TOP, bold, compact_url,
};

/// Root application view.
pub(crate) fn view(app: &App) -> Element<'_, Message> {
    if app.loading {
        return loading_view(app);
    }

    let base: Element<'_, Message> = container(
        row![app.sidebar(), app.main()]
            .width(Length::Fill)
            .height(Length::Fill),
    )
    .width(Length::Fill)
    .height(Length::Fill)
    .style(style::canvas)
    .boxed();

    // Keep the stack as the root widget even without overlays so switching
    // into and out of a drag never replaces the scrollable subtree.
    let mut layers = stack![base];
    if app.add_form.is_some() {
        layers = layers.push(app.add_modal().map(Message::AddForm).boxed());
    } else if app.library_switch.is_some() {
        layers = layers.push(
            app.library_switch_modal()
                .map(Message::LibrarySwitch)
                .boxed(),
        );
    }
    if let (Some(id), Some(cursor)) = (app.dragging, app.cursor)
        && let Some(ghost) = drag_ghost(app, id)
    {
        layers = layers.push(pin(ghost).x(cursor.x + 12.0).y(cursor.y + 12.0).boxed());
    }
    if app.import_dialog.is_some() {
        layers = layers.push(app.import_modal().map(Message::Import).boxed());
    }
    layers.width(Length::Fill).height(Length::Fill).boxed()
}

fn drag_ghost(app: &App, id: Uuid) -> Option<Element<'static, Message>> {
    let bookmark = app.library.find(id)?;
    let t = app.tones();
    let kind = bookmark.kind;
    let content = column![
        row![
            kind_badge(t, kind),
            space::horizontal(),
            text(compact_url(&bookmark.url))
                .size(11)
                .color(t.text_muted),
        ]
        .width(Length::Fill)
        .align_y(Center),
        bounded_text(
            bookmark.title.clone(),
            14.0,
            1.25,
            2,
            t.text,
            Length::Fill,
            true,
        ),
    ]
    .spacing(8);
    Some(
        container(content)
            .width(280)
            .padding(pad(12.0, 14.0, 12.0, 14.0))
            .style(style::card(kind, false))
            .boxed(),
    )
}

fn loading_view(app: &App) -> Element<'_, Message> {
    let t = app.tones();
    container(
        column![
            container(icon(Icon::Bookmark, 30.0, t.accent))
                .center(72)
                .style(style::round(t.accent.scale_alpha(0.14))),
            text("bkmrk").size(26).font(bold()).color(t.text),
            text("Loading your shelf…").size(13).color(t.text_muted),
            space().height(4),
            spinner(28.0, t.accent),
        ]
        .align_x(Center)
        .spacing(10),
    )
    .center(Length::Fill)
    .width(Length::Fill)
    .height(Length::Fill)
    .style(style::canvas)
    .boxed()
}

impl App {
    pub(crate) fn main(&self) -> Element<'_, Message> {
        if self.show_settings {
            return self.settings_view().map(Message::Settings).boxed();
        }

        let top_row = if self.trash_open {
            self.trash_header()
        } else {
            self.toolbar()
        };
        let top: Element<'_, Message> = container(top_row)
            .width(Length::Fill)
            .padding(pad(TOOLBAR_TOP, 28.0, 12.0, 28.0))
            .boxed();

        let mut layout = column![top].width(Length::Fill).height(Length::Fill);
        if let Some(undo) = &self.undo_trash {
            layout = layout.push(
                container(self.undo_banner(undo))
                    .width(Length::Fill)
                    .padding(pad(0.0, 28.0, 12.0, 28.0))
                    .boxed(),
            );
        }

        let feed: Element<'_, Message> = container(if self.trash_open {
            self.trash_feed()
        } else {
            self.feed()
        })
        .width(Length::Fill)
        .height(Length::Fill)
        .padding(pad(0.0, 28.0, 24.0, 28.0))
        .boxed();

        let base = layout.push(feed).boxed();

        if self.trash_open || !self.search_open {
            return base;
        }

        let backdrop = column![
            space().height(TOOLBAR_TOP + CONTROL_HEIGHT),
            mouse_area(container(space()).width(Length::Fill).height(Length::Fill),)
                .on_press(Message::Search(crate::update::SearchMessage::Close)),
        ]
        .width(Length::Fill)
        .height(Length::Fill);

        let dropdown_layer = container(
            container(opaque(self.search_dropdown().map(Message::Search))).width(DROPDOWN_WIDTH),
        )
        .width(Length::Fill)
        .height(Length::Fill)
        .padding(pad(TOOLBAR_TOP + DROPDOWN_OFFSET, 0.0, 0.0, 28.0));

        stack![base, backdrop, dropdown_layer]
            .width(Length::Fill)
            .height(Length::Fill)
            .boxed()
    }
}

pub(super) fn button_content<'a, M, W>(content: W, height: f32) -> Element<'a, M>
where
    W: Widget<M, Theme, iced::Renderer> + 'a,
{
    container(content).height(height).align_y(Center).boxed()
}

pub(super) fn bounded_text(
    content: String,
    size: f32,
    line_height: f32,
    max_lines: usize,
    color: Color,
    width: Length,
    is_bold: bool,
) -> Element<'static, Message> {
    let visible_height = size * line_height * max_lines as f32;
    // iced passes the widget height straight to cosmic-text as its height
    // limit, and cosmic-text's height check uses the font size rather than the
    // configured line height when deciding where to ellipsize. Keep the text's
    // own height within the current font-size line bucket for exactly
    // `max_lines` lines, then reserve the full styled line height in the
    // clipped container around it.
    let ellipsis_height = (((max_lines + 1) as f32 * size) - 0.5)
        .min(visible_height - 0.5)
        .max(size);

    let mut label = text(content)
        .size(size)
        .line_height(line_height)
        .color(color)
        .width(width)
        .height(Length::Fixed(ellipsis_height))
        .ellipsis(Ellipsis::End)
        .wrapping(Wrapping::WordOrGlyph);

    if is_bold {
        label = label.font(bold());
    }

    container(label)
        .width(width)
        .height(Length::Fixed(visible_height))
        .clip(true)
        .boxed()
}

pub(super) fn pad(top: f32, right: f32, bottom: f32, left: f32) -> Padding {
    Padding {
        top,
        right,
        bottom,
        left,
    }
}

pub(super) fn tooltip_box(label: impl Into<String>, t: style::Tones) -> Element<'static, Message> {
    container(text(label.into()).size(11).color(t.text_soft))
        .padding([5, 8])
        .style(style::tooltip)
        .boxed()
}

pub(super) fn kind_badge(t: style::Tones, kind: Kind) -> Element<'static, Message> {
    let accent = t.kind_accent(kind);
    container(
        row![
            icon(kind_icon(kind), 11.0, accent),
            text(kind.label()).size(10).font(bold()).color(accent),
        ]
        .spacing(5)
        .align_y(Center),
    )
    .padding([4, 8])
    .style(style::pill(accent.scale_alpha(0.15)))
    .boxed()
}
