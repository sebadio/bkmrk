//! Settings view: themes, library folder switching, and starter clean-up.

use iced::widget::{
    button, column, container, mouse_area, opaque, pick_list, row, scrollable, space, text, toggler,
};
use iced::{Center, Element, Font, Length, Theme, Widget};

use crate::core::bookmark::Kind;
use crate::storage::{LogLevel, SidebarStyle};
use crate::style;
use crate::theme;
use crate::update::{LibrarySwitchMessage, SettingsMessage};
use crate::views::{button_content, pad};
use crate::widgets::{CollapsibleSection, Icon, collapsible, icon, spinner};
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
            row![
                icon(Icon::ArrowLeft, 14.0, t.text_soft),
                text("Back to bookmarks")
                    .size(12)
                    .font(bold())
                    .color(t.text_soft),
            ]
            .spacing(6)
            .align_y(Center),
        )
        .on_press(SettingsMessage::Close)
        .padding([8, 12])
        .style(style::secondary_button);

        let header = row![
            column![
                text("Settings").size(30).font(bold()).color(t.text),
                text(
                    "Appearance, previews, visibility, updates, logging, and library housekeeping."
                )
                .size(13)
                .color(t.text_muted),
            ]
            .spacing(3),
            space::horizontal(),
            back,
        ]
        .align_y(Center)
        .width(Length::Fill);

        let mut theme_rows = column![].spacing(10).width(Length::Fill);
        for (row_index, chunk) in self.themes.chunks(3).enumerate() {
            let mut cards = row![].spacing(10).width(Length::Fill);
            for (column_index, candidate) in chunk.iter().enumerate() {
                let index = row_index * 3 + column_index;
                cards = cards.push(self.theme_card(index, candidate));
            }
            for _ in chunk.len()..3 {
                cards = cards.push(space().width(Length::Fill).boxed());
            }
            theme_rows = theme_rows.push(cards);
        }

        let theme_header = row![
            icon(Icon::Swatch, 16.0, t.accent),
            column![
                text("Theme").size(16).font(bold()).color(t.text),
                text("Switch between iced's built-in themes or bkmrk's midnight palette.")
                    .size(12)
                    .color(t.text_muted),
            ]
            .spacing(2),
            space::horizontal(),
            text(format!("{} themes", self.themes.len()))
                .size(11)
                .color(t.text_faint),
        ]
        .spacing(10)
        .align_y(Center)
        .width(Length::Fill);

        let theme_block = column![theme_header, theme_rows]
            .spacing(10)
            .width(Length::Fill);

        let shape_block = column![
            row![
                icon(Icon::LayoutGrid, 16.0, t.accent),
                column![
                    text("Shape").size(16).font(bold()).color(t.text),
                    text("Personalize the corner style of panels, cards, and controls.")
                        .size(12)
                        .color(t.text_muted),
                ]
                .spacing(2),
                space::horizontal(),
                text(if self.settings.rounded_corners {
                    "Rounded"
                } else {
                    "Rectangle"
                })
                .size(12)
                .font(bold())
                .color(t.text_soft),
                toggler(self.settings.rounded_corners)
                    .on_toggle(SettingsMessage::ToggleRoundedCorners)
                    .size(22.0)
                    .text_size(13.0)
                    .spacing(10.0)
                    .style(style::toggler_style),
            ]
            .spacing(10)
            .align_y(Center)
            .width(Length::Fill),
            text(if self.settings.rounded_corners {
                "Rounded corners are on, using bkmrk's default soft shapes across the interface."
            } else {
                "Rounded corners are off. Panels, cards, media, and controls use sharp rectangles while keeping the same spacing and colors."
            })
            .size(12)
            .line_height(1.4)
            .color(t.text_soft)
            .width(Length::Fill),
        ]
        .spacing(10)
        .width(Length::Fill);

        let sidebar_block = column![
            row![
                icon(Icon::PanelClose, 16.0, t.accent),
                column![
                    text("Sidebar").size(16).font(bold()).color(t.text),
                    text("Personalize how the sidebar sits in the window.")
                        .size(12)
                        .color(t.text_muted),
                ]
                .spacing(2),
                space::horizontal(),
                text(match self.settings.sidebar_style {
                    SidebarStyle::Attached => "Attached",
                    SidebarStyle::Detached => "Detached",
                })
                .size(12)
                .font(bold())
                .color(t.text_soft),
                toggler(self.settings.sidebar_style == SidebarStyle::Detached)
                    .on_toggle(|detached| {
                        SettingsMessage::SetSidebarStyle(if detached {
                            SidebarStyle::Detached
                        } else {
                            SidebarStyle::Attached
                        })
                    })
                    .size(22.0)
                    .text_size(13.0)
                    .spacing(10.0)
                    .style(style::toggler_style),
            ]
            .spacing(10)
            .align_y(Center)
            .width(Length::Fill),
            text(match self.settings.sidebar_style {
                SidebarStyle::Attached => "The sidebar is attached to the window edges, using the full sidebar column.",
                SidebarStyle::Detached => "The sidebar floats as an inset raised panel with all borders visible and a shadow, while keeping the same footprint.",
            })
            .size(12)
            .line_height(1.4)
            .color(t.text_soft)
            .width(Length::Fill),
        ]
        .spacing(10)
        .width(Length::Fill);

        let appearance_header = row![
            icon(Icon::Palette, 18.0, t.accent),
            column![
                text("Appearance").size(18).font(bold()).color(t.text),
                text("Theme, corner shape, and sidebar style.")
                    .size(12)
                    .color(t.text_muted),
            ]
            .spacing(3),
        ]
        .spacing(10)
        .align_y(Center)
        .width(Length::Fill);

        let appearance_content = column![theme_block, shape_block, sidebar_block]
            .spacing(18)
            .width(Length::Fill);

        let appearance_section = container(collapsible(
            t,
            appearance_header,
            self.section_open(CollapsibleSection::Appearance),
            SettingsMessage::ToggleSection(CollapsibleSection::Appearance),
            pad(5.0, 10.0, 5.0, 10.0),
            appearance_content,
        ))
        .padding(18)
        .width(Length::Fill)
        .style(style::panel);

        let preview_section = container(
            column![
                row![
                    icon(Icon::Image, 18.0, t.accent),
                    column![
                        text("Previews").size(18).font(bold()).color(t.text),
                        text("Background metadata enrichment and remote preview images.")
                            .size(12)
                            .color(t.text_muted),
                    ]
                    .spacing(3),
                    space::horizontal(),
                    text("Automatic previews")
                        .size(12)
                        .font(bold())
                        .color(t.text_soft),
                    toggler(self.settings.auto_previews)
                        .on_toggle(SettingsMessage::ToggleAutoPreviews)
                        .size(22.0)
                        .text_size(13.0)
                        .spacing(10.0)
                        .style(style::toggler_style),
                ]
                .spacing(10)
                .align_y(Center)
                .width(Length::Fill),
                text(if self.settings.auto_previews {
                    "Automatic previews are on. bkmrk fetches page metadata and remote preview images in the background when bookmarks are added, edited, or loaded. Local images and cached previews still work offline."
                } else {
                    "Automatic previews are off. Background metadata enrichment and remote image downloads are paused. Local images and already-cached previews still appear; use Refresh preview in the Edit bookmark modal to fetch a fresh preview on demand."
                })
                .size(12)
                .line_height(1.4)
                .color(t.text_soft)
                .width(Length::Fill),
            ]
            .spacing(12)
            .width(Length::Fill),
        )
        .padding(18)
        .width(Length::Fill)
        .style(style::panel);

        let content_section = container(
            column![
                row![
                    icon(Icon::Eye, 18.0, t.accent),
                    column![
                        text("Content visibility").size(18).font(bold()).color(t.text),
                        text("Control which bookmarks appear in the default view.")
                            .size(12)
                            .color(t.text_muted),
                    ]
                    .spacing(3),
                    space::horizontal(),
                    text("Hide +18 in All bookmarks")
                        .size(12)
                        .font(bold())
                        .color(t.text_soft),
                    toggler(self.settings.hide_restricted_in_all)
                        .on_toggle(SettingsMessage::ToggleHideRestricted)
                        .size(22.0)
                        .text_size(13.0)
                        .spacing(10.0)
                        .style(style::toggler_style),
                ]
                .spacing(10)
                .align_y(Center)
                .width(Length::Fill),
                text(if self.settings.hide_restricted_in_all {
                    "Bookmarks tagged +18 or 18+ are hidden from All bookmarks. They still appear in Favorites, type views, and tag views, and searching for +18 shows them again."
                } else {
                    "Bookmarks tagged +18 or 18+ stay visible in All bookmarks behind their hover-to-reveal cover."
                })
                .size(12)
                .line_height(1.4)
                .color(t.text_soft)
                .width(Length::Fill),
            ]
            .spacing(12)
            .width(Length::Fill),
        )
        .padding(18)
        .width(Length::Fill)
        .style(style::panel);

        let update_section = container(
            column![
                row![
                    icon(Icon::RotateCcw, 18.0, t.accent),
                    column![
                        text("Updates").size(18).font(bold()).color(t.text),
                        text("Check GitHub releases and install signed updates.")
                            .size(12)
                            .color(t.text_muted),
                    ]
                    .spacing(3),
                ]
                .spacing(10)
                .align_y(Center)
                .width(Length::Fill),
                self.update_settings_body(),
            ]
            .spacing(12)
            .width(Length::Fill),
        )
        .padding(18)
        .width(Length::Fill)
        .style(style::panel);

        let log_level_picker = pick_list(Some(self.settings.log_level), LogLevel::ALL, |level| {
            level.label().to_string()
        })
        .on_select(SettingsMessage::SetLogLevel)
        .padding([9, 12])
        .text_size(13)
        .width(Length::Fixed(180.0))
        .style(style::picker)
        .menu_style(style::picker_menu);

        let log_level_description = match self.settings.log_level {
            LogLevel::Error => "Only errors are written to the log.",
            LogLevel::Warn => "Warnings and errors are written; routine actions are omitted.",
            LogLevel::Info => {
                "Default: app opens and closes, library actions, imports and exports, updates, cleanup summaries, and warnings or errors are written."
            }
            LogLevel::Debug => {
                "Info entries plus debug-level diagnostics from bkmrk and its libraries."
            }
            LogLevel::Trace => {
                "Most verbose: includes trace-level diagnostics from bkmrk and its libraries and may produce large log files."
            }
        };

        let log_section = container(
            column![
                row![
                    icon(Icon::FileText, 18.0, t.accent),
                    column![
                        text("Logging").size(18).font(bold()).color(t.text),
                        text("Choose how much diagnostic detail bkmrk writes to local log files.")
                            .size(12)
                            .color(t.text_muted),
                    ]
                    .spacing(3),
                ]
                .spacing(10)
                .align_y(Center)
                .width(Length::Fill),
                row![
                    text("Log level")
                        .size(12)
                        .font(bold())
                        .color(t.text_soft),
                    space::horizontal(),
                    log_level_picker,
                ]
                .spacing(10)
                .align_y(Center)
                .width(Length::Fill),
                text(log_level_description)
                    .size(12)
                    .line_height(1.4)
                    .color(t.text_soft)
                    .width(Length::Fill),
                row![
                    icon(Icon::HardDrive, 14.0, t.text_soft),
                    text(format!(
                        "{} — daily files kept for 7 days; changes apply immediately and stay on this device.",
                        self.paths.cache_dir.display()
                    ))
                    .size(12)
                    .color(t.text_soft)
                    .width(Length::Fill),
                ]
                .spacing(8)
                .align_y(Center)
                .width(Length::Fill),
            ]
            .spacing(12)
            .width(Length::Fill),
        )
        .padding(18)
        .width(Length::Fill)
        .style(style::panel);

        let can_export = !self.exporting
            && !self.importing
            && !self.library_switching
            && self.import_dialog.is_none();
        let export_icon: Element<'_, SettingsMessage> = if self.exporting {
            spinner(14.0, t.text_faint).boxed()
        } else {
            icon(
                Icon::Download,
                14.0,
                if can_export { t.accent } else { t.text_faint },
            )
        };
        let export_color = if self.exporting || !can_export {
            t.text_faint
        } else {
            t.accent
        };
        let export_button = button(
            row![
                export_icon,
                text(if self.exporting {
                    "Exporting…"
                } else {
                    "Export zip…"
                })
                .size(13)
                .font(bold())
                .color(export_color),
            ]
            .spacing(7)
            .align_y(Center),
        )
        .on_press_maybe(can_export.then_some(SettingsMessage::ExportLibrary))
        .padding([9, 14])
        .style(style::secondary_button);

        let can_import = !self.importing
            && !self.exporting
            && !self.library_switching
            && self.import_dialog.is_none();
        let import_icon: Element<'_, SettingsMessage> = if self.importing {
            spinner(14.0, t.text_faint).boxed()
        } else {
            icon(
                Icon::Upload,
                14.0,
                if can_import { t.accent } else { t.text_faint },
            )
        };
        let import_color = if self.importing || !can_import {
            t.text_faint
        } else {
            t.accent
        };
        let import_button = button(
            row![
                import_icon,
                text(if self.importing {
                    "Importing…"
                } else {
                    "Import HTML…"
                })
                .size(13)
                .font(bold())
                .color(import_color),
            ]
            .spacing(7)
            .align_y(Center),
        )
        .on_press_maybe(can_import.then_some(SettingsMessage::ImportBookmarks))
        .padding([9, 14])
        .style(style::secondary_button);

        let archive_import_icon: Element<'_, SettingsMessage> = if self.importing {
            spinner(14.0, t.text_faint).boxed()
        } else {
            icon(
                Icon::Upload,
                14.0,
                if can_import { t.accent } else { t.text_faint },
            )
        };
        let archive_import_button = button(
            row![
                archive_import_icon,
                text(if self.importing {
                    "Importing…"
                } else {
                    "Import zip…"
                })
                .size(13)
                .font(bold())
                .color(import_color),
            ]
            .spacing(7)
            .align_y(Center),
        )
        .on_press_maybe(can_import.then_some(SettingsMessage::ImportArchive))
        .padding([9, 14])
        .style(style::secondary_button);

        let import_section = container(
            column![
                row![
                    icon(Icon::Upload, 18.0, t.accent),
                    column![
                        text("Browser bookmarks").size(18).font(bold()).color(t.text),
                        text("Import a Chrome, Chromium, Brave, Edge, or Firefox HTML export.")
                            .size(12)
                            .color(t.text_muted),
                    ]
                    .spacing(3),
                ]
                .spacing(10)
                .align_y(Center)
                .width(Length::Fill),
                text("Choose a Netscape-format bookmark HTML file to add its links to this library. Folder paths become tags, existing titles are kept, and every link uses the same validation and tracking-parameter removal as Add bookmark. Links already in the library, repeated links in the file, unsupported schemes such as file://, and invalid links are skipped and counted. A progress dialog blocks navigation until the import finishes, then shows a detailed summary.")
                    .size(12)
                    .line_height(1.4)
                    .color(t.text_soft)
                    .width(Length::Fill),
                row![import_button]
                    .width(Length::Fill)
                    .align_y(Center)
                    .boxed(),
            ]
            .spacing(12)
            .width(Length::Fill),
        )
        .padding(18)
        .width(Length::Fill)
        .style(style::panel);

        let mut folder_body = column![
            text(
                "Your bookmark records, Trash, and local images live in this folder — the unit to sync with Syncthing. Settings, device state, and image caches stay on this device."
            )
            .size(12)
            .line_height(1.4)
            .color(t.text_muted),
            row![
                icon(Icon::HardDrive, 14.0, t.text_soft),
                text(self.paths.library.display().to_string())
                    .size(12)
                    .color(t.text_soft)
                    .width(Length::Fill),
            ]
            .spacing(8)
            .align_y(Center)
            .width(Length::Fill),
            row![
                button(
                    row![
                        icon(Icon::ExternalLink, 14.0, t.accent),
                        text("Open folder").size(13).font(bold()).color(t.accent),
                    ]
                    .spacing(7)
                    .align_y(Center),
                )
                .on_press(SettingsMessage::OpenLibraryFolder)
                .padding([9, 14])
                .style(style::secondary_button),
                button(
                    row![
                        icon(Icon::HardDrive, 14.0, t.accent),
                        text("Change folder…").size(13).font(bold()).color(t.accent),
                    ]
                    .spacing(7)
                    .align_y(Center),
                )
                .on_press(SettingsMessage::PickLibraryFolder)
                .padding([9, 14])
                .style(style::secondary_button),
                archive_import_button,
                export_button,
            ]
            .spacing(12)
            .align_y(Center)
            .boxed(),
            text(
                "Opening or moving into an existing library asks first. Export zip creates a backup of every active bookmark record and its local images; Import zip merges active records and referenced images from a bkmrk export archive. Trash, conflict copies, caches, and settings are not included."
            )
            .size(11)
            .line_height(1.4)
            .color(t.text_faint),
        ]
        .spacing(12)
        .width(Length::Fill);

        if let Some(notice) = self.notice_for_settings() {
            let is_error = notice.is_error();
            let color = if is_error { t.danger } else { t.success };
            folder_body = folder_body.push(
                container(
                    row![
                        icon(
                            if is_error {
                                Icon::CircleAlert
                            } else {
                                Icon::CircleCheck
                            },
                            14.0,
                            color,
                        ),
                        text(notice.message().to_string())
                            .size(12)
                            .font(bold())
                            .color(color),
                    ]
                    .spacing(7)
                    .align_y(Center),
                )
                .padding([8, 10])
                .width(Length::Fill)
                .style(style::notice(color.scale_alpha(0.12)))
                .boxed(),
            );
        }

        let folder_section = container(
            column![
                row![
                    icon(Icon::HardDrive, 18.0, t.accent),
                    column![
                        text("Library folder").size(18).font(bold()).color(t.text),
                        text("Synced with Syncthing; caches and settings stay device-local.")
                            .size(12)
                            .color(t.text_muted),
                    ]
                    .spacing(3),
                ]
                .spacing(10)
                .align_y(Center)
                .width(Length::Fill),
                folder_body,
            ]
            .spacing(12)
            .width(Length::Fill),
        )
        .padding(18)
        .width(Length::Fill)
        .style(style::panel);

        let starter_section = container(
            row![
                icon(Icon::Sparkles, 18.0, t.accent),
                text("Starter bookmarks")
                    .size(18)
                    .font(bold())
                    .color(t.text),
                space::horizontal(),
                button(
                    row![
                        icon(Icon::Trash, 14.0, t.danger),
                        text(format!(
                            "Remove {starters} sample {}",
                            if starters == 1 {
                                "bookmark"
                            } else {
                                "bookmarks"
                            }
                        ))
                        .size(13)
                        .font(bold())
                        .color(t.danger),
                    ]
                    .spacing(7)
                    .align_y(Center),
                )
                .on_press(SettingsMessage::RemoveStarterBookmarks)
                .padding([9, 14])
                .style(style::danger_action_button),
            ]
            .spacing(10)
            .align_y(Center)
            .width(Length::Fill),
        )
        .padding(18)
        .width(Length::Fill)
        .style(style::panel)
        .boxed();

        let mut sections = column![
            update_section,
            log_section,
            appearance_section,
            preview_section,
            content_section,
            import_section,
            folder_section
        ]
        .spacing(16)
        .width(Length::Fill);
        if starters > 0 {
            sections = sections.push(starter_section);
        }
        let body = scrollable(
            sections
                .padding(pad(0.0, 4.0, 24.0, 2.0))
                .width(Length::Fill),
        )
        .height(Length::Fill)
        .width(Length::Fill)
        .direction(style::scroll_direction())
        .style(style::scrollable_style);

        container(
            column![header, space().height(4), body]
                .spacing(14)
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
            return text(self.update_support.reason())
                .size(12)
                .line_height(1.4)
                .color(t.text_soft)
                .width(Length::Fill)
                .boxed();
        }

        let toggle = row![
            text("Check for updates automatically")
                .size(12)
                .font(bold())
                .color(t.text_soft),
            space::horizontal(),
            toggler(self.settings.check_for_updates)
                .on_toggle(SettingsMessage::ToggleUpdateChecks)
                .size(22.0)
                .text_size(13.0)
                .spacing(10.0)
                .style(style::toggler_style),
        ]
        .spacing(10)
        .align_y(Center)
        .width(Length::Fill);

        let mut body = column![
            text("bkmrk checks GitHub releases when it starts. Nothing is downloaded or installed until you choose to install an update.")
                .size(12)
                .line_height(1.4)
                .color(t.text_soft)
                .width(Length::Fill),
            toggle,
        ]
        .spacing(12)
        .width(Length::Fill);

        if !self.settings.check_for_updates
            && !matches!(
                self.update_state,
                UpdateState::Installing { .. } | UpdateState::Installed { .. }
            )
        {
            body = body.push(
                text("Update checks are off. Turn them on to check GitHub for a newer release.")
                    .size(12)
                    .line_height(1.4)
                    .color(t.text_soft)
                    .width(Length::Fill)
                    .boxed(),
            );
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
                icon(Icon::CircleCheck, 14.0, t.success),
                status_text("bkmrk is up to date.", t),
                space::horizontal(),
                second_button("Check again", SettingsMessage::CheckForUpdates, false),
            ]
            .spacing(9)
            .align_y(Center)
            .width(Length::Fill)
            .boxed(),
            UpdateState::Available { version, error } => {
                let mut column = column![
                    row![
                        icon(Icon::CircleAlert, 14.0, t.accent),
                        status_text(&format!("bkmrk {version} is available."), t),
                        space::horizontal(),
                        second_button("Install update", SettingsMessage::InstallUpdate, true),
                    ]
                    .spacing(9)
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
            .spacing(9)
            .align_y(Center)
            .width(Length::Fill)
            .boxed(),
            UpdateState::Installed { version, error } => {
                let mut column = column![
                    row![
                        icon(Icon::CircleCheck, 14.0, t.success),
                        status_text(&format!("bkmrk {version} was installed."), t),
                        space::horizontal(),
                        second_button("Restart to apply", SettingsMessage::RestartToApply, true,),
                    ]
                    .spacing(9)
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
                icon(Icon::CircleAlert, 14.0, t.danger),
                status_text(message, t),
                space::horizontal(),
                second_button("Try again", SettingsMessage::CheckForUpdates, false),
            ]
            .spacing(9)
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
