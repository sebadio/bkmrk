//! Palette-derived visual language: surfaces, text tones, and per-kind tinting.
//!
//! Every style closure reads the active iced theme, so switching themes updates
//! the whole interface — including the custom cards and sidebar.

use std::sync::atomic::{AtomicU8, Ordering};

use iced::overlay::menu;
use iced::widget::{
    button, checkbox, container, pick_list, scrollable, slider, text_editor, text_input, toggler,
};
use iced::{Border, Color, Shadow, Theme, Vector};

use crate::core::bookmark::Kind;
use crate::tokens;

// Mix ratios between palette roles, grouped here so surface hierarchy stays
// consistent across the application.
const ACCENT_HOVER_DARK_MIX: f32 = 0.16;
const ACCENT_HOVER_LIGHT_MIX: f32 = 0.12;
const BORDER_MIX: f32 = 0.82;
const BORDER_STRONG_MIX: f32 = 0.68;
const TEXT_SOFT_MIX: f32 = 0.18;
const TEXT_MUTED_MIX: f32 = 0.40;
const TEXT_FAINT_MIX: f32 = 0.58;
const KIND_ACCENT_LIGHT_MIX: f32 = 0.42;
const KIND_TINT_DARK_MIX: f32 = 0.09;
const KIND_TINT_LIGHT_MIX: f32 = 0.07;
const KIND_BORDER_DARK_MIX: f32 = 0.34;
const KIND_BORDER_LIGHT_MIX: f32 = 0.30;
const DROPDOWN_SURFACE_MIX: f32 = 0.035;

/// Selected corner radius in the 0..=`MAX_CORNER_RADIUS` range.
/// Kept in process-wide state because iced style callbacks only receive the active theme.
static CORNER_RADIUS: AtomicU8 = AtomicU8::new(tokens::DEFAULT_CORNER_RADIUS);

/// Update the global corner radius used by all style helpers.
pub fn set_corner_radius(radius: u8) {
    CORNER_RADIUS.store(radius.min(tokens::MAX_CORNER_RADIUS), Ordering::Relaxed);
}

fn radius_for(corner_radius: u8, radius: f32) -> f32 {
    let corner_radius = corner_radius.min(tokens::MAX_CORNER_RADIUS);
    let scale = f32::from(corner_radius) / f32::from(tokens::MAX_CORNER_RADIUS);
    (radius * scale).round()
}

/// Scale a token radius to the user's current corner-radius setting.
pub fn corner_radius(radius: f32) -> f32 {
    radius_for(CORNER_RADIUS.load(Ordering::Relaxed), radius)
}

/// Concrete colors derived from the active theme, for use in view code.
#[derive(Debug, Clone, Copy)]
pub struct Tones {
    /// Whether the active theme is dark.
    pub is_dark: bool,
    /// Base canvas background.
    pub bg: Color,
    /// Sidebar background.
    pub bg_sidebar: Color,
    /// Raised panel background.
    pub bg_panel: Color,
    /// Text field background.
    pub bg_field: Color,
    /// Hover surface.
    pub bg_hover: Color,
    /// Slider rail track; darker on light themes and lighter on dark themes.
    pub bg_track: Color,
    /// Tag chip background.
    pub bg_chip: Color,
    /// Quiet separator / border.
    pub border: Color,
    /// Stronger border.
    pub border_strong: Color,
    /// Primary text.
    pub text: Color,
    /// Secondary text.
    pub text_soft: Color,
    /// Muted text.
    pub text_muted: Color,
    /// Very quiet text.
    pub text_faint: Color,
    /// Theme primary accent.
    pub accent: Color,
    /// Hovered primary accent.
    pub accent_hover: Color,
    /// Text placed on the primary accent.
    pub on_accent: Color,
    /// Danger color.
    pub danger: Color,
    /// Success color.
    pub success: Color,
    /// Favorite star color.
    pub star: Color,
}

impl Tones {
    /// Derive a complete tone set from an iced theme.
    pub fn from_theme(theme: &Theme) -> Self {
        let palette = theme.palette();
        let is_dark = palette.is_dark;
        let bg = palette.background.base.color;
        let text = palette.background.base.text;

        let accent = palette.primary.base.color;
        let accent_hover = if is_dark {
            accent.mix(Color::WHITE, ACCENT_HOVER_DARK_MIX)
        } else {
            accent.mix(Color::BLACK, ACCENT_HOVER_LIGHT_MIX)
        };

        Self {
            is_dark,
            bg,
            bg_sidebar: palette.background.weakest.color,
            bg_panel: palette.background.weakest.color,
            bg_field: if is_dark {
                palette.background.weakest.color
            } else {
                palette.background.base.color
            },
            bg_hover: palette.background.weak.color,
            bg_track: palette.background.strong.color,
            bg_chip: palette.background.weak.color,
            border: text.mix(bg, BORDER_MIX),
            border_strong: text.mix(bg, BORDER_STRONG_MIX),
            text,
            text_soft: text.mix(bg, TEXT_SOFT_MIX),
            text_muted: text.mix(bg, TEXT_MUTED_MIX),
            text_faint: text.mix(bg, TEXT_FAINT_MIX),
            accent,
            accent_hover,
            on_accent: palette.primary.base.text,
            danger: palette.danger.base.color,
            success: palette.success.base.color,
            star: palette.warning.base.color,
        }
    }

    /// Accent color for a bookmark kind, darkened slightly on light themes.
    pub fn kind_accent(&self, kind: Kind) -> Color {
        let base = match kind {
            Kind::Tweet => Color::from_rgb8(0x58, 0xA8, 0xFF),
            Kind::Image => Color::from_rgb8(0x5F, 0xD7, 0xAD),
            Kind::Manga => Color::from_rgb8(0xF3, 0x8F, 0xAB),
            Kind::Video => Color::from_rgb8(0xF4, 0xB8, 0x4B),
            Kind::Article => Color::from_rgb8(0xB6, 0x9F, 0xFF),
            Kind::Link => Color::from_rgb8(0xA1, 0xB4, 0xC9),
        };
        if self.is_dark {
            base
        } else {
            base.mix(Color::BLACK, KIND_ACCENT_LIGHT_MIX)
        }
    }

    /// Tinted card surface for a bookmark kind.
    pub fn kind_tint(&self, kind: Kind) -> Color {
        self.bg_panel.mix(
            self.kind_accent(kind),
            if self.is_dark {
                KIND_TINT_DARK_MIX
            } else {
                KIND_TINT_LIGHT_MIX
            },
        )
    }

    /// Border tint for a bookmark kind.
    pub fn kind_border(&self, kind: Kind) -> Color {
        self.bg_panel.mix(
            self.kind_accent(kind),
            if self.is_dark {
                KIND_BORDER_DARK_MIX
            } else {
                KIND_BORDER_LIGHT_MIX
            },
        )
    }
}

fn shadow_with_alpha(
    tones: Tones,
    blur_radius: f32,
    offset: f32,
    dark_alpha: f32,
    light_alpha: f32,
) -> Shadow {
    Shadow {
        color: Color::from_rgba8(
            0,
            0,
            0,
            if tones.is_dark {
                dark_alpha
            } else {
                light_alpha
            },
        ),
        offset: Vector::new(0.0, offset),
        blur_radius,
    }
}

fn shadow(tones: Tones, blur_radius: f32, offset: f32) -> Shadow {
    shadow_with_alpha(tones, blur_radius, offset, 0.30, 0.08)
}

/// Sidebar surface.
pub fn sidebar(theme: &Theme) -> container::Style {
    let tones = Tones::from_theme(theme);
    container::Style {
        background: Some(tones.bg_sidebar.into()),
        text_color: Some(tones.text),
        border: Border {
            color: tones.border,
            width: tokens::STROKE_HAIRLINE,
            radius: 0.0.into(),
        },
        ..container::Style::default()
    }
}

/// Detached sidebar surface: an inset raised panel with every border visible.
pub fn detached_sidebar(theme: &Theme) -> container::Style {
    let tones = Tones::from_theme(theme);
    container::Style {
        background: Some(tones.bg_sidebar.into()),
        text_color: Some(tones.text),
        border: Border {
            color: tones.border_strong,
            width: tokens::STROKE_HAIRLINE,
            radius: corner_radius(tokens::RADIUS_PANEL).into(),
        },
        shadow: shadow(tones, 20.0, 5.0),
        ..container::Style::default()
    }
}

/// App background.
pub fn canvas(theme: &Theme) -> container::Style {
    let tones = Tones::from_theme(theme);
    container::Style {
        background: Some(tones.bg.into()),
        text_color: Some(tones.text),
        ..container::Style::default()
    }
}

/// Raised panel used for the add bar, settings sections, and sidebar footer.
pub fn panel(theme: &Theme) -> container::Style {
    let tones = Tones::from_theme(theme);
    container::Style {
        background: Some(tones.bg_panel.into()),
        text_color: Some(tones.text),
        border: Border {
            color: tones.border,
            width: tokens::STROKE_HAIRLINE,
            radius: corner_radius(tokens::RADIUS_PANEL).into(),
        },
        shadow: shadow(tones, 14.0, 4.0),
        ..container::Style::default()
    }
}

/// Small floating hint used by collapsed sidebar controls.
pub fn tooltip(theme: &Theme) -> container::Style {
    let tones = Tones::from_theme(theme);
    container::Style {
        background: Some(tones.bg_panel.into()),
        text_color: Some(tones.text),
        border: Border {
            color: tones.border_strong,
            width: tokens::STROKE_HAIRLINE,
            radius: corner_radius(tokens::RADIUS_SMALL).into(),
        },
        shadow: shadow(tones, 10.0, 3.0),
        ..container::Style::default()
    }
}

/// Tinted, softly bordered card for a kind. When `drag_over` is set the
/// border highlights the card as the current drop target.
pub fn card(kind: Kind, drag_over: bool) -> impl Fn(&Theme) -> container::Style {
    move |theme| {
        let tones = Tones::from_theme(theme);
        container::Style {
            background: Some(tones.kind_tint(kind).into()),
            text_color: Some(tones.text),
            border: Border {
                color: if drag_over {
                    tones.accent
                } else {
                    tones.kind_border(kind)
                },
                width: if drag_over {
                    tokens::STROKE_DRAG
                } else {
                    tokens::STROKE_HAIRLINE
                },
                radius: corner_radius(tokens::RADIUS_CARD).into(),
            },
            shadow: shadow(tones, if drag_over { 28.0 } else { 20.0 }, 8.0),
            ..container::Style::default()
        }
    }
}

/// Opaque card surface that lets the restrictive cover fade over the clear card.
pub fn restricted_backdrop(kind: Kind, opacity: f32) -> impl Fn(&Theme) -> container::Style {
    let opacity = opacity.clamp(0.0, 1.0);
    move |theme| {
        let tones = Tones::from_theme(theme);
        container::Style {
            background: Some(tones.kind_tint(kind).scale_alpha(opacity).into()),
            border: Border {
                radius: corner_radius(tokens::RADIUS_CARD).into(),
                ..Border::default()
            },
            ..container::Style::default()
        }
    }
}

/// Frosted veil layered over a restricted card's blurred preview.
pub fn restricted_veil(opacity: f32) -> impl Fn(&Theme) -> container::Style {
    let opacity = opacity.clamp(0.0, 1.0);
    move |theme| {
        let tones = Tones::from_theme(theme);
        container::Style {
            background: Some(
                tones
                    .bg
                    .scale_alpha(if tones.is_dark { 0.46 } else { 0.60 } * opacity)
                    .into(),
            ),
            text_color: Some(tones.text.scale_alpha(opacity)),
            border: Border {
                radius: corner_radius(tokens::RADIUS_CARD).into(),
                ..Border::default()
            },
            ..container::Style::default()
        }
    }
}

/// Text input styling shared by search, URL, and tags fields.
pub fn field(theme: &Theme, status: text_input::Status) -> text_input::Style {
    let tones = Tones::from_theme(theme);
    let focused = matches!(status, text_input::Status::Focused { .. });
    let hovered = matches!(status, text_input::Status::Hovered);

    text_input::Style {
        background: tones.bg_field.into(),
        border: Border {
            color: if focused {
                tones.accent
            } else if hovered {
                tones.border_strong
            } else {
                tones.border
            },
            width: if focused {
                tokens::STROKE_FOCUS
            } else {
                tokens::STROKE_HAIRLINE
            },
            radius: corner_radius(tokens::RADIUS_CONTROL).into(),
        },
        placeholder: tones.text_faint,
        value: tones.text,
        selection: tones.accent.scale_alpha(0.35),
    }
}

/// Multiline Notes field matching the regular form fields.
pub fn text_area(theme: &Theme, status: text_editor::Status) -> text_editor::Style {
    let tones = Tones::from_theme(theme);
    let focused = matches!(status, text_editor::Status::Focused { .. });
    let hovered = matches!(status, text_editor::Status::Hovered);

    text_editor::Style {
        background: tones.bg_field.into(),
        border: Border {
            color: if focused {
                tones.accent
            } else if hovered {
                tones.border_strong
            } else {
                tones.border
            },
            width: if focused {
                tokens::STROKE_FOCUS
            } else {
                tokens::STROKE_HAIRLINE
            },
            radius: corner_radius(tokens::RADIUS_CONTROL).into(),
        },
        placeholder: tones.text_faint,
        value: tones.text,
        selection: tones.accent.scale_alpha(0.35),
    }
}

/// Borderless draft input embedded inside the tag pill field.
pub fn bare_text_area(theme: &Theme, _status: text_editor::Status) -> text_editor::Style {
    let tones = Tones::from_theme(theme);
    text_editor::Style {
        background: Color::TRANSPARENT.into(),
        border: Border::default(),
        placeholder: tones.text_faint,
        value: tones.text,
        selection: tones.accent.scale_alpha(0.35),
    }
}

/// Field surface that holds selected tag pills and the draft input.
pub fn tags_field(theme: &Theme) -> container::Style {
    let tones = Tones::from_theme(theme);
    container::Style {
        background: Some(tones.bg_field.into()),
        text_color: Some(tones.text),
        border: Border {
            color: tones.border,
            width: tokens::STROKE_HAIRLINE,
            radius: corner_radius(tokens::RADIUS_CONTROL).into(),
        },
        ..container::Style::default()
    }
}

/// Dropdown picker fields such as the logging level selector.
pub fn picker(theme: &Theme, status: pick_list::Status) -> pick_list::Style {
    let tones = Tones::from_theme(theme);
    let opened = matches!(status, pick_list::Status::Opened { .. });
    let hovered = matches!(
        status,
        pick_list::Status::Hovered | pick_list::Status::Opened { .. }
    );
    let disabled = matches!(status, pick_list::Status::Disabled);

    pick_list::Style {
        text_color: if disabled {
            tones.text_faint
        } else {
            tones.text
        },
        placeholder_color: tones.text_faint,
        handle_color: tones.text_soft,
        background: tones.bg_field.into(),
        border: Border {
            color: if opened {
                tones.accent
            } else if hovered && !disabled {
                tones.border_strong
            } else {
                tones.border
            },
            width: if opened {
                tokens::STROKE_FOCUS
            } else {
                tokens::STROKE_HAIRLINE
            },
            radius: corner_radius(tokens::RADIUS_CONTROL).into(),
        },
    }
}

/// Dropdown menu matching the app's floating search panel.
pub fn picker_menu(theme: &Theme) -> menu::Style {
    let tones = Tones::from_theme(theme);

    menu::Style {
        background: tones.bg_panel.mix(tones.text, DROPDOWN_SURFACE_MIX).into(),
        border: Border {
            color: tones.border,
            width: tokens::STROKE_HAIRLINE,
            radius: corner_radius(tokens::RADIUS_CONTROL).into(),
        },
        text_color: tones.text,
        selected_text_color: tones.accent,
        selected_background: tones.accent.scale_alpha(0.12).into(),
        shadow: shadow_with_alpha(tones, 40.0, 16.0, 0.45, 0.16),
    }
}

/// Search field shell: a full 44px control that wraps the bare input.
pub fn search_box(open: bool) -> impl Fn(&Theme) -> container::Style {
    move |theme| {
        let tones = Tones::from_theme(theme);
        container::Style {
            background: Some(tones.bg_field.into()),
            text_color: Some(tones.text),
            border: Border {
                color: if open { tones.accent } else { tones.border },
                width: if open {
                    tokens::STROKE_FOCUS
                } else {
                    tokens::STROKE_HAIRLINE
                },
                radius: corner_radius(tokens::RADIUS_CONTROL).into(),
            },
            ..container::Style::default()
        }
    }
}

/// Bare text input used inside the composed search field.
pub fn bare_field(theme: &Theme, _status: text_input::Status) -> text_input::Style {
    let tones = Tones::from_theme(theme);

    text_input::Style {
        background: Color::TRANSPARENT.into(),
        border: Border::default(),
        placeholder: tones.text_muted,
        value: tones.text,
        selection: tones.accent.scale_alpha(0.35),
    }
}

/// Small `/` shortcut key badge in the search field.
pub fn key_badge(theme: &Theme) -> container::Style {
    let tones = Tones::from_theme(theme);
    container::Style {
        background: None,
        text_color: Some(tones.text_muted),
        border: Border {
            color: tones.border,
            width: tokens::STROKE_HAIRLINE,
            radius: corner_radius(tokens::RADIUS_KEY).into(),
        },
        ..container::Style::default()
    }
}

/// Floating search-suggestion panel below the toolbar.
pub fn dropdown(theme: &Theme) -> container::Style {
    let tones = Tones::from_theme(theme);
    container::Style {
        background: Some(tones.bg_panel.mix(tones.text, DROPDOWN_SURFACE_MIX).into()),
        text_color: Some(tones.text),
        border: Border {
            color: tones.border,
            width: tokens::STROKE_HAIRLINE,
            radius: corner_radius(tokens::RADIUS_MEDIA).into(),
        },
        shadow: shadow_with_alpha(tones, 40.0, 16.0, 0.45, 0.16),
        ..container::Style::default()
    }
}

/// Full-width hover row in the suggestion panel.
pub fn suggestion_row(theme: &Theme, status: button::Status) -> button::Style {
    let tones = Tones::from_theme(theme);
    let hot = matches!(status, button::Status::Hovered | button::Status::Pressed);

    button::Style {
        background: hot.then(|| tones.bg_hover.into()),
        text_color: tones.text_soft,
        border: Border {
            radius: corner_radius(tokens::RADIUS_SMALL).into(),
            ..Border::default()
        },
        shadow: Shadow::default(),
        snap: true,
    }
}

/// Dim layer behind dialogs, tinted from the active theme.
pub fn modal_backdrop(theme: &Theme) -> container::Style {
    let tones = Tones::from_theme(theme);
    container::Style {
        background: Some(
            tones
                .bg
                .scale_alpha(if tones.is_dark { 0.72 } else { 0.46 })
                .into(),
        ),
        ..container::Style::default()
    }
}

/// Centered Add bookmark dialog card.
pub fn modal_dialog(theme: &Theme) -> container::Style {
    let tones = Tones::from_theme(theme);
    container::Style {
        background: Some(tones.bg_panel.into()),
        text_color: Some(tones.text),
        border: Border {
            color: tones.border,
            width: tokens::STROKE_HAIRLINE,
            radius: corner_radius(tokens::RADIUS_DIALOG).into(),
        },
        shadow: shadow_with_alpha(tones, 48.0, 18.0, 0.50, 0.20),
        ..container::Style::default()
    }
}

/// 80px image-upload target inside the Add bookmark dialog.
pub fn upload_button(theme: &Theme, status: button::Status) -> button::Style {
    let tones = Tones::from_theme(theme);
    let hot = matches!(status, button::Status::Hovered | button::Status::Pressed);

    button::Style {
        background: Some(if hot { tones.bg_hover } else { tones.bg_panel }.into()),
        text_color: tones.text_soft,
        border: Border {
            color: if hot {
                tones.accent.scale_alpha(0.75)
            } else {
                tones.border_strong
            },
            width: tokens::STROKE_HAIRLINE,
            radius: corner_radius(tokens::RADIUS_CONTROL).into(),
        },
        shadow: Shadow::default(),
        snap: true,
    }
}

/// Checkbox styling for the "Add to favorites" option.
pub fn checkbox_style(theme: &Theme, status: checkbox::Status) -> checkbox::Style {
    let tones = Tones::from_theme(theme);
    let (is_checked, hot) = match status {
        checkbox::Status::Active { is_checked } => (is_checked, false),
        checkbox::Status::Hovered { is_checked } => (is_checked, true),
        checkbox::Status::Disabled { is_checked } => (is_checked, false),
    };

    checkbox::Style {
        background: if is_checked {
            tones.accent.into()
        } else if hot {
            tones.bg_hover.into()
        } else {
            tones.bg_field.into()
        },
        icon_color: tones.on_accent,
        border: Border {
            color: if is_checked || hot {
                tones.accent
            } else {
                tones.border_strong
            },
            width: tokens::STROKE_HAIRLINE,
            radius: corner_radius(tokens::RADIUS_KEY).into(),
        },
        text_color: Some(tones.text_soft),
    }
}

/// Switch styling for Settings toggles.
pub fn toggler_style(theme: &Theme, status: toggler::Status) -> toggler::Style {
    let tones = Tones::from_theme(theme);
    let (is_toggled, hot) = match status {
        toggler::Status::Active { is_toggled } => (is_toggled, false),
        toggler::Status::Hovered { is_toggled } => (is_toggled, true),
        toggler::Status::Disabled { is_toggled } => (is_toggled, false),
    };

    toggler::Style {
        background: if is_toggled {
            tones.accent
        } else if hot {
            tones.bg_hover
        } else {
            tones.bg_field
        }
        .into(),
        background_border_width: tokens::STROKE_HAIRLINE,
        background_border_color: if is_toggled {
            tones.accent
        } else if hot {
            tones.border_strong
        } else {
            tones.border
        },
        foreground: if is_toggled {
            tones.on_accent
        } else {
            tones.text_muted
        }
        .into(),
        foreground_border_width: 0.0,
        foreground_border_color: Color::TRANSPARENT,
        text_color: Some(tones.text),
        border_radius: Some(corner_radius(tokens::RADIUS_CONTROL).into()),
        padding_ratio: 0.18,
    }
}

/// Corner-radius slider styled from the active theme.
pub fn slider_style(theme: &Theme, status: slider::Status) -> slider::Style {
    let tones = Tones::from_theme(theme);
    let hot = matches!(status, slider::Status::Hovered | slider::Status::Dragged);
    let active = if hot {
        tones.accent_hover
    } else {
        tones.accent
    };

    slider::Style {
        rail: slider::Rail {
            backgrounds: (active.into(), tones.bg_track.into()),
            width: tokens::SLIDER_RAIL_WIDTH,
            border: Border {
                radius: corner_radius(tokens::RADIUS_TINY).into(),
                ..Border::default()
            },
        },
        handle: slider::Handle {
            shape: slider::HandleShape::Circle {
                radius: tokens::SLIDER_HANDLE_RADIUS,
            },
            background: active.into(),
            border_width: tokens::STROKE_HAIRLINE,
            border_color: tones.border_strong,
        },
    }
}

/// Primary action filled with the theme accent.
pub fn primary_button(theme: &Theme, status: button::Status) -> button::Style {
    let tones = Tones::from_theme(theme);
    let background = match status {
        button::Status::Hovered | button::Status::Pressed => tones.accent_hover,
        button::Status::Active => tones.accent,
        button::Status::Disabled => tones.accent.scale_alpha(0.35),
    };

    button::Style {
        background: Some(background.into()),
        text_color: tones.on_accent,
        border: Border {
            radius: corner_radius(tokens::RADIUS_CONTROL).into(),
            ..Border::default()
        },
        shadow: Shadow::default(),
        snap: true,
    }
}

/// Open action styled with the card's kind accent and theme surface.
pub fn card_open_button(kind: Kind) -> impl Fn(&Theme, button::Status) -> button::Style {
    move |theme, status| {
        let tones = Tones::from_theme(theme);
        let accent = tones.kind_accent(kind);
        let (background, border) = match status {
            button::Status::Hovered | button::Status::Pressed => {
                (accent.scale_alpha(0.22), accent.scale_alpha(0.65))
            }
            button::Status::Active => (accent.scale_alpha(0.10), accent.scale_alpha(0.35)),
            button::Status::Disabled => (accent.scale_alpha(0.04), tones.border),
        };

        button::Style {
            background: Some(background.into()),
            text_color: accent,
            border: Border {
                color: border,
                width: tokens::STROKE_HAIRLINE,
                radius: corner_radius(tokens::RADIUS_CONTROL).into(),
            },
            shadow: Shadow::default(),
            snap: true,
        }
    }
}

/// Quiet outlined secondary action.
pub fn secondary_button(theme: &Theme, status: button::Status) -> button::Style {
    let tones = Tones::from_theme(theme);
    let (background, border) = match status {
        button::Status::Active => (tones.bg_panel, tones.border_strong),
        button::Status::Hovered | button::Status::Pressed => (tones.bg_hover, tones.border_strong),
        button::Status::Disabled => (tones.bg_panel, tones.border),
    };

    button::Style {
        background: Some(background.into()),
        text_color: tones.text_soft,
        border: Border {
            color: border,
            width: tokens::STROKE_HAIRLINE,
            radius: corner_radius(tokens::RADIUS_CONTROL).into(),
        },
        shadow: Shadow::default(),
        snap: true,
    }
}

/// Invisible button that warms on hover.
pub fn ghost_button(theme: &Theme, status: button::Status) -> button::Style {
    let tones = Tones::from_theme(theme);
    let background = match status {
        button::Status::Hovered | button::Status::Pressed => Some(tones.bg_hover.into()),
        _ => None,
    };

    button::Style {
        background,
        text_color: tones.text_soft,
        border: Border {
            radius: corner_radius(tokens::RADIUS_ROW).into(),
            ..Border::default()
        },
        shadow: Shadow::default(),
        snap: true,
    }
}

/// Destructive hover for the small remove control.
pub fn danger_button(theme: &Theme, status: button::Status) -> button::Style {
    let tones = Tones::from_theme(theme);
    let hovered = matches!(status, button::Status::Hovered | button::Status::Pressed);

    button::Style {
        background: hovered.then(|| tones.danger.scale_alpha(0.14).into()),
        text_color: if hovered {
            tones.danger
        } else {
            tones.text_muted
        },
        border: Border {
            radius: corner_radius(tokens::RADIUS_ROW).into(),
            ..Border::default()
        },
        shadow: Shadow::default(),
        snap: true,
    }
}

/// Tinted destructive action for library-wide clean-up.
pub fn danger_action_button(theme: &Theme, status: button::Status) -> button::Style {
    let tones = Tones::from_theme(theme);
    let hovered = matches!(status, button::Status::Hovered | button::Status::Pressed);

    button::Style {
        background: Some(
            tones
                .danger
                .scale_alpha(if hovered { 0.22 } else { 0.12 })
                .into(),
        ),
        text_color: tones.danger,
        border: Border {
            color: tones.danger.scale_alpha(if hovered { 0.8 } else { 0.4 }),
            width: tokens::STROKE_HAIRLINE,
            radius: corner_radius(tokens::RADIUS_CONTROL).into(),
        },
        shadow: Shadow::default(),
        snap: true,
    }
}

/// Clickable header for collapsible sections.
pub fn collapsible_header(theme: &Theme, status: button::Status) -> button::Style {
    let tones = Tones::from_theme(theme);
    let hot = matches!(status, button::Status::Hovered | button::Status::Pressed);

    button::Style {
        background: hot.then(|| tones.bg_hover.into()),
        text_color: tones.text_soft,
        border: Border {
            radius: corner_radius(tokens::RADIUS_SMALL).into(),
            ..Border::default()
        },
        shadow: Shadow::default(),
        snap: true,
    }
}

/// Sidebar navigation row.
pub fn nav_button(
    accent: Color,
    selected: bool,
) -> impl Fn(&Theme, button::Status) -> button::Style {
    move |theme, status| {
        let tones = Tones::from_theme(theme);
        let is_hot = matches!(status, button::Status::Hovered | button::Status::Pressed);
        let background = if selected {
            Some(accent.scale_alpha(0.16).into())
        } else if is_hot {
            Some(tones.bg_hover.into())
        } else {
            None
        };

        button::Style {
            background,
            text_color: if selected {
                tones.text
            } else {
                tones.text_soft
            },
            border: Border {
                color: if selected {
                    accent.scale_alpha(0.35)
                } else {
                    Color::TRANSPARENT
                },
                width: if selected {
                    tokens::STROKE_HAIRLINE
                } else {
                    0.0
                },
                radius: corner_radius(tokens::RADIUS_CONTROL).into(),
            },
            shadow: Shadow::default(),
            snap: true,
        }
    }
}

/// Tag filter row.
pub fn tag_button(selected: bool) -> impl Fn(&Theme, button::Status) -> button::Style {
    move |theme, status| {
        let tones = Tones::from_theme(theme);
        let hot = matches!(status, button::Status::Hovered | button::Status::Pressed);
        button::Style {
            background: if selected {
                Some(tones.accent.scale_alpha(0.15).into())
            } else if hot {
                Some(tones.bg_hover.into())
            } else {
                None
            },
            text_color: if selected {
                tones.accent
            } else {
                tones.text_muted
            },
            border: Border {
                radius: corner_radius(tokens::RADIUS_SMALL).into(),
                ..Border::default()
            },
            shadow: Shadow::default(),
            snap: true,
        }
    }
}

/// Tag chip inside a card.
pub fn chip_button(theme: &Theme, status: button::Status) -> button::Style {
    let tones = Tones::from_theme(theme);
    let hot = matches!(status, button::Status::Hovered | button::Status::Pressed);
    button::Style {
        background: Some(if hot { tones.bg_hover } else { tones.bg_chip }.into()),
        text_color: tones.text_soft,
        border: Border {
            radius: corner_radius(tokens::RADIUS_CHIP).into(),
            ..Border::default()
        },
        shadow: Shadow::default(),
        snap: true,
    }
}

/// Selectable theme card in Settings.
pub fn theme_card(selected: bool) -> impl Fn(&Theme, button::Status) -> button::Style {
    move |theme, status| {
        let tones = Tones::from_theme(theme);
        let hot = matches!(status, button::Status::Hovered | button::Status::Pressed);
        let background = if selected {
            tones.accent.scale_alpha(0.12)
        } else if hot {
            tones.bg_hover
        } else {
            tones.bg_panel
        };

        button::Style {
            background: Some(background.into()),
            text_color: tones.text,
            border: Border {
                color: if selected {
                    tones.accent
                } else if hot {
                    tones.border_strong
                } else {
                    tones.border
                },
                width: if selected {
                    tokens::STROKE_FOCUS
                } else {
                    tokens::STROKE_HAIRLINE
                },
                radius: corner_radius(tokens::RADIUS_MEDIA).into(),
            },
            shadow: Shadow::default(),
            snap: true,
        }
    }
}

/// Full-width confirmation band in Settings.
pub fn notice(background: Color) -> impl Fn(&Theme) -> container::Style {
    move |theme| container::Style {
        background: Some(background.into()),
        text_color: Some(Tones::from_theme(theme).text),
        border: Border {
            radius: corner_radius(tokens::RADIUS_CONTROL).into(),
            ..Border::default()
        },
        ..container::Style::default()
    }
}

fn rounded_badge(background: Color) -> impl Fn(&Theme) -> container::Style {
    move |theme| container::Style {
        background: Some(background.into()),
        text_color: Some(Tones::from_theme(theme).text),
        border: Border {
            radius: corner_radius(tokens::RADIUS_PILL).into(),
            ..Border::default()
        },
        ..container::Style::default()
    }
}

/// Soft pill background for a badge.
pub fn pill(background: Color) -> impl Fn(&Theme) -> container::Style {
    rounded_badge(background)
}

/// Round avatar or brand tile.
pub fn round(background: Color) -> impl Fn(&Theme) -> container::Style {
    rounded_badge(background)
}

/// Small preview dot shown on a theme card.
pub fn swatch(background: Color) -> impl Fn(&Theme) -> container::Style {
    move |theme| container::Style {
        background: Some(background.into()),
        text_color: Some(Tones::from_theme(theme).text),
        border: Border {
            color: Tones::from_theme(theme).border_strong,
            width: tokens::STROKE_HAIRLINE,
            radius: corner_radius(tokens::RADIUS_SWATCH).into(),
        },
        ..container::Style::default()
    }
}

/// Image placeholder and preview frames.
pub fn media(background: Color) -> impl Fn(&Theme) -> container::Style {
    move |theme| container::Style {
        background: Some(background.into()),
        text_color: Some(Tones::from_theme(theme).text),
        border: Border {
            radius: corner_radius(tokens::RADIUS_MEDIA).into(),
            ..Border::default()
        },
        ..container::Style::default()
    }
}

/// Slim embedded vertical scrollbar that reserves a gutter instead of
/// floating over the content.
pub fn scroll_direction() -> scrollable::Direction {
    scrollable::Direction::Vertical(
        scrollable::Scrollbar::new()
            .width(7.0)
            .scroller_width(4.0)
            .spacing(6.0)
            .padding(2.0),
    )
}

/// Scrollable with a slim, unobtrusive rail.
pub fn scrollable_style(theme: &Theme, status: scrollable::Status) -> scrollable::Style {
    let tones = Tones::from_theme(theme);
    let mut style = scrollable::default(theme, status);
    let rail = scrollable::Rail {
        background: None,
        border: Border::default(),
        scroller: scrollable::Scroller {
            background: tones.text_muted.scale_alpha(0.5).into(),
            border: Border {
                radius: corner_radius(tokens::RADIUS_TINY).into(),
                ..Border::default()
            },
        },
    };
    style.container = container::Style::default();
    style.vertical_rail = rail;
    style.horizontal_rail = rail;
    style.gap = None;
    style
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn corner_radius_scales_between_rounded_and_rectangle() {
        assert_eq!(radius_for(tokens::MAX_CORNER_RADIUS, 14.0), 14.0);
        assert_eq!(radius_for(0, 14.0), 0.0);
        assert_eq!(radius_for(0, 100.0), 0.0);
        assert_eq!(radius_for(9, 18.0), 9.0);
        assert_eq!(radius_for(tokens::MAX_CORNER_RADIUS + 1, 18.0), 18.0);
    }

    #[test]
    fn card_open_button_uses_the_card_kind_accent() {
        let theme = Theme::Dark;
        let style = card_open_button(Kind::Tweet)(&theme, button::Status::Active);
        let accent = Tones::from_theme(&theme).kind_accent(Kind::Tweet);
        assert_eq!(style.text_color, accent);
        assert_eq!(
            card_open_button(Kind::Image)(&theme, button::Status::Active).text_color,
            Tones::from_theme(&theme).kind_accent(Kind::Image)
        );
    }

    #[test]
    fn slider_track_contrasts_with_panel_surface() {
        for theme in [crate::theme::midnight(), Theme::Dark, Theme::Light] {
            let tones = Tones::from_theme(&theme);
            let style = slider_style(&theme, slider::Status::Active);
            assert_ne!(tones.bg_track, tones.bg_panel);
            assert_eq!(style.rail.backgrounds.1, tones.bg_track.into());
        }
    }

    #[test]
    fn restricted_card_layers_match_the_card_border_radius() {
        let theme = Theme::Dark;
        let expected = corner_radius(tokens::RADIUS_CARD).into();
        assert_eq!(card(Kind::Link, false)(&theme).border.radius, expected);
        assert_eq!(
            restricted_backdrop(Kind::Link, 1.0)(&theme).border.radius,
            expected
        );
        assert_eq!(restricted_veil(1.0)(&theme).border.radius, expected);
    }
}
