//! Sidebar navigation, brand header, and footer status.

use iced::widget::tooltip::Position as TooltipPosition;
use iced::widget::{button, column, container, row, scrollable, space, text, tooltip};
use iced::{Center, Color, Element, Font, Length, Padding, Widget};

use crate::core::bookmark::{Kind, is_restricted_tag};
use crate::core::query::{View, tag_counts};
use crate::storage::SidebarStyle;
use crate::style;
use crate::views::{pad, tooltip_box};
use crate::widgets::{CollapsibleSection, Icon, collapsible, icon, kind_icon};
use crate::{App, Message, SIDEBAR_COLLAPSED_WIDTH, SIDEBAR_WIDTH, bold, shorten};

impl App {
    pub(crate) fn sidebar(&self) -> Element<'_, Message> {
        let t = self.tones();
        let collapsed = self.sidebar_collapsed;
        let on_library = !self.show_settings;
        let total = self.library.bookmarks.len();
        let all_total = if self.settings.hide_restricted_in_all {
            self.library
                .bookmarks
                .iter()
                .filter(|bookmark| !bookmark.tags.iter().any(|tag| is_restricted_tag(tag)))
                .count()
        } else {
            total
        };
        let favorites = self
            .library
            .bookmarks
            .iter()
            .filter(|bookmark| bookmark.favorite)
            .count();
        let trash_count = self.trash.len();
        let active_tag = match &self.view {
            View::Tag(tag) if on_library && !self.trash_open => Some(tag.as_str()),
            _ => None,
        };

        let mut nav = column![].spacing(4).width(Length::Fill);
        if collapsed {
            nav = nav.push(nav_item_collapsed(
                t,
                String::from("All bookmarks"),
                Icon::LayoutGrid,
                Some(all_total),
                t.accent,
                on_library && !self.trash_open && matches!(self.view, View::All),
                Message::SelectView(View::All),
            ));
            nav = nav.push(nav_item_collapsed(
                t,
                String::from("Favorites"),
                Icon::Star,
                Some(favorites),
                t.star,
                on_library && !self.trash_open && matches!(self.view, View::Favorites),
                Message::SelectView(View::Favorites),
            ));
            nav = nav.push(nav_item_collapsed(
                t,
                String::from("Trash"),
                Icon::Trash,
                Some(trash_count),
                t.danger,
                on_library && self.trash_open,
                Message::OpenTrash,
            ));
            nav = nav.push(space().height(8).boxed());
            for kind in Kind::ALL {
                let count = self
                    .library
                    .bookmarks
                    .iter()
                    .filter(|bookmark| bookmark.kind == kind)
                    .count();
                nav = nav.push(nav_item_collapsed(
                    t,
                    kind.plural().to_string(),
                    kind_icon(kind),
                    Some(count),
                    t.kind_accent(kind),
                    on_library
                        && !self.trash_open
                        && matches!(&self.view, View::Kind(selected) if *selected == kind),
                    Message::SelectView(View::Kind(kind)),
                ));
            }
        } else {
            nav = nav.push(section_label("LIBRARY", t));
            nav = nav.push(nav_item(
                t,
                String::from("All bookmarks"),
                Icon::LayoutGrid,
                Some(all_total),
                t.accent,
                on_library && !self.trash_open && matches!(self.view, View::All),
                Message::SelectView(View::All),
            ));
            nav = nav.push(nav_item(
                t,
                String::from("Favorites"),
                Icon::Star,
                Some(favorites),
                t.star,
                on_library && !self.trash_open && matches!(self.view, View::Favorites),
                Message::SelectView(View::Favorites),
            ));
            nav = nav.push(nav_item(
                t,
                String::from("Trash"),
                Icon::Trash,
                Some(trash_count),
                t.danger,
                on_library && self.trash_open,
                Message::OpenTrash,
            ));
            nav = nav.push(space().height(10).boxed());
            nav = nav.push(section_label("TYPES", t));

            for kind in Kind::ALL {
                let count = self
                    .library
                    .bookmarks
                    .iter()
                    .filter(|bookmark| bookmark.kind == kind)
                    .count();
                nav = nav.push(nav_item(
                    t,
                    kind.plural().to_string(),
                    kind_icon(kind),
                    Some(count),
                    t.kind_accent(kind),
                    on_library
                        && !self.trash_open
                        && matches!(&self.view, View::Kind(selected) if *selected == kind),
                    Message::SelectView(View::Kind(kind)),
                ));
            }

            nav = nav.push(space().height(10).boxed());

            let mut tags: Vec<(String, usize)> = tag_counts(&self.library.bookmarks);
            if let Some(active) = active_tag
                && !tags.iter().any(|(tag, _)| tag == active)
            {
                let count = self
                    .library
                    .bookmarks
                    .iter()
                    .filter(|bookmark| bookmark.tags.iter().any(|tag| tag == active))
                    .count();
                tags.push((active.to_string(), count));
            }

            let mut tags_content = column![].spacing(4).width(Length::Fill);
            if tags.is_empty() {
                tags_content = tags_content.push(
                    container(
                        text("Tags appear here as you add them.")
                            .size(11)
                            .color(t.text_faint),
                    )
                    .padding([4, 10])
                    .boxed(),
                );
            } else {
                for (tag, count) in tags {
                    let selected = active_tag == Some(tag.as_str());
                    tags_content = tags_content.push(
                        button(
                            row![
                                icon(
                                    Icon::Hash,
                                    12.0,
                                    if selected { t.accent } else { t.text_muted },
                                ),
                                text(shorten(&tag, 18)).size(13).color(if selected {
                                    t.accent
                                } else {
                                    t.text_muted
                                }),
                                space::horizontal(),
                                text(count.to_string()).size(11).color(if selected {
                                    t.accent
                                } else {
                                    t.text_faint
                                }),
                            ]
                            .spacing(6)
                            .align_y(Center),
                        )
                        .on_press(Message::SelectView(View::Tag(tag.clone())))
                        .width(Length::Fill)
                        .padding([6, 10])
                        .style(style::tag_button(selected))
                        .boxed(),
                    );
                }
            }

            nav = nav.push(collapsible(
                t,
                text("TAGS").size(10).font(bold()).color(t.text_faint),
                self.section_open(CollapsibleSection::Tags),
                Message::ToggleSection(CollapsibleSection::Tags),
                pad(5.0, 10.0, 5.0, 10.0),
                tags_content,
            ));
        }

        let brand_tile = container(icon(Icon::Bookmark, 19.0, t.on_accent))
            .center(38)
            .style(style::round(t.accent));

        let content: Element<'_, Message> = if collapsed {
            let sidebar_notice = self.notice_for_sidebar();
            let footer_tip = sidebar_notice
                .map(str::to_string)
                .unwrap_or_else(|| format!("{total} bookmarks · stored locally"));
            let footer = container(icon(
                if sidebar_notice.is_some() {
                    Icon::CircleAlert
                } else {
                    Icon::CircleCheck
                },
                16.0,
                if sidebar_notice.is_some() {
                    t.danger
                } else {
                    t.success
                },
            ))
            .center_x(Length::Fill)
            .padding(10)
            .style(style::panel);

            column![
                brand_tile,
                space().height(8),
                sidebar_toggle_button(t, true),
                space().height(12),
                scrollable(container(nav).padding(pad(0.0, 0.0, 8.0, 0.0)))
                    .height(Length::Fill)
                    .width(Length::Fill)
                    .direction(style::scroll_direction())
                    .style(style::scrollable_style),
                if let Some(label) = self.update_sidebar_badge() {
                    tooltip(
                        button(icon(Icon::RotateCcw, 17.0, t.accent))
                            .on_press(Message::Settings(crate::update::SettingsMessage::Toggle))
                            .padding([7, 6])
                            .style(style::nav_button(t.accent, false)),
                        tooltip_box(String::from(label), t),
                    )
                    .position(TooltipPosition::Right)
                    .gap(8)
                    .boxed()
                } else {
                    space().width(0).boxed()
                },
                nav_item_collapsed(
                    t,
                    String::from("Settings"),
                    Icon::Settings,
                    None,
                    t.accent,
                    self.show_settings,
                    Message::Settings(crate::update::SettingsMessage::Toggle),
                ),
                space().height(8),
                tooltip(footer, tooltip_box(footer_tip, t))
                    .position(TooltipPosition::Right)
                    .gap(8)
                    .boxed(),
            ]
            .height(Length::Fill)
            .width(Length::Fill)
            .align_x(Center)
            .boxed()
        } else {
            let brand = row![
                brand_tile,
                text("bkmrk").size(24).font(bold()).color(t.text),
                space::horizontal(),
                sidebar_toggle_button(t, false),
            ]
            .spacing(11)
            .align_y(Center)
            .width(Length::Fill);

            let settings_item = container(nav_item(
                t,
                String::from("Settings"),
                Icon::Settings,
                None,
                t.accent,
                self.show_settings,
                Message::Settings(crate::update::SettingsMessage::Toggle),
            ))
            .padding(pad(0.0, 10.0, 0.0, 0.0))
            .boxed();

            let mut footer = column![].spacing(8).width(Length::Fill);
            if let Some(label) = self.update_sidebar_badge() {
                footer = footer.push(
                    button(
                        row![
                            icon(Icon::RotateCcw, 13.0, t.accent),
                            text(label).size(12).font(bold()).color(t.accent),
                        ]
                        .spacing(7)
                        .align_y(Center),
                    )
                    .on_press(Message::Settings(crate::update::SettingsMessage::Toggle))
                    .width(Length::Fill)
                    .padding([8, 10])
                    .style(style::nav_button(t.accent, false))
                    .boxed(),
                );
            }
            footer = footer.push(settings_item);

            column![
                brand,
                space().height(18),
                scrollable(container(nav).padding(pad(0.0, 10.0, 8.0, 0.0)))
                    .height(Length::Fill)
                    .width(Length::Fill)
                    .direction(style::scroll_direction())
                    .style(style::scrollable_style),
                footer,
            ]
            .height(Length::Fill)
            .width(Length::Fill)
            .boxed()
        };

        let outer_width = if collapsed {
            SIDEBAR_COLLAPSED_WIDTH
        } else {
            SIDEBAR_WIDTH
        };
        match self.settings.sidebar_style {
            SidebarStyle::Attached => container(content)
                .width(outer_width)
                .height(Length::Fill)
                .padding(if collapsed {
                    Padding::from([22, 10])
                } else {
                    Padding::from([22, 16])
                })
                .style(style::sidebar)
                .boxed(),
            SidebarStyle::Detached => container(
                container(content)
                    .width(Length::Fill)
                    .height(Length::Fill)
                    .padding(if collapsed {
                        Padding::from([12, 2])
                    } else {
                        Padding::from([12, 8])
                    })
                    .style(style::detached_sidebar),
            )
            .width(outer_width)
            .height(Length::Fill)
            .padding(Padding::from([10, 8]))
            .boxed(),
        }
    }
}

pub(crate) fn section_label(label: &'static str, t: style::Tones) -> Element<'static, Message> {
    container(text(label).size(10).font(bold()).color(t.text_faint))
        .padding([2, 10])
        .boxed()
}

pub(crate) fn nav_item(
    t: style::Tones,
    label: String,
    icon_kind: Icon,
    count: Option<usize>,
    accent: Color,
    selected: bool,
    message: Message,
) -> Element<'static, Message> {
    let mut row = row![
        container(icon(
            icon_kind,
            18.0,
            if selected { accent } else { t.text_muted },
        ))
        .center(24),
        text(label)
            .size(14)
            .font(if selected { bold() } else { Font::default() })
            .color(if selected { t.text } else { t.text_soft }),
        space::horizontal(),
    ]
    .spacing(10)
    .align_y(Center);

    if let Some(count) = count {
        row = row.push(
            text(count.to_string())
                .size(11)
                .color(if selected { accent } else { t.text_faint })
                .boxed(),
        );
    }

    button(row)
        .on_press(message)
        .width(Length::Fill)
        .padding([7, 9])
        .style(style::nav_button(accent, selected))
        .boxed()
}

pub(crate) fn nav_item_collapsed(
    t: style::Tones,
    label: String,
    icon_kind: Icon,
    count: Option<usize>,
    accent: Color,
    selected: bool,
    message: Message,
) -> Element<'static, Message> {
    let mut content = column![icon(
        icon_kind,
        20.0,
        if selected { accent } else { t.text_muted },
    )]
    .align_x(Center)
    .spacing(2)
    .width(Length::Fill);

    if let Some(count) = count {
        content = content.push(
            text(count.to_string())
                .size(9)
                .color(if selected { accent } else { t.text_faint })
                .boxed(),
        );
    }

    let button = button(container(content).center_x(Length::Fill).padding([5, 0]))
        .on_press(message)
        .width(Length::Fill)
        .padding([5, 4])
        .style(style::nav_button(accent, selected));

    let tip = match count {
        Some(count) => format!("{label} · {count}"),
        None => label,
    };

    tooltip(button, tooltip_box(tip, t))
        .position(TooltipPosition::Right)
        .gap(8)
        .boxed()
}

pub(crate) fn sidebar_toggle_button(t: style::Tones, collapsed: bool) -> Element<'static, Message> {
    let (icon_kind, label) = if collapsed {
        (Icon::PanelOpen, "Expand sidebar")
    } else {
        (Icon::PanelClose, "Collapse sidebar")
    };

    let button = button(icon(icon_kind, 17.0, t.text_muted))
        .on_press(Message::Settings(
            crate::update::SettingsMessage::ToggleSidebar,
        ))
        .padding([6, 6])
        .style(style::ghost_button);

    tooltip(button, tooltip_box(label, t))
        .position(TooltipPosition::Bottom)
        .gap(8)
        .boxed()
}
