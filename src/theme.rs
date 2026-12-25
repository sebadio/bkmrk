//! The selectable themes: bkmrk's midnight palette plus iced's built-ins.

use iced::Theme;
use iced::theme::palette::Seed;

/// Name of the custom theme that ships as the default.
pub const DEFAULT_NAME: &str = "bkmrk Midnight";

/// The original midnight ink and amber palette.
pub fn midnight() -> Theme {
    Theme::custom(
        DEFAULT_NAME,
        Seed {
            background: iced::Color::from_rgb8(0x0B, 0x10, 0x17),
            text: iced::Color::from_rgb8(0xEC, 0xF2, 0xF8),
            primary: iced::Color::from_rgb8(0xF2, 0xB5, 0x44),
            success: iced::Color::from_rgb8(0x63, 0xD3, 0x9B),
            warning: iced::Color::from_rgb8(0xF2, 0xB5, 0x44),
            danger: iced::Color::from_rgb8(0xF6, 0x7B, 0x7B),
        },
    )
}

/// Every theme in the picker: Midnight first, then all of iced's built-ins.
pub fn catalog() -> Vec<Theme> {
    let mut themes = Vec::with_capacity(Theme::ALL.len() + 1);
    themes.push(midnight());
    themes.extend(Theme::ALL.iter().cloned());
    themes
}

/// Display name of a theme, also used as its persisted identifier.
pub fn name(theme: &Theme) -> String {
    theme.to_string()
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashSet;

    #[test]
    fn catalog_starts_with_midnight_and_includes_every_iced_theme() {
        let themes = catalog();
        assert_eq!(themes.len(), Theme::ALL.len() + 1);
        assert_eq!(name(&themes[0]), DEFAULT_NAME);

        let names: HashSet<String> = themes.iter().map(name).collect();
        assert_eq!(names.len(), themes.len(), "theme names must be unique ids");
        assert!(names.contains("Nord"));
        assert!(names.contains("Catppuccin Latte"));
    }
}
