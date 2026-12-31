//! Add/Edit bookmark modal.

use iced::keyboard::{Key, key::Named};
use iced::widget::text::{LineHeight, Wrapping};
use iced::widget::{
    Id, button, checkbox, column, container, mouse_area, opaque, row, scrollable, space, text,
    text_editor, text_input,
};
use iced::{Center, Element, Length, Pixels, Widget};

use crate::core::query::tag_counts;
use crate::style;
use crate::update::AddFormMessage;
use crate::views::{button_content, pad};
use crate::widgets::{Icon, icon};
use crate::{
    App, CONTROL_HEIGHT, FIELD_LINE_HEIGHT, FIELD_PADDING_Y, FIELD_TEXT_SIZE, MODAL_WIDTH,
    NOTES_INPUT_ID, TAG_SUGGESTION_LIMIT, TAGS_INPUT_ID, URL_INPUT_ID, bold, shorten,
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
            text_input("https://", &form.url_input)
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
            .height(72.0)
            .align_x(Center)
            .align_y(Center),
        )
        .on_press(AddFormMessage::PickImageFile)
        .width(Length::Fill)
        .height(72.0)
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

        let draft = form.tag_draft.text();
        let tags_full = form.tags.len() >= crate::core::store::MAX_TAGS;
        let tag_input = text_editor(&form.tag_draft)
            .id(Id::new(TAGS_INPUT_ID))
            .placeholder(if tags_full {
                "8 tags maximum"
            } else {
                "Type a tag and press Enter"
            })
            .on_action(AddFormMessage::TagsEdited)
            .size(FIELD_TEXT_SIZE)
            .line_height(LineHeight::Absolute(Pixels(FIELD_LINE_HEIGHT)))
            .padding(0)
            .height(Length::Fit)
            .style(style::bare_text_area)
            .key_binding(move |key_press| {
                if !key_press.is_focused {
                    return None;
                }
                match key_press.key.as_ref() {
                    Key::Named(Named::Tab) => {
                        Some(text_editor::Binding::Custom(AddFormMessage::CommitTagDraft))
                    }
                    Key::Character(",")
                        if !key_press.modifiers.command() && !key_press.modifiers.alt() =>
                    {
                        Some(text_editor::Binding::Custom(AddFormMessage::CommitTagDraft))
                    }
                    _ => text_editor::Binding::from_key_press(key_press),
                }
            });

        let mut tag_pills = row![].spacing(6).align_y(Center).width(Length::Fill);
        for tag in &form.tags {
            tag_pills = tag_pills.push(
                button(
                    row![
                        icon(Icon::Hash, 10.0, t.text_soft),
                        text(shorten(tag, 18)).size(11).color(t.text_soft),
                    ]
                    .spacing(3)
                    .align_y(Center),
                )
                .on_press(AddFormMessage::RemoveTag(tag.clone()))
                .padding([3, 7])
                .style(style::chip_button)
                .boxed(),
            );
        }

        let tags_content: Element<'_, AddFormMessage> = if form.tags.is_empty() {
            tag_input.boxed()
        } else {
            column![
                tag_pills.wrap().vertical_spacing(6).boxed(),
                tag_input.boxed()
            ]
            .spacing(8)
            .width(Length::Fill)
            .boxed()
        };
        let tags_box = container(tags_content)
            .padding(pad(FIELD_PADDING_Y, 14.0, FIELD_PADDING_Y, 14.0))
            .width(Length::Fill)
            .style(style::tags_field);

        let existing_tags = tag_counts(&self.library.bookmarks);
        let suggestions = tag_suggestions(&draft, &form.tags, &existing_tags, TAG_SUGGESTION_LIMIT);
        let mut tags_field = column![text("Tags").size(14).font(bold()).color(t.text), tags_box,]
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
            tags_field = tags_field.push(chips.wrap().vertical_spacing(6).boxed());
        }

        let notes_field = column![
            text("Notes").size(14).font(bold()).color(t.text),
            text_editor(&form.notes)
                .id(Id::new(NOTES_INPUT_ID))
                .placeholder("Private notes, context, or reminders")
                .on_action(AddFormMessage::NotesEdited)
                .padding(pad(FIELD_PADDING_Y, 14.0, FIELD_PADDING_Y, 14.0,))
                .size(FIELD_TEXT_SIZE)
                .line_height(LineHeight::Absolute(Pixels(FIELD_LINE_HEIGHT)))
                .height(Length::Fixed(72.0))
                .wrapping(Wrapping::WordOrGlyph)
                .style(style::text_area),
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
            column![header.boxed(), link_field.boxed(), upload_button.boxed()].spacing(12);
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
                                "\"{}\" ({})",
                                shorten(&duplicate.title, 48),
                                shorten(&duplicate.url, 72)
                            ))
                            .size(11)
                            .color(t.text_soft),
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
        layout = layout.push(notes_field.boxed());
        layout = layout.push(favorite.boxed());
        layout = layout.push(footer.boxed());

        let body = scrollable(layout.width(Length::Fill))
            .width(Length::Fill)
            .direction(style::scroll_direction())
            .style(style::scrollable_style);

        container(body)
            .width(MODAL_WIDTH)
            .padding(20)
            .style(style::modal_dialog)
            .boxed()
    }
}
