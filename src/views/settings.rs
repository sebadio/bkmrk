//! Settings view: themes, library folder switching, and starter clean-up.

use iced::widget::{
    button, column, container, mouse_area, opaque, pick_list, row, scrollable, slider, space, text,
    toggler,
};
use iced::{Center, Element, Font, Length, Right, Theme, Widget};

use crate::core::bookmark::Kind;
use crate::storage::{ImageFit, LogLevel, SidebarStyle};
use crate::style;
use crate::theme;
use crate::tokens;
use crate::update::{LibrarySwitchMessage, SettingsMessage};
use crate::views::{button_content, pad};
use crate::widgets::{ActionGrid, CollapsibleSection, Icon, collapsible, icon, spinner};
use crate::{App, CONTROL_HEIGHT, MODAL_WIDTH, bold, shorten};

impl App {
    pub(crate) fn settings_view(&self) -> Element<'_, SettingsMessage> {
        let t = self.tones();
        let starters = self
            .library
            .bookmarks
            .iter()
            .filter(|bookmark| bookmark.starter && !bookmark.is_read_only())
            .count();

        let back = button(
            text("Back to bookmarks")
                .size(13)
                .font(bold())
                .color(t.text),
        )
        .on_press(SettingsMessage::Close)
        .padding([8, 12])
        .style(style::secondary_button);

        let header = row![
            text("Settings").size(30).font(bold()).color(t.text),
            space::horizontal(),
            back,
        ]
        .align_y(Center)
        .width(Length::Fill);

        let mut theme_rows = column![].spacing(12).width(Length::Fill);
        for (row_index, chunk) in self.themes.chunks(3).enumerate() {
            let mut cards = row![].spacing(12).width(Length::Fill);
            for (column_index, candidate) in chunk.iter().enumerate() {
                let index = row_index * 3 + column_index;
                cards = cards.push(self.theme_card(index, candidate));
            }
            for _ in chunk.len()..3 {
                cards = cards.push(space().width(Length::Fill).boxed());
            }
            theme_rows = theme_rows.push(cards);
        }

        let theme_block = column![
            text("Theme").size(14).font(bold()).color(t.text),
            theme_rows,
        ]
        .spacing(12)
        .width(Length::Fill);

        let corner_radius_value = container(
            text(format!("{}", self.settings.corner_radius))
                .size(13)
                .font(bold())
                .color(t.text_soft),
        )
        .width(Length::Fixed(tokens::SETTING_VALUE_WIDTH))
        .align_x(Right)
        .boxed();

        let corner_radius_row = row![
            text("Corner radius").size(14).font(bold()).color(t.text),
            space::horizontal(),
            slider(
                0.0..=f32::from(tokens::MAX_CORNER_RADIUS),
                f32::from(self.settings.corner_radius),
                |value| SettingsMessage::SetCornerRadius(value.round() as u8),
            )
            .step(1)
            .width(Length::Fixed(tokens::SETTING_SLIDER_WIDTH))
            .style(style::slider_style),
            corner_radius_value,
        ]
        .spacing(12)
        .align_y(Center)
        .width(Length::Fill);

        let image_fit_picker = pick_list(Some(self.settings.image_fit), ImageFit::ALL, |fit| {
            fit.label().to_string()
        })
        .on_select(SettingsMessage::SetImageFit)
        .padding([9, 12])
        .text_size(13)
        .width(Length::Fixed(tokens::SETTING_PICKER_WIDTH))
        .style(style::picker)
        .menu_style(style::picker_menu);

        let image_fit_row = row![
            text("Image fit").size(14).font(bold()).color(t.text),
            space::horizontal(),
            image_fit_picker,
        ]
        .spacing(12)
        .align_y(Center)
        .width(Length::Fill);

        let toggle_rows = column![
            corner_radius_row,
            image_fit_row,
            toggle_row(
                "Detached sidebar",
                14.0,
                self.settings.sidebar_style == SidebarStyle::Detached,
                |detached| {
                    SettingsMessage::SetSidebarStyle(if detached {
                        SidebarStyle::Detached
                    } else {
                        SidebarStyle::Attached
                    })
                },
                t,
            ),
            toggle_row(
                "Automatic previews",
                14.0,
                self.settings.auto_previews,
                SettingsMessage::ToggleAutoPreviews,
                t,
            ),
            toggle_row(
                "Hide +18 in All bookmarks",
                14.0,
                self.settings.hide_restricted_in_all,
                SettingsMessage::ToggleHideRestricted,
                t,
            ),
        ]
        .spacing(12)
        .width(Length::Fill);

        let appearance_content = column![theme_block, toggle_rows]
            .spacing(20)
            .width(Length::Fill);

        let appearance_section = settings_box(
            collapsible(
                t,
                text("Appearance").size(18).font(bold()).color(t.text),
                self.section_open(CollapsibleSection::Appearance),
                SettingsMessage::ToggleSection(CollapsibleSection::Appearance),
                pad(4.0, 0.0, 4.0, 0.0),
                appearance_content,
            )
            .boxed(),
        );

        let update_section = settings_box(
            column![
                text("Updates").size(18).font(bold()).color(t.text),
                self.update_settings_body(),
            ]
            .spacing(12)
            .width(Length::Fill)
            .boxed(),
        );

        let log_level_picker = pick_list(Some(self.settings.log_level), LogLevel::ALL, |level| {
            level.label().to_string()
        })
        .on_select(SettingsMessage::SetLogLevel)
        .padding([9, 12])
        .text_size(13)
        .width(Length::Fixed(tokens::SETTING_PICKER_WIDTH))
        .style(style::picker)
        .menu_style(style::picker_menu);

        let logs_button = settings_action_button(
            "Open logs folder",
            Some(SettingsMessage::OpenLogsFolder),
            false,
            t,
        );

        let log_section = settings_box(
            column![
                row![
                    text("Logging").size(18).font(bold()).color(t.text),
                    space::horizontal(),
                    logs_button,
                ]
                .spacing(12)
                .align_y(Center)
                .width(Length::Fill),
                row![
                    text("Log level").size(14).font(bold()).color(t.text),
                    space::horizontal(),
                    log_level_picker,
                ]
                .spacing(12)
                .align_y(Center)
                .width(Length::Fill),
            ]
            .spacing(12)
            .width(Length::Fill)
            .boxed(),
        );

        let can_export = !self.exporting
            && !self.importing
            && !self.library_switching
            && self.import_dialog.is_none();
        let export_button = settings_action_button(
            if self.exporting {
                "Exporting"
            } else {
                "Export zip"
            },
            can_export.then_some(SettingsMessage::ExportLibrary),
            self.exporting,
            t,
        );

        let can_import = !self.importing
            && !self.exporting
            && !self.library_switching
            && self.import_dialog.is_none();
        let import_button = settings_action_button(
            if self.importing {
                "Importing"
            } else {
                "Import HTML"
            },
            can_import.then_some(SettingsMessage::ImportBookmarks),
            self.importing,
            t,
        );
        let archive_import_button = settings_action_button(
            if self.importing {
                "Importing"
            } else {
                "Import zip"
            },
            can_import.then_some(SettingsMessage::ImportArchive),
            self.importing,
            t,
        );
        let open_button = settings_action_button(
            "Open folder",
            Some(SettingsMessage::OpenLibraryFolder),
            false,
            t,
        );
        let change_button = settings_action_button(
            "Change folder",
            Some(SettingsMessage::PickLibraryFolder),
            false,
            t,
        );

        let library_actions = ActionGrid::new([
            (
                text("Folder").size(14).font(bold()).color(t.text).boxed(),
                vec![Some(open_button), Some(change_button)],
            ),
            (
                text("Browser bookmarks")
                    .size(14)
                    .font(bold())
                    .color(t.text)
                    .boxed(),
                vec![None, Some(import_button)],
            ),
            (
                text("Import/Export")
                    .size(14)
                    .font(bold())
                    .color(t.text)
                    .boxed(),
                vec![Some(archive_import_button), Some(export_button)],
            ),
        ])
        .row_spacing(12.0)
        .column_spacing(8.0)
        .label_spacing(12.0);

        let mut library_body = column![
            text("Library").size(18).font(bold()).color(t.text),
            library_actions,
        ]
        .spacing(12)
        .width(Length::Fill);

        if let Some(notice) = self.notice_for_settings() {
            let is_error = notice.is_error();
            let color = if is_error { t.danger } else { t.success };
            library_body = library_body.push(
                container(
                    text(notice.message().to_string())
                        .size(12)
                        .font(bold())
                        .color(color)
                        .width(Length::Fill),
                )
                .padding([8, 10])
                .width(Length::Fill)
                .style(style::notice(color.scale_alpha(0.12)))
                .boxed(),
            );
        }

        let library_section = settings_box(library_body.boxed());

        let starter_section = settings_box(
            row![
                text("Starter bookmarks")
                    .size(18)
                    .font(bold())
                    .color(t.text),
                space::horizontal(),
                button(
                    text(format!(
                        "Move {starters} sample {} to Trash",
                        if starters == 1 {
                            "bookmark"
                        } else {
                            "bookmarks"
                        }
                    ))
                    .size(13)
                    .font(bold())
                    .color(t.danger),
                )
                .on_press(SettingsMessage::RemoveStarterBookmarks)
                .padding([9, 14])
                .style(style::danger_action_button),
            ]
            .spacing(12)
            .align_y(Center)
            .width(Length::Fill)
            .boxed(),
        );

        let mut sections = column![update_section, appearance_section, library_section]
            .spacing(16)
            .width(Length::Fill);
        if starters > 0 {
            sections = sections.push(starter_section);
        }
        sections = sections.push(log_section);
        let body = scrollable(
            container(sections)
                .padding(pad(0.0, 4.0, 24.0, 2.0))
                .width(Length::Fill),
        )
        .height(Length::Fill)
        .width(Length::Fill)
        .direction(style::scroll_direction())
        .style(style::scrollable_style);

        container(
            column![header, body]
                .spacing(16)
                .width(Length::Fill)
                .height(Length::Fill),
        )
        .width(Length::Fill)
        .height(Length::Fill)
        .padding(pad(24.0, 28.0, 0.0, 28.0))
        .boxed()
    }

    fn update_settings_body(&self) -> Element<'_, SettingsMessage> {
        use crate::update::{UpdateState, UpdateSupport};

        let t = self.tones();
        if self.update_support != UpdateSupport::Supported {
            return text("This version of the app does not support automatic updates")
                .size(13)
                .color(t.text_soft)
                .width(Length::Fill)
                .boxed();
        }

        let toggle = toggle_row(
            "Check for updates automatically",
            14.0,
            self.settings.check_for_updates,
            SettingsMessage::ToggleUpdateChecks,
            t,
        );

        let body = column![toggle].spacing(12).width(Length::Fill);

        if !self.settings.check_for_updates
            && !matches!(
                self.update_state,
                UpdateState::Installing { .. } | UpdateState::Installed { .. }
            )
        {
            return body.boxed();
        }

        let second_button = |label: &'static str, message: SettingsMessage, primary: bool| {
            let color = if primary { t.on_accent } else { t.text };
            let button = button(text(label).size(13).font(bold()).color(color))
                .on_press(message)
                .padding([9, 14]);
            if primary {
                button.style(style::primary_button).boxed()
            } else {
                button.style(style::secondary_button).boxed()
            }
        };

        let status: Element<'_, SettingsMessage> = match &self.update_state {
            UpdateState::Idle => row![
                space::horizontal(),
                second_button("Check now", SettingsMessage::CheckForUpdates, false),
            ]
            .width(Length::Fill)
            .boxed(),
            UpdateState::Checking => row![
                spinner(16.0, t.accent),
                status_text("Checking for updates…", t)
            ]
            .spacing(9)
            .align_y(Center)
            .width(Length::Fill)
            .boxed(),
            UpdateState::UpToDate => row![
                status_text("bkmrk is up to date.", t),
                space::horizontal(),
                second_button("Check again", SettingsMessage::CheckForUpdates, false),
            ]
            .spacing(12)
            .align_y(Center)
            .width(Length::Fill)
            .boxed(),
            UpdateState::Available { version, error } => {
                let mut column = column![
                    row![
                        status_text(&format!("bkmrk {version} is available."), t),
                        space::horizontal(),
                        second_button("Install update", SettingsMessage::InstallUpdate, true),
                    ]
                    .spacing(12)
                    .align_y(Center)
                    .width(Length::Fill)
                ]
                .spacing(8)
                .width(Length::Fill);
                if let Some(error) = error {
                    column = column.push(error_text(error, t));
                }
                column.boxed()
            }
            UpdateState::Installing { version } => row![
                spinner(16.0, t.accent),
                status_text(&format!("Installing bkmrk {version}…"), t),
            ]
            .spacing(12)
            .align_y(Center)
            .width(Length::Fill)
            .boxed(),
            UpdateState::Installed { version, error } => {
                let mut column = column![
                    row![
                        status_text(&format!("bkmrk {version} was installed."), t),
                        space::horizontal(),
                        second_button("Restart to apply", SettingsMessage::RestartToApply, true,),
                    ]
                    .spacing(12)
                    .align_y(Center)
                    .width(Length::Fill)
                ]
                .spacing(8)
                .width(Length::Fill);
                if let Some(error) = error {
                    column = column.push(error_text(error, t));
                }
                column.boxed()
            }
            UpdateState::CheckFailed(message) => row![
                status_text(message, t),
                space::horizontal(),
                second_button("Try again", SettingsMessage::CheckForUpdates, false),
            ]
            .spacing(12)
            .align_y(Center)
            .width(Length::Fill)
            .boxed(),
        };

        body.push(status).boxed()
    }

    pub(crate) fn theme_card<'a>(
        &'a self,
        index: usize,
        candidate: &'a Theme,
    ) -> Element<'a, SettingsMessage> {
        let t = self.tones();
        let selected = index == self.theme_index;
        let preview = style::Tones::from_theme(candidate);
        let label = theme::name(candidate);
        let mark: Element<'a, SettingsMessage> = if selected {
            icon(Icon::Check, 14.0, t.accent)
        } else {
            space().width(0).boxed()
        };

        let swatches = row![
            container(space())
                .width(15)
                .height(15)
                .style(style::swatch(preview.bg)),
            container(space())
                .width(15)
                .height(15)
                .style(style::swatch(preview.bg_panel)),
            container(space())
                .width(15)
                .height(15)
                .style(style::swatch(preview.accent)),
            container(space())
                .width(15)
                .height(15)
                .style(style::swatch(preview.kind_accent(Kind::Manga))),
        ]
        .spacing(4);

        button(
            column![
                row![
                    text(shorten(&label, 24))
                        .size(13)
                        .font(if selected { bold() } else { Font::default() })
                        .color(t.text),
                    space::horizontal(),
                    mark,
                ]
                .align_y(Center)
                .width(Length::Fill),
                swatches,
            ]
            .spacing(8)
            .width(Length::Fill),
        )
        .on_press(SettingsMessage::SetTheme(index))
        .width(Length::Fill)
        .padding([10, 12])
        .style(style::theme_card(selected))
        .boxed()
    }

    pub(crate) fn library_switch_modal(&self) -> Element<'_, LibrarySwitchMessage> {
        let t = self.tones();
        let Some(target) = &self.library_switch else {
            return space().boxed();
        };
        let body = column![
            row![
                text("Library folder already in use")
                    .size(20)
                    .font(bold())
                    .color(t.text),
                space::horizontal(),
                button(button_content(
                    icon(Icon::X, 16.0, t.text_soft),
                    CONTROL_HEIGHT,
                ))
                .on_press(LibrarySwitchMessage::Cancel)
                .height(CONTROL_HEIGHT)
                .padding([0, 14])
                .style(style::secondary_button),
            ]
            .align_y(Center)
            .width(Length::Fill),
            text(format!(
                "{} already contains a bkmrk library.",
                target.display()
            ))
            .size(13)
            .line_height(1.35)
            .color(t.text_soft)
            .width(Length::Fill),
            text("Open existing switches to that library and leaves your current folder untouched. Move current library here merges your bookmarks into the target without replacing its items, then switches. Both folders stay on disk.")
                .size(12)
                .line_height(1.45)
                .color(t.text_muted)
                .width(Length::Fill),
            row![
                space::horizontal(),
                button(button_content(
                    text("Cancel").size(14).color(t.text),
                    CONTROL_HEIGHT,
                ))
                .on_press(LibrarySwitchMessage::Cancel)
                .height(CONTROL_HEIGHT)
                .padding([0, 14])
                .style(style::secondary_button),
                button(button_content(
                    text("Open existing").size(14).color(t.text),
                    CONTROL_HEIGHT,
                ))
                .on_press(LibrarySwitchMessage::OpenExisting)
                .height(CONTROL_HEIGHT)
                .padding([0, 14])
                .style(style::secondary_button),
                button(button_content(
                    text("Move current library here").size(14).font(bold()).color(t.on_accent),
                    CONTROL_HEIGHT,
                ))
                .on_press(LibrarySwitchMessage::MoveHere)
                .height(CONTROL_HEIGHT)
                .padding([0, 14])
                .style(style::primary_button),
            ]
            .spacing(10)
            .align_y(Center)
            .width(Length::Fill),
        ]
        .spacing(16)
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
            .on_press(LibrarySwitchMessage::Cancel),
        )
        .capture_scroll(true)
        .boxed()
    }
}

fn settings_box<'a>(content: Element<'a, SettingsMessage>) -> Element<'a, SettingsMessage> {
    container(content)
        .padding(18)
        .width(Length::Fill)
        .style(style::panel)
        .boxed()
}

fn toggle_row<'a>(
    label: &'a str,
    size: f32,
    value: bool,
    on_toggle: impl Fn(bool) -> SettingsMessage + 'a,
    t: style::Tones,
) -> Element<'a, SettingsMessage> {
    row![
        text(label).size(size).font(bold()).color(t.text),
        space::horizontal(),
        toggler(value)
            .on_toggle(on_toggle)
            .size(22.0)
            .text_size(13.0)
            .spacing(10.0)
            .style(style::toggler_style),
    ]
    .spacing(12)
    .align_y(Center)
    .width(Length::Fill)
    .boxed()
}

fn settings_action_button<'a>(
    label: &'a str,
    message: Option<SettingsMessage>,
    loading: bool,
    t: style::Tones,
) -> Element<'a, SettingsMessage> {
    let color = if message.is_some() {
        t.text
    } else {
        t.text_faint
    };
    let content: Element<'a, SettingsMessage> = if loading {
        row![
            spinner(14.0, t.text_faint),
            text(label).size(13).font(bold()).color(color),
        ]
        .spacing(8)
        .align_y(Center)
        .boxed()
    } else {
        text(label).size(13).font(bold()).color(color).boxed()
    };
    let content = container(content).align_x(Center).align_y(Center).boxed();
    button(content)
        .on_press_maybe(message)
        .padding([9, 14])
        .style(style::secondary_button)
        .boxed()
}

fn status_text(value: &str, t: style::Tones) -> Element<'static, SettingsMessage> {
    text(value.to_string())
        .size(12)
        .font(bold())
        .color(t.text)
        .boxed()
}

fn error_text(value: &str, t: style::Tones) -> Element<'static, SettingsMessage> {
    text(value.to_string())
        .size(12)
        .line_height(1.4)
        .color(t.danger)
        .width(Length::Fill)
        .boxed()
}
