//! Toolbar and search-suggestion overlay.

use iced::widget::text::LineHeight;
use iced::widget::{Id, button, column, container, row, space, text, text_input};
use iced::{Center, Element, Length, Pixels, Widget};

use crate::style;
use crate::update::SearchMessage;
use crate::views::{button_content, pad};
use crate::widgets::{Icon, icon, press_to_open};
use crate::{
    App, CONTROL_HEIGHT, DROPDOWN_WIDTH, FIELD_LINE_HEIGHT, FIELD_TEXT_SIZE, Message,
    SEARCH_INPUT_ID, bold,
};
const SEARCH_SUGGESTION_LIMIT: usize = 8;

impl App {
    pub(crate) fn toolbar(&self) -> Element<'_, Message> {
        let t = self.tones();
        let trailing: Element<'_, Message> = if self.search.is_empty() {
            container(text("/").size(11).color(t.text_muted))
                .padding([0, 7])
                .style(style::key_badge)
                .boxed()
        } else {
            button(icon(Icon::X, 16.0, t.text_muted))
                .on_press(Message::Search(crate::update::SearchMessage::Clear))
                .padding([4, 4])
                .style(style::ghost_button)
                .boxed()
        };

        let search_shell = container(
            row![
                press_to_open(
                    row![
                        icon(Icon::Search, 16.0, t.text_muted),
                        text_input("Search title, notes, tag, site…", &self.search)
                            .id(Id::new(SEARCH_INPUT_ID))
                            .on_input(|value| Message::Search(
                                crate::update::SearchMessage::Changed(value)
                            ))
                            .padding(0)
                            .size(FIELD_TEXT_SIZE)
                            .line_height(LineHeight::Absolute(Pixels(FIELD_LINE_HEIGHT)))
                            .width(Length::Fill)
                            .style(style::bare_field),
                    ]
                    .spacing(10)
                    .align_y(Center)
                    .width(Length::Fill)
                    .height(CONTROL_HEIGHT),
                    Message::Search(crate::update::SearchMessage::Focused),
                ),
                trailing,
            ]
            .spacing(10)
            .align_y(Center)
            .width(Length::Fill)
            .height(CONTROL_HEIGHT),
        )
        .width(Length::Fill)
        .height(CONTROL_HEIGHT)
        .padding([0, 14])
        .align_y(Center)
        .style(style::search_box(self.search_open));

        let sort_button = button(button_content(
            row![
                icon(Icon::ArrowUpDown, 14.0, t.text_soft),
                text("Sort").size(12).color(t.text_muted),
                text(self.sort.label()).size(13).font(bold()).color(t.text),
            ]
            .spacing(8)
            .align_y(Center),
            CONTROL_HEIGHT,
        ))
        .on_press(Message::CycleSort)
        .height(CONTROL_HEIGHT)
        .padding([0, 14])
        .style(style::secondary_button);

        let add_button = button(button_content(
            row![
                icon(Icon::Plus, 16.0, t.on_accent),
                text("Add bookmark")
                    .size(14)
                    .font(bold())
                    .color(t.on_accent),
            ]
            .spacing(8)
            .align_y(Center),
            CONTROL_HEIGHT,
        ))
        .on_press(Message::AddForm(crate::update::AddFormMessage::Open))
        .height(CONTROL_HEIGHT)
        .padding([0, 14])
        .style(style::primary_button);

        row![search_shell, sort_button, add_button]
            .spacing(8)
            .align_y(Center)
            .width(Length::Fill)
            .boxed()
    }

    pub(crate) fn search_dropdown(&self) -> Element<'_, SearchMessage> {
        let t = self.tones();

        let header = container(
            row![
                text("Narrow your search").size(13).color(t.text_muted),
                space::horizontal(),
                button(button_content(
                    text("Close").size(13).color(t.text),
                    CONTROL_HEIGHT,
                ))
                .on_press(SearchMessage::Close)
                .height(CONTROL_HEIGHT)
                .padding([0, 14])
                .style(style::ghost_button),
            ]
            .align_y(Center)
            .width(Length::Fill),
        )
        .padding(pad(0.0, 16.0, 0.0, 16.0))
        .width(Length::Fill);

        let suggestions = crate::core::query::search_suggestions(
            &self.library.bookmarks,
            &self.view,
            &self.search,
            self.settings.hide_restricted_in_all,
            SEARCH_SUGGESTION_LIMIT,
        );
        let mut rows = column![header.boxed()].width(Length::Fill);
        for suggestion in suggestions {
            let crate::core::query::SearchSuggestion { value, detail } = suggestion;
            rows = rows.push(
                button(button_content(
                    row![
                        text(value.clone()).size(14).font(bold()).color(t.accent),
                        space::horizontal(),
                        text(detail).size(14).color(t.text_muted),
                    ]
                    .align_y(Center)
                    .width(Length::Fill),
                    CONTROL_HEIGHT,
                ))
                .on_press(SearchMessage::ApplySuggestion(value))
                .width(Length::Fill)
                .height(CONTROL_HEIGHT)
                .padding([0, 16])
                .style(style::suggestion_row)
                .boxed(),
            );
        }
        rows = rows.push(
            container(
                text("Use \"quotes\" for exact phrases, - to exclude, and notes: or has:notes for notes.")
                    .size(11)
                    .line_height(1.35)
                    .color(t.text_faint)
                    .width(Length::Fill),
            )
            .padding(pad(8.0, 16.0, 4.0, 16.0))
            .width(Length::Fill)
            .boxed(),
        );

        container(rows)
            .width(DROPDOWN_WIDTH)
            .padding(pad(8.0, 0.0, 8.0, 0.0))
            .style(style::dropdown)
            .boxed()
    }
}
