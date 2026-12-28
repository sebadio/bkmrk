//! Lucide icon set used by the interface.

use iced::{Color, Element, Theme, Widget};
use iced_fonts::lucide;

use crate::core::bookmark::Kind;

#[derive(Debug, Clone, Copy)]
pub enum Icon {
    Bookmark,
    LayoutGrid,
    Star,
    Heart,
    Repeat,
    MessageCircle,
    Twitter,
    Image,
    BookOpen,
    Clapperboard,
    Newspaper,
    Link,
    Tag,
    Hash,
    Settings,
    PanelClose,
    PanelOpen,
    Plus,
    ImagePlus,
    X,
    Trash,
    ExternalLink,
    Check,
    ArrowLeft,
    ArrowUpDown,
    CircleCheck,
    CircleAlert,
    Loader,
    ImageOff,
    VideoOff,
    Play,
    Palette,
    HardDrive,
    Sparkles,
    Search,
    SearchX,
    Eye,
    Pencil,
    RotateCcw,
    GripVertical,
    ChevronDown,
    ChevronRight,
    Swatch,
}

pub(crate) fn kind_icon(kind: Kind) -> Icon {
    match kind {
        Kind::Tweet => Icon::Twitter,
        Kind::Image => Icon::Image,
        Kind::Manga => Icon::BookOpen,
        Kind::Video => Icon::Clapperboard,
        Kind::Article => Icon::Newspaper,
        Kind::Link => Icon::Link,
    }
}

pub(crate) fn icon<M: 'static>(kind: Icon, size: f32, color: Color) -> Element<'static, M> {
    let glyph = match kind {
        Icon::Bookmark => lucide::bookmark::<Theme>(),
        Icon::LayoutGrid => lucide::layout_grid::<Theme>(),
        Icon::Star => lucide::star::<Theme>(),
        Icon::Heart => lucide::heart::<Theme>(),
        Icon::Repeat => lucide::repeat::<Theme>(),
        Icon::MessageCircle => lucide::message_circle::<Theme>(),
        Icon::Twitter => lucide::twitter::<Theme>(),
        Icon::Image => lucide::image::<Theme>(),
        Icon::BookOpen => lucide::book_open::<Theme>(),
        Icon::Clapperboard => lucide::clapperboard::<Theme>(),
        Icon::Newspaper => lucide::newspaper::<Theme>(),
        Icon::Link => lucide::link::<Theme>(),
        Icon::Tag => lucide::tag::<Theme>(),
        Icon::Hash => lucide::hash::<Theme>(),
        Icon::Settings => lucide::settings::<Theme>(),
        Icon::PanelClose => lucide::panel_left_close::<Theme>(),
        Icon::PanelOpen => lucide::panel_left_open::<Theme>(),
        Icon::Plus => lucide::plus::<Theme>(),
        Icon::ImagePlus => lucide::image_plus::<Theme>(),
        Icon::X => lucide::x::<Theme>(),
        Icon::Trash => lucide::trash::<Theme>(),
        Icon::ExternalLink => lucide::external_link::<Theme>(),
        Icon::Check => lucide::check::<Theme>(),
        Icon::ArrowLeft => lucide::arrow_left::<Theme>(),
        Icon::ArrowUpDown => lucide::arrow_up_down::<Theme>(),
        Icon::CircleCheck => lucide::circle_check::<Theme>(),
        Icon::CircleAlert => lucide::circle_alert::<Theme>(),
        Icon::Loader => lucide::loader_circle::<Theme>(),
        Icon::ImageOff => lucide::image_off::<Theme>(),
        Icon::VideoOff => lucide::video_off::<Theme>(),
        Icon::Play => lucide::play::<Theme>(),
        Icon::Palette => lucide::palette::<Theme>(),
        Icon::HardDrive => lucide::hard_drive::<Theme>(),
        Icon::Sparkles => lucide::sparkles::<Theme>(),
        Icon::Search => lucide::search::<Theme>(),
        Icon::SearchX => lucide::search_x::<Theme>(),
        Icon::Eye => lucide::eye::<Theme>(),
        Icon::Pencil => lucide::pencil::<Theme>(),
        Icon::RotateCcw => lucide::rotate_ccw::<Theme>(),
        Icon::GripVertical => lucide::grip_vertical::<Theme>(),
        Icon::ChevronDown => lucide::chevron_down::<Theme>(),
        Icon::ChevronRight => lucide::chevron_right::<Theme>(),
        Icon::Swatch => lucide::swatch_book::<Theme>(),
    };

    glyph.size(size).line_height(1.0).color(color).boxed()
}
