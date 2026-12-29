//! Blocking bookmark import modal for browser HTML and bkmrk export archives.

use iced::widget::{button, column, container, mouse_area, opaque, row, space, text};
use iced::{Center, Color, Element, Length, Widget};

use crate::storage::ArchiveImportSummary;
use crate::style;
use crate::update::ImportMessage;
use crate::views::{button_content, pad};
use crate::widgets::{Icon, icon, spinner};
use crate::{
    App, CONTROL_HEIGHT, ImportKind, ImportOutcome, ImportPhase, MODAL_WIDTH, bold, shorten,
};

impl App {
    pub(crate) fn import_modal(&self) -> Element<'_, ImportMessage> {
        let t = self.tones();
        let Some(dialog) = self.import_dialog.as_ref() else {
            return space().boxed();
        };
        let running = dialog.is_running();
        let title = match &dialog.phase {
            ImportPhase::Running => match dialog.kind {
                ImportKind::Browser => "Importing bookmarks",
                ImportKind::Archive => "Importing archive",
            },
            ImportPhase::Done(Ok(_)) => "Import finished",
            ImportPhase::Done(Err(_)) => "Import failed",
        };

        let header: Element<'_, ImportMessage> = if running {
            row![
                text(title).size(22).font(bold()).color(t.text),
                space::horizontal(),
            ]
            .align_y(Center)
            .width(Length::Fill)
            .boxed()
        } else {
            row![
                text(title).size(22).font(bold()).color(t.text),
                space::horizontal(),
                button(button_content(
                    icon(Icon::X, 16.0, t.text_soft),
                    CONTROL_HEIGHT,
                ))
                .on_press(ImportMessage::Close)
                .height(CONTROL_HEIGHT)
                .padding([0, 14])
                .style(style::secondary_button)
                .boxed(),
            ]
            .align_y(Center)
            .width(Length::Fill)
            .boxed()
        };

        let file_line = row![
            icon(Icon::Upload, 14.0, t.text_faint),
            text(shorten(&dialog.file_name, 54))
                .size(12)
                .color(t.text_muted)
                .width(Length::Fill),
        ]
        .spacing(8)
        .align_y(Center)
        .width(Length::Fill);

        let content: Element<'_, ImportMessage> = match &dialog.phase {
            ImportPhase::Running => {
                let detail = match dialog.kind {
                    ImportKind::Browser => {
                        "Parsing folders, checking links, skipping duplicates, and saving new bookmarks."
                    }
                    ImportKind::Archive => {
                        "Reading bookmark records, merging changes, and restoring referenced images."
                    }
                };
                let progress_copy = column![
                    text(format!("Importing from {}", shorten(&dialog.file_name, 48)))
                        .size(14)
                        .font(bold())
                        .color(t.text),
                    text(detail).size(12).line_height(1.4).color(t.text_soft),
                ]
                .spacing(3)
                .width(Length::Fill);
                column![
                    row![spinner(22.0, t.accent), progress_copy]
                        .spacing(12)
                        .align_y(Center)
                        .width(Length::Fill),
                    container(
                        row![
                            icon(Icon::CircleAlert, 15.0, t.accent),
                            text("Navigation and editing are disabled until the import finishes.")
                                .size(12)
                                .line_height(1.4)
                                .color(t.text_soft)
                                .width(Length::Fill),
                        ]
                        .spacing(8)
                        .align_y(Center),
                    )
                    .padding([10, 12])
                    .width(Length::Fill)
                    .style(style::notice(t.accent.scale_alpha(0.10))),
                ]
                .spacing(16)
                .width(Length::Fill)
                .boxed()
            }
            ImportPhase::Done(Ok(ImportOutcome::Browser(summary))) => {
                let mut stats = column![].spacing(10).width(Length::Fill);
                stats = stats.push(stat_row(
                    "Imported",
                    summary.imported,
                    t.success,
                    t.text_faint,
                    t,
                ));
                stats = stats.push(stat_row(
                    "Duplicates skipped",
                    summary.duplicates(),
                    t.accent,
                    t.text_faint,
                    t,
                ));
                if summary.duplicates() > 0 {
                    stats = stats.push(
                        text(format!(
                            "{} already in your library · {} repeated in the file",
                            summary.duplicates_existing, summary.duplicates_in_file
                        ))
                        .size(11)
                        .color(t.text_muted)
                        .width(Length::Fill)
                        .boxed(),
                    );
                }
                let file_ignored = summary.unsupported.get("file").copied().unwrap_or(0);
                stats = stats.push(stat_row(
                    "file:// links ignored",
                    file_ignored,
                    t.accent,
                    t.text_faint,
                    t,
                ));
                for (scheme, count) in summary
                    .unsupported
                    .iter()
                    .filter(|(scheme, _)| scheme.as_str() != "file")
                {
                    stats = stats.push(stat_row(
                        &format!("{scheme}: links ignored"),
                        *count,
                        t.accent,
                        t.text_faint,
                        t,
                    ));
                }
                stats = stats.push(stat_row(
                    "Invalid or missing links",
                    summary.invalid,
                    t.danger,
                    t.text_faint,
                    t,
                ));
                column![
                    text("Import summary")
                        .size(13)
                        .font(bold())
                        .color(t.text_soft),
                    container(stats)
                        .padding(14)
                        .width(Length::Fill)
                        .style(style::panel),
                    import_footer("Done", t),
                ]
                .spacing(16)
                .width(Length::Fill)
                .boxed()
            }
            ImportPhase::Done(Ok(ImportOutcome::Archive(summary))) => archive_summary(summary, t),
            ImportPhase::Done(Err(error)) => column![
                container(
                    row![
                        icon(Icon::CircleAlert, 16.0, t.danger),
                        text(error.clone())
                            .size(12)
                            .line_height(1.4)
                            .color(t.danger)
                            .width(Length::Fill),
                    ]
                    .spacing(9)
                    .align_y(Center),
                )
                .padding([10, 12])
                .width(Length::Fill)
                .style(style::notice(t.danger.scale_alpha(0.12))),
                import_footer("Close", t),
            ]
            .spacing(16)
            .width(Length::Fill)
            .boxed(),
        };

        let body = column![header, file_line, content]
            .spacing(14)
            .width(Length::Fill);

        opaque(
            mouse_area(
                container(opaque(
                    container(body)
                        .width(MODAL_WIDTH)
                        .padding(24)
                        .style(style::modal_dialog),
                ))
                .width(Length::Fill)
                .height(Length::Fill)
                .center(Length::Fill)
                .style(style::modal_backdrop),
            )
            .on_press(ImportMessage::Close),
        )
        .capture_scroll(true)
        .boxed()
    }
}

fn archive_summary(
    summary: &ArchiveImportSummary,
    t: style::Tones,
) -> Element<'static, ImportMessage> {
    let mut stats = column![].spacing(10).width(Length::Fill);
    stats = stats.push(stat_row(
        "New bookmarks imported",
        summary.imported,
        t.success,
        t.text_faint,
        t,
    ));
    stats = stats.push(stat_row(
        "Bookmarks updated or merged",
        summary.updated,
        t.accent,
        t.text_faint,
        t,
    ));
    stats = stats.push(stat_row(
        "Already present unchanged",
        summary.unchanged,
        t.text_soft,
        t.text_faint,
        t,
    ));
    if summary.skipped_read_only > 0 {
        stats = stats.push(stat_row(
            "Read-only records skipped",
            summary.skipped_read_only,
            t.accent,
            t.text_faint,
            t,
        ));
    }
    stats = stats.push(stat_row(
        "Images added",
        summary.media_imported,
        t.success,
        t.text_faint,
        t,
    ));
    stats = stats.push(stat_row(
        "Images already present",
        summary.media_existing,
        t.accent,
        t.text_faint,
        t,
    ));
    let mut body = column![
        text("Import summary")
            .size(13)
            .font(bold())
            .color(t.text_soft),
        container(stats)
            .padding(14)
            .width(Length::Fill)
            .style(style::panel),
    ]
    .spacing(12)
    .width(Length::Fill);
    if summary.skipped_read_only > 0 {
        body = body.push(
            text("Newer-schema records were left untouched so a future bkmrk version can still read them.")
                .size(11)
                .line_height(1.4)
                .color(t.text_muted)
                .width(Length::Fill)
                .boxed(),
        );
    }
    body.push(import_footer("Done", t))
        .spacing(16)
        .width(Length::Fill)
        .boxed()
}

fn stat_row(
    label: &str,
    count: usize,
    positive_color: Color,
    zero_color: Color,
    t: style::Tones,
) -> Element<'static, ImportMessage> {
    let color = if count > 0 {
        positive_color
    } else {
        zero_color
    };
    row![
        text(label.to_string())
            .size(13)
            .color(t.text_soft)
            .width(Length::Fill),
        text(count.to_string()).size(14).font(bold()).color(color),
    ]
    .spacing(12)
    .align_y(Center)
    .width(Length::Fill)
    .boxed()
}

fn import_footer(label: &'static str, t: style::Tones) -> Element<'static, ImportMessage> {
    row![
        space::horizontal(),
        button(button_content(
            text(label).size(14).font(bold()).color(t.on_accent),
            CONTROL_HEIGHT,
        ))
        .on_press(ImportMessage::Close)
        .height(CONTROL_HEIGHT)
        .padding(pad(0.0, 14.0, 0.0, 14.0))
        .style(style::primary_button),
    ]
    .width(Length::Fill)
    .align_y(Center)
    .boxed()
}
