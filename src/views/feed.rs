//! Feed grid, empty states, Trash view, and undo banner.

use iced::widget::{
    button, column, container, keyed_column, lazy, mouse_area, responsive, row, scrollable, sensor,
    space, text,
};
use iced::{Center, Element, Length, Widget};

use crate::core::query::View;
use crate::feed_window::{
    FEED_OVERSCAN_ROWS, FEED_PADDING_LEFT, FEED_PADDING_RIGHT, effective_scroll_y, feed_grid_width,
    grid_metrics, row_spacers, visible_row_range,
};
use crate::style;
use crate::views::cards::CardDependency;
use crate::views::{bounded_text, button_content, kind_badge, pad};
use crate::widgets::{Icon, icon, kind_icon};
use crate::{
    App, CARD_GAP, CARD_HEIGHT, CONTROL_HEIGHT, Message, UndoTrash, bold, compact_url, shorten,
    storage,
};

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
        if self.visible_ids.is_empty() {
            return self.empty_state();
        }

        let tones = self.tones();
        let visible_ids = &self.visible_ids;
        let scroll_y = self.feed_scroll_y;
        let dragging = self.dragging.is_some();
        let feed = responsive(move |size| {
            let (columns, card_width) = grid_metrics(feed_grid_width(size.width));
            let columns = columns.max(1);
            let total_rows = visible_ids.len().div_ceil(columns);
            let scroll_y = effective_scroll_y(scroll_y, total_rows, size.height);
            let rows_range =
                visible_row_range(total_rows, scroll_y, size.height, FEED_OVERSCAN_ROWS);
            let (top_space, bottom_space) =
                row_spacers(total_rows, rows_range.start, rows_range.end);
            let grid_width =
                columns as f32 * card_width + CARD_GAP * columns.saturating_sub(1) as f32;
            let visible_rows = keyed_column(rows_range.clone().filter_map(|row_index| {
                let start = row_index * columns;
                if start >= visible_ids.len() {
                    return None;
                }
                let end = (start + columns).min(visible_ids.len());
                let mut items = row![].spacing(CARD_GAP).width(Length::Fixed(grid_width));
                for id in &visible_ids[start..end] {
                    let id = *id;
                    let bookmark = self.library.find(id)?;
                    let card = container(self.lazy_card(bookmark, tones))
                        .width(Length::Fixed(card_width))
                        .height(Length::Fixed(CARD_HEIGHT));
                    let card: Element<'_, Message> = if dragging {
                        mouse_area(card)
                            .on_enter(Message::DragOver(id))
                            .on_exit(Message::DragLeave(id))
                            .boxed()
                    } else {
                        card.boxed()
                    };
                    items = items.push(card);
                }
                let row: Element<'_, Message> = container(items)
                    .width(Length::Fill)
                    .height(Length::Fixed(CARD_HEIGHT))
                    .center_x(Length::Fill)
                    .boxed();
                Some((row_index, row))
            }))
            .spacing(CARD_GAP)
            .width(Length::Fill);

            let content = column![
                space().height(Length::Fixed(top_space)),
                visible_rows,
                space().height(Length::Fixed(bottom_space)),
            ]
            .spacing(0)
            .width(Length::Fill);

            scrollable(container(content).padding(pad(
                0.0,
                FEED_PADDING_RIGHT,
                0.0,
                FEED_PADDING_LEFT,
            )))
            .height(Length::Fill)
            .width(Length::Fill)
            .direction(style::scroll_direction())
            .style(style::scrollable_style)
            .on_scroll(|scroll| {
                let viewport = scroll.viewport;
                let offset = viewport.absolute_offset();
                Message::FeedScrolled {
                    offset_y: offset.y,
                    width: viewport.bounds.width,
                    height: viewport.bounds.height,
                }
            })
            .boxed()
        })
        .width(Length::Fill)
        .height(Length::Fill)
        .boxed();

        sensor(feed)
            .on_resize(|size| Message::FeedResized {
                width: size.width,
                height: size.height,
            })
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
    use std::time::{Duration, Instant};

    use uuid::Uuid;

    use super::*;
    use crate::core::query::{self, Sort};
    use crate::core::store::Library;
    use crate::feed_window::{ROW_PITCH, visible_ids_in_window};

    #[test]
    fn large_library_only_builds_a_small_row_window() {
        let mut library = Library::new();
        let base = library
            .add_url("https://example.com/blog/a-quiet-software")
            .unwrap();
        let mut bookmarks = Vec::with_capacity(4_000);
        for index in 0..4_000u128 {
            let mut bookmark = base.clone();
            bookmark.id = Uuid::from_u128(index + 1);
            bookmark.title = format!("Bookmark {index}");
            bookmark.tags = vec![format!("tag-{}", index % 12)];
            bookmarks.push(bookmark);
        }

        let started = Instant::now();
        let selected = query::select(&bookmarks, &View::All, "", Sort::Newest);
        let ids: Vec<Uuid> = selected.iter().map(|bookmark| bookmark.id).collect();
        let window = visible_ids_in_window(&ids, 3, ROW_PITCH * 1_000.0, 880.0);
        let elapsed = started.elapsed();

        assert_eq!(selected.len(), 4_000);
        assert!(!window.is_empty());
        assert!(window.len() <= 5 * 3);
        assert!(
            elapsed < Duration::from_secs(5),
            "large-library selection and windowing took {elapsed:?}"
        );
    }
}
