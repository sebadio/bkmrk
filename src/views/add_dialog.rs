//! Add/Edit bookmark modal.

use iced::widget::text::LineHeight;
use iced::widget::{
    Id, button, checkbox, column, container, mouse_area, opaque, row, space, text, text_input,
};
use iced::{Center, Element, Length, Pixels, Widget};

use crate::core::query::tag_counts;
use crate::style;
use crate::update::AddFormMessage;
use crate::views::{button_content, pad};
use crate::widgets::{Icon, icon};
use crate::{
    App, CONTROL_HEIGHT, FIELD_LINE_HEIGHT, FIELD_PADDING_Y, FIELD_TEXT_SIZE, MODAL_WIDTH,
    TAG_SUGGESTION_LIMIT, TAGS_INPUT_ID, URL_INPUT_ID, active_tag_fragment, bold, shorten,
    tag_suggestions,
};

impl App {
    pub(crate) fn add_modal(&self) -> Element<'_, AddFormMessage> {
        opaque(
            mouse_area(
                container(opaque(self.add_dialog()))
                    .width(Length::Fill)
                    .height(Length::Fill)
                    .center(Length::Fill)
                    .style(style::modal_backdrop),
            )
            .on_press(AddFormMessage::Close),
        )
        .capture_scroll(true)
        .boxed()
    }

    pub(crate) fn add_dialog(&self) -> Element<'_, AddFormMessage> {
        let t = self.tones();
        let Some(form) = self.add_form.as_ref() else {
            return space().boxed();
        };
        let editing = form.editing.is_some();

        let header = row![
            text(if editing {
                "Edit bookmark"
            } else {
                "Add bookmark"
            })
            .size(22)
            .font(bold())
            .color(t.text),
            space::horizontal(),
            button(button_content(
                icon(Icon::X, 16.0, t.text_soft),
                CONTROL_HEIGHT,
            ))
            .on_press(AddFormMessage::Close)
            .height(CONTROL_HEIGHT)
            .padding([0, 14])
            .style(style::secondary_button),
        ]
        .align_y(Center)
        .width(Length::Fill);

        let link_field = column![
            text("Link").size(14).font(bold()).color(t.text),
            text_input(
                "Paste a link — X post, image, manga, article…",
                &form.url_input,
            )
            .id(Id::new(URL_INPUT_ID))
            .on_input(AddFormMessage::UrlChanged)
            .on_submit(AddFormMessage::Submit)
            .padding(pad(FIELD_PADDING_Y, 14.0, FIELD_PADDING_Y, 14.0,))
            .size(FIELD_TEXT_SIZE)
            .line_height(LineHeight::Absolute(Pixels(FIELD_LINE_HEIGHT)))
            .width(Length::Fill)
            .style(style::field),
        ]
        .spacing(6)
        .width(Length::Fill);

        let (upload_label, upload_color) = match &form.image {
            Some(path) => {
                let name = path
                    .file_name()
                    .and_then(|name| name.to_str())
                    .unwrap_or("image");
                (format!("Selected: {}", shorten(name, 34)), t.accent)
            }
            None => (
                String::from(if editing {
                    "Replace image from your device"
                } else {
                    "Add image from your device"
                }),
                t.text_soft,
            ),
        };

        let upload_button = button(
            container(
                row![
                    icon(Icon::ImagePlus, 18.0, upload_color),
                    text(upload_label).size(14).color(upload_color),
                ]
                .spacing(8)
                .align_y(Center),
            )
            .width(Length::Fill)
            .height(80.0)
            .align_x(Center)
            .align_y(Center),
        )
        .on_press(AddFormMessage::PickImageFile)
        .width(Length::Fill)
        .height(80.0)
        .padding([0, 14])
        .style(style::upload_button);

        let title_field = column![
            text("Title").size(14).font(bold()).color(t.text),
            text_input("Leave blank to use the page title", &form.title_input,)
                .on_input(AddFormMessage::TitleChanged)
                .on_submit(AddFormMessage::Submit)
                .padding(pad(FIELD_PADDING_Y, 14.0, FIELD_PADDING_Y, 14.0,))
                .size(FIELD_TEXT_SIZE)
                .line_height(LineHeight::Absolute(Pixels(FIELD_LINE_HEIGHT)))
                .width(Length::Fill)
                .style(style::field),
        ]
        .spacing(6)
        .width(Length::Fill);

        let existing_tags = tag_counts(&self.library.bookmarks);
        let suggestions = tag_suggestions(&form.tags_input, &existing_tags, TAG_SUGGESTION_LIMIT);
        let mut tags_field = column![
            text("Tags").size(14).font(bold()).color(t.text),
            text_input("design, reading", &form.tags_input)
                .id(Id::new(TAGS_INPUT_ID))
                .on_input(AddFormMessage::TagsChanged)
                .on_submit(AddFormMessage::Submit)
                .padding(pad(FIELD_PADDING_Y, 14.0, FIELD_PADDING_Y, 14.0,))
                .size(FIELD_TEXT_SIZE)
                .line_height(LineHeight::Absolute(Pixels(FIELD_LINE_HEIGHT)))
                .width(Length::Fill)
                .style(style::field),
        ]
        .spacing(6)
        .width(Length::Fill);

        if !suggestions.is_empty() {
            let mut chips = row![].spacing(6).width(Length::Fill);
            for tag in suggestions {
                chips = chips.push(
                    button(
                        row![
                            icon(Icon::Hash, 10.0, t.text_muted),
                            text(shorten(&tag, 18)).size(11).color(t.text_soft),
                        ]
                        .spacing(3)
                        .align_y(Center),
                    )
                    .on_press(AddFormMessage::AddTag(tag))
                    .padding([3, 7])
                    .style(style::chip_button)
                    .boxed(),
                );
            }
            let hint = if active_tag_fragment(&form.tags_input).is_empty() {
                "Suggested tags"
            } else {
                "Matching tags"
            };
            tags_field = tags_field.push(
                column![
                    text(hint).size(11).color(t.text_faint),
                    chips.wrap().vertical_spacing(6),
                ]
                .spacing(4)
                .width(Length::Fill)
                .boxed(),
            );
        }

        let position_field = column![
            text("Position").size(14).font(bold()).color(t.text),
            text_input(
                if editing {
                    "Fractional index key, e.g. 80"
                } else {
                    "Auto — placed on top"
                },
                &form.position_input,
            )
            .on_input(AddFormMessage::PositionChanged)
            .on_submit(AddFormMessage::Submit)
            .padding(pad(FIELD_PADDING_Y, 14.0, FIELD_PADDING_Y, 14.0,))
            .size(FIELD_TEXT_SIZE)
            .line_height(LineHeight::Absolute(Pixels(FIELD_LINE_HEIGHT)))
            .width(Length::Fill)
            .style(style::field),
            text(if editing {
                "Lowercase hex fractional index ending in 80; smaller keys sort first in Custom order. Leave blank to keep the current position."
            } else {
                "Optional lowercase hex fractional index ending in 80. Leave blank to place the bookmark on top."
            })
            .size(11)
            .color(t.text_faint),
        ]
        .spacing(6)
        .width(Length::Fill);

        let favorite = container(
            checkbox(form.favorite)
                .label("Add to favorites")
                .on_toggle(AddFormMessage::ToggleFavorite)
                .size(18.0)
                .spacing(10.0)
                .text_size(14.0)
                .style(style::checkbox_style),
        )
        .height(CONTROL_HEIGHT)
        .align_y(Center);

        let mut footer = row![].spacing(10).align_y(Center).width(Length::Fill);
        if editing {
            let refresh_color = if form.refreshing_preview {
                t.text_faint
            } else {
                t.accent
            };
            let mut refresh_button = button(button_content(
                row![
                    icon(Icon::RotateCcw, 14.0, refresh_color),
                    text(if form.refreshing_preview {
                        "Refreshing…"
                    } else {
                        "Refresh preview"
                    })
                    .size(13)
                    .font(bold())
                    .color(if form.refreshing_preview {
                        t.text_faint
                    } else {
                        t.text_soft
                    }),
                ]
                .spacing(7)
                .align_y(Center),
                CONTROL_HEIGHT,
            ))
            .height(CONTROL_HEIGHT)
            .padding([0, 14])
            .style(style::secondary_button);
            if !form.refreshing_preview {
                refresh_button = refresh_button.on_press(AddFormMessage::RefreshPreview);
            }
            footer = footer.push(refresh_button.boxed());
        }
        footer = footer.push(space::horizontal().boxed());
        footer = footer
            .push(
                button(button_content(
                    text("Cancel").size(14).color(t.text),
                    CONTROL_HEIGHT,
                ))
                .on_press(AddFormMessage::Close)
                .height(CONTROL_HEIGHT)
                .padding([0, 14])
                .style(style::secondary_button)
                .boxed(),
            )
            .push(
                button(button_content(
                    row![
                        icon(
                            if editing { Icon::Check } else { Icon::Plus },
                            16.0,
                            t.on_accent,
                        ),
                        text(if form.duplicate.is_some() {
                            "Save anyway"
                        } else if editing {
                            "Save changes"
                        } else {
                            "Add bookmark"
                        })
                        .size(14)
                        .font(bold())
                        .color(t.on_accent),
                    ]
                    .spacing(8)
                    .align_y(Center),
                    CONTROL_HEIGHT,
                ))
                .on_press(AddFormMessage::Submit)
                .height(CONTROL_HEIGHT)
                .padding([0, 14])
                .style(style::primary_button)
                .boxed(),
            );

        let mut layout =
            column![header.boxed(), link_field.boxed(), upload_button.boxed()].spacing(16);
        if let Some(notice) = self.notice_for_add_form() {
            let color = if notice.is_error() {
                t.danger
            } else {
                t.accent
            };
            layout = layout.push(
                container(text(notice.message().to_string()).size(12).color(color))
                    .width(Length::Fill)
                    .boxed(),
            );
        }
        if let Some(duplicate) = form.duplicate.as_ref() {
            layout = layout.push(
                container(
                    row![
                        icon(Icon::CircleAlert, 16.0, t.danger),
                        column![
                            text("Already in your library")
                                .size(12)
                                .font(bold())
                                .color(t.danger),
                            text(format!(
                                "\"{}\" — {}",
                                shorten(&duplicate.title, 48),
                                shorten(&duplicate.url, 72)
                            ))
                            .size(11)
                            .color(t.text_soft),
                            text("Choose Save anyway to keep this duplicate link.")
                                .size(11)
                                .color(t.text_muted),
                        ]
                        .spacing(2)
                        .width(Length::Fill),
                    ]
                    .spacing(9)
                    .align_y(Center),
                )
                .padding([9, 11])
                .width(Length::Fill)
                .style(style::notice(t.danger.scale_alpha(0.12)))
                .boxed(),
            );
        }
        layout = layout.push(title_field.boxed());
        layout = layout.push(tags_field.boxed());
        layout = layout.push(position_field.boxed());
        layout = layout.push(favorite.boxed());
        layout = layout.push(footer.boxed());

        container(layout.width(Length::Fill))
            .width(MODAL_WIDTH)
            .padding(24)
            .style(style::modal_dialog)
            .boxed()
    }
}
