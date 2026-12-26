//! Feed grid, empty states, Trash view, and undo banner.

use iced::widget::{button, column, container, lazy, responsive, row, scrollable, space, text};
use iced::{Center, Element, Length, Widget};

use crate::core::query::View;
use crate::style;
use crate::views::cards::CardDependency;
use crate::views::{bounded_text, button_content, kind_badge, pad};
use crate::widgets::{Icon, icon, kind_icon};
use crate::{
    App, CARD_GAP, CARD_HEIGHT, CARD_MAX_COLUMNS, CARD_MAX_WIDTH, CARD_MIN_WIDTH, CONTROL_HEIGHT,
    Message, UndoTrash, bold, compact_url, shorten, storage,
};

const FEED_PADDING_LEFT: f32 = 2.0;
const FEED_PADDING_RIGHT: f32 = 4.0;
/// Width reserved by the slim vertical scrollbar when it is visible.
const SCROLLBAR_GUTTER: f32 = 13.0;

/// Width available to the card grid after the feed padding and scrollbar gutter.
fn feed_grid_width(outer_width: f32) -> f32 {
    (outer_width - FEED_PADDING_LEFT - FEED_PADDING_RIGHT - SCROLLBAR_GUTTER).max(0.0)
}

/// Choose a 1–3 column grid and clamp each card width so cards stay readable
/// without stretching across very wide windows.
fn grid_metrics(available_width: f32) -> (usize, f32) {
    let available = available_width.max(0.0);
    let columns = (((available + CARD_GAP) / (CARD_MIN_WIDTH + CARD_GAP)).floor() as usize)
        .clamp(1, CARD_MAX_COLUMNS);
    let fitted = (available - CARD_GAP * columns.saturating_sub(1) as f32) / columns as f32;
    (columns, fitted.clamp(CARD_MIN_WIDTH, CARD_MAX_WIDTH))
}

impl App {
    pub(crate) fn undo_banner<'a>(&'a self, undo: &'a UndoTrash) -> Element<'a, Message> {
        let t = self.tones();
        container(
            row![
                icon(Icon::Trash, 15.0, t.text_soft),
                text(format!("Moved “{}” to Trash.", shorten(&undo.title, 54)))
                    .size(13)
                    .color(t.text),
                space::horizontal(),
                button(button_content(
                    row![
                        icon(Icon::RotateCcw, 13.0, t.accent),
                        text("Undo").size(13).font(bold()).color(t.accent),
                    ]
                    .spacing(6)
                    .align_y(Center),
                    32.0,
                ))
                .on_press(Message::UndoTrash)
                .height(32)
                .padding([0, 12])
                .style(style::secondary_button),
            ]
            .spacing(9)
            .align_y(Center)
            .width(Length::Fill),
        )
        .padding([8, 12])
        .width(Length::Fill)
        .style(style::notice(t.accent.scale_alpha(0.10)))
        .boxed()
    }

    pub(crate) fn trash_header(&self) -> Element<'_, Message> {
        let t = self.tones();
        let count = self.trash.len();
        let noun = if count == 1 { "item" } else { "items" };
        let empty_button: Element<'_, Message> = if count == 0 {
            button(button_content(
                row![
                    icon(Icon::Trash, 15.0, t.text_faint),
                    text("Empty trash").size(13).color(t.text_faint),
                ]
                .spacing(7)
                .align_y(Center),
                CONTROL_HEIGHT,
            ))
            .height(CONTROL_HEIGHT)
            .padding([0, 14])
            .style(style::secondary_button)
            .boxed()
        } else {
            let label = if self.pending_empty_trash {
                "Click again to empty"
            } else {
                "Empty trash"
            };
            button(button_content(
                row![
                    icon(Icon::Trash, 15.0, t.danger),
                    text(label).size(13).font(bold()).color(t.danger),
                ]
                .spacing(7)
                .align_y(Center),
                CONTROL_HEIGHT,
            ))
            .on_press(Message::EmptyTrash)
            .height(CONTROL_HEIGHT)
            .padding([0, 14])
            .style(style::danger_action_button)
            .boxed()
        };

        row![
            container(icon(Icon::Trash, 18.0, t.danger))
                .center(38)
                .style(style::round(t.danger.scale_alpha(0.14))),
            column![
                text("Trash").size(20).font(bold()).color(t.text),
                text(format!(
                    "{count} {noun} · restore or delete forever; items stay until you purge them"
                ))
                .size(11)
                .color(t.text_muted),
            ]
            .spacing(1),
            space::horizontal(),
            empty_button,
        ]
        .spacing(10)
        .align_y(Center)
        .width(Length::Fill)
        .height(CONTROL_HEIGHT)
        .boxed()
    }

    pub(crate) fn trash_feed(&self) -> Element<'_, Message> {
        let t = self.tones();
        if self.trash.is_empty() {
            return container(
                column![
                    container(icon(Icon::Trash, 30.0, t.accent))
                        .center(72)
                        .style(style::round(t.accent.scale_alpha(0.14))),
                    text("Trash is empty").size(22).font(bold()).color(t.text),
                    text(
                        "Removed bookmarks wait here until you restore them or delete them forever."
                    )
                    .size(14)
                    .line_height(1.4)
                    .color(t.text_muted),
                    space().height(4),
                    button(
                        text("Back to bookmarks")
                            .size(13)
                            .font(bold())
                            .color(t.on_accent),
                    )
                    .on_press(Message::SelectView(View::All))
                    .padding([9, 14])
                    .style(style::primary_button),
                ]
                .align_x(Center)
                .spacing(9)
                .width(Length::Fixed(440.0)),
            )
            .center(Length::Fill)
            .padding(40)
            .boxed();
        }

        let mut rows = column![].spacing(12).width(Length::Fill);
        for item in &self.trash {
            rows = rows.push(self.trash_row(item));
        }
        scrollable(container(rows).padding(pad(0.0, 4.0, 24.0, 2.0)))
            .height(Length::Fill)
            .width(Length::Fill)
            .direction(style::scroll_direction())
            .style(style::scrollable_style)
            .boxed()
    }

    pub(crate) fn trash_row<'a>(&'a self, item: &'a storage::TrashItem) -> Element<'a, Message> {
        let t = self.tones();
        let bookmark = &item.bookmark;
        let id = bookmark.id;
        let accent = t.kind_accent(bookmark.kind);
        let read_only = bookmark.is_read_only();
        let pending_delete = self.pending_trash_delete == Some(id);
        let trashed: chrono::DateTime<chrono::Utc> = item.trashed_at.into();
        let trashed_label = format!("Trashed {}", trashed.format("%Y-%m-%d %H:%M UTC"));

        let mut title_row = row![bounded_text(
            shorten(&bookmark.title, 84),
            16.0,
            1.2,
            1,
            t.text,
            Length::Fill,
            true,
        )]
        .spacing(8)
        .align_y(Center)
        .width(Length::Fill);
        if read_only {
            title_row = title_row.push(
                container(
                    text(format!("Read-only · v{}", bookmark.schema_version))
                        .size(10)
                        .font(bold())
                        .color(t.danger),
                )
                .padding([3, 7])
                .style(style::pill(t.danger.scale_alpha(0.14)))
                .boxed(),
            );
        }

        let mut details = column![
            title_row,
            bounded_text(
                shorten(&bookmark.description, 150),
                12.0,
                1.35,
                2,
                t.text_muted,
                Length::Fill,
                false,
            ),
            row![
                kind_badge(t, bookmark.kind),
                text(shorten(&bookmark.site, 28))
                    .size(11)
                    .color(t.text_muted),
                text("·").size(11).color(t.text_faint),
                text(compact_url(&bookmark.url))
                    .size(11)
                    .color(t.text_faint),
                text("·").size(11).color(t.text_faint),
                text(trashed_label).size(11).color(t.text_faint),
            ]
            .spacing(6)
            .align_y(Center),
        ]
        .spacing(5)
        .width(Length::Fill);
        if !bookmark.tags.is_empty() {
            let tags = bookmark
                .tags
                .iter()
                .take(4)
                .map(|tag| format!("#{tag}"))
                .collect::<Vec<_>>()
                .join(" ");
            details = details.push(text(tags).size(11).color(t.text_faint).boxed());
        }

        let restore_button = button(button_content(
            row![
                icon(Icon::RotateCcw, 14.0, t.accent),
                text("Restore").size(13).font(bold()).color(t.accent),
            ]
            .spacing(7)
            .align_y(Center),
            CONTROL_HEIGHT,
        ))
        .on_press(Message::RestoreFromTrash(id))
        .height(CONTROL_HEIGHT)
        .padding([0, 14])
        .style(style::secondary_button);

        let delete_button: Element<'a, Message> = if read_only {
            button(button_content(
                row![
                    icon(Icon::Trash, 14.0, t.text_faint),
                    text("Delete forever").size(13).color(t.text_faint),
                ]
                .spacing(7)
                .align_y(Center),
                CONTROL_HEIGHT,
            ))
            .height(CONTROL_HEIGHT)
            .padding([0, 14])
            .style(style::secondary_button)
            .boxed()
        } else {
            button(button_content(
                row![
                    icon(Icon::Trash, 14.0, t.danger),
                    text(if pending_delete {
                        "Delete forever?"
                    } else {
                        "Delete forever"
                    })
                    .size(13)
                    .font(bold())
                    .color(t.danger),
                ]
                .spacing(7)
                .align_y(Center),
                CONTROL_HEIGHT,
            ))
            .on_press(Message::PermanentDeleteFromTrash(id))
            .height(CONTROL_HEIGHT)
            .padding([0, 14])
            .style(style::danger_action_button)
            .boxed()
        };

        container(
            row![
                container(icon(kind_icon(bookmark.kind), 18.0, accent))
                    .center(40)
                    .style(style::round(accent.scale_alpha(0.14))),
                details,
                restore_button,
                delete_button,
            ]
            .spacing(12)
            .align_y(Center)
            .width(Length::Fill),
        )
        .padding(14)
        .width(Length::Fill)
        .style(style::panel)
        .boxed()
    }

    pub(crate) fn feed(&self) -> Element<'_, Message> {
        let visible = self.visible();

        if visible.is_empty() {
            return self.empty_state();
        }

        let tones = self.tones();
        responsive(move |size| {
            let (columns, card_width) = grid_metrics(feed_grid_width(size.width));
            let grid_width =
                columns as f32 * card_width + CARD_GAP * columns.saturating_sub(1) as f32;
            let mut rows = column![].spacing(CARD_GAP).width(Length::Fill);
            for chunk in visible.chunks(columns) {
                let mut items = row![].spacing(CARD_GAP).width(Length::Fixed(grid_width));
                for bookmark in chunk {
                    items = items.push(
                        container(self.lazy_card(bookmark, tones))
                            .width(Length::Fixed(card_width))
                            .height(Length::Fixed(CARD_HEIGHT)),
                    );
                }
                rows = rows.push(container(items).width(Length::Fill).center_x(Length::Fill));
            }

            scrollable(container(rows).padding(pad(
                0.0,
                FEED_PADDING_RIGHT,
                24.0,
                FEED_PADDING_LEFT,
            )))
            .height(Length::Fill)
            .width(Length::Fill)
            .direction(style::scroll_direction())
            .style(style::scrollable_style)
            .boxed()
        })
        .width(Length::Fill)
        .height(Length::Fill)
        .boxed()
    }

    fn lazy_card(
        &self,
        bookmark: &crate::core::bookmark::Bookmark,
        tones: style::Tones,
    ) -> Element<'_, Message> {
        let dependency = CardDependency::new(self, bookmark, tones);
        lazy(dependency, |dependency| dependency.view()).boxed()
    }

    pub(crate) fn empty_state(&self) -> Element<'_, Message> {
        let t = self.tones();
        let searching = !self.search.is_empty();
        let filtered = !matches!(self.view, View::All);

        let (glyph, title, description) = if searching {
            (
                Icon::SearchX,
                format!("No matches for “{}”", shorten(&self.search, 28)),
                String::from("Try another word, or clear the search to see the whole shelf."),
            )
        } else if filtered {
            (
                self.view_icon(),
                format!("Nothing in {} yet", self.view.title()),
                String::from("Use “Add bookmark” to save a link or an image."),
            )
        } else {
            (
                Icon::Bookmark,
                String::from("Your shelf is empty"),
                String::from("Use “Add bookmark” to save a link or an image."),
            )
        };

        let mut actions = row![].spacing(10).align_y(Center);
        if searching {
            actions = actions.push(
                button(
                    text("Clear search")
                        .size(13)
                        .font(bold())
                        .color(t.on_accent),
                )
                .on_press(Message::Search(crate::update::SearchMessage::Clear))
                .padding([9, 14])
                .style(style::primary_button)
                .boxed(),
            );
        }
        if filtered {
            actions = actions.push(
                button(
                    text("Show all bookmarks")
                        .size(13)
                        .font(bold())
                        .color(t.text_soft),
                )
                .on_press(Message::SelectView(View::All))
                .padding([9, 14])
                .style(style::secondary_button)
                .boxed(),
            );
        }

        container(
            column![
                container(icon(glyph, 30.0, t.accent))
                    .center(72)
                    .style(style::round(t.accent.scale_alpha(0.14))),
                text(title).size(22).font(bold()).color(t.text),
                text(description)
                    .size(14)
                    .line_height(1.4)
                    .color(t.text_muted),
                space().height(4),
                actions,
            ]
            .align_x(Center)
            .spacing(9)
            .width(Length::Fixed(440.0)),
        )
        .center(Length::Fill)
        .padding(40)
        .boxed()
    }

    pub(crate) fn view_icon(&self) -> Icon {
        match &self.view {
            View::All => Icon::LayoutGrid,
            View::Favorites => Icon::Star,
            View::Kind(kind) => kind_icon(*kind),
            View::Tag(_) => Icon::Tag,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn grid_uses_between_one_and_three_clamped_cards() {
        assert_eq!(grid_metrics(0.0), (1, CARD_MIN_WIDTH));
        assert_eq!(grid_metrics(CARD_MIN_WIDTH), (1, CARD_MIN_WIDTH));
        assert_eq!(
            grid_metrics(CARD_MIN_WIDTH * 2.0 + CARD_GAP),
            (2, CARD_MIN_WIDTH)
        );
        assert_eq!(
            grid_metrics(CARD_MIN_WIDTH * 3.0 + CARD_GAP * 2.0),
            (3, CARD_MIN_WIDTH)
        );
        assert_eq!(
            grid_metrics(CARD_MIN_WIDTH * 5.0 + CARD_GAP * 4.0),
            (CARD_MAX_COLUMNS, CARD_MAX_WIDTH)
        );
    }

    #[test]
    fn grid_at_minimum_window_fits_sidebar_and_a_card() {
        // Expanded sidebar + main padding + scrollable inner padding/scrollbar.
        let available =
            crate::MIN_WINDOW_WIDTH - crate::SIDEBAR_WIDTH - 28.0 * 2.0 - 4.0 - 2.0 - 13.0;
        let (columns, width) = grid_metrics(available);
        assert!((1..=CARD_MAX_COLUMNS).contains(&columns));
        assert!((CARD_MIN_WIDTH..=CARD_MAX_WIDTH).contains(&width));
        assert!(columns as f32 * width + CARD_GAP * (columns - 1) as f32 <= available + 0.01);
    }
}
