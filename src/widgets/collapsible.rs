//! Reusable collapsible section with a clickable header.

use iced::widget::{button, column, container, row};
use iced::{Center, Element, Length, Padding, Theme, Widget};

use crate::style;
use crate::widgets::{Icon, icon};

/// Sections that can be expanded or collapsed independently.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub(crate) enum CollapsibleSection {
    Tags,
    Appearance,
}

/// Build a section whose content is shown only while `open` is true.
///
/// `header` is the content shown before the chevron; the caller controls its
/// theme-aware styling while this helper supplies the clickable row, hover
/// surface, chevron, and collapsed/expanded spacing.
pub(crate) fn collapsible<'a, M, Header, Content>(
    t: style::Tones,
    header: Header,
    open: bool,
    on_toggle: M,
    padding: Padding,
    content: Content,
) -> Element<'a, M>
where
    M: Clone + 'static,
    Header: Widget<M, Theme, iced::Renderer> + 'a,
    Content: Widget<M, Theme, iced::Renderer> + 'a,
{
    let chevron = icon(
        if open {
            Icon::ChevronDown
        } else {
            Icon::ChevronRight
        },
        14.0,
        t.text_faint,
    );

    let header = button(
        row![container(header).width(Length::Fill), chevron]
            .spacing(8)
            .align_y(Center)
            .width(Length::Fill),
    )
    .on_press(on_toggle)
    .width(Length::Fill)
    .padding(padding)
    .style(style::collapsible_header);

    let mut section = column![header].spacing(6).width(Length::Fill);
    if open {
        // Inset the content slightly further than the header's text so it
        // always sits comfortably inside the collapsible's clickable surface.
        let content = container(content).padding(Padding {
            top: 0.0,
            right: padding.right + 4.0,
            bottom: 0.0,
            left: padding.left + 4.0,
        });
        section = section.push(content.boxed());
    }
    section.boxed()
}
