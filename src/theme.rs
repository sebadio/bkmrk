//! The selectable themes: bkmrk's midnight palette plus iced's built-ins.

use iced::Theme;
use iced::theme::palette::Seed;
use serde::{Deserialize, Serialize};

/// Name of the custom theme that ships as the default.
pub const DEFAULT_NAME: &str = "bkmrk Midnight";

/// Stable identifier for every selectable theme, persisted in settings.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ThemeId {
    #[default]
    Midnight,
    Light,
    Dark,
    Dracula,
    Nord,
    SolarizedLight,
    SolarizedDark,
    GruvboxLight,
    GruvboxDark,
    CatppuccinLatte,
    CatppuccinFrappe,
    CatppuccinMacchiato,
    CatppuccinMocha,
    TokyoNight,
    TokyoNightStorm,
    TokyoNightLight,
    KanagawaWave,
    KanagawaDragon,
    KanagawaLotus,
    Moonfly,
    Nightfly,
    Oxocarbon,
    Ferra,
}

impl ThemeId {
    /// Every theme id in catalog order.
    pub const ALL: [Self; 23] = [
        Self::Midnight,
        Self::Light,
        Self::Dark,
        Self::Dracula,
        Self::Nord,
        Self::SolarizedLight,
        Self::SolarizedDark,
        Self::GruvboxLight,
        Self::GruvboxDark,
        Self::CatppuccinLatte,
        Self::CatppuccinFrappe,
        Self::CatppuccinMacchiato,
        Self::CatppuccinMocha,
        Self::TokyoNight,
        Self::TokyoNightStorm,
        Self::TokyoNightLight,
        Self::KanagawaWave,
        Self::KanagawaDragon,
        Self::KanagawaLotus,
        Self::Moonfly,
        Self::Nightfly,
        Self::Oxocarbon,
        Self::Ferra,
    ];

    /// Stable catalog index for this id.
    pub fn index(self) -> usize {
        Self::ALL
            .iter()
            .position(|candidate| *candidate == self)
            .unwrap_or(0)
    }

    /// Stable id for a catalog index, if it exists.
    pub fn from_index(index: usize) -> Option<Self> {
        Self::ALL.get(index).copied()
    }

    /// Display name, also matching the legacy persisted name.
    pub fn name(self) -> &'static str {
        match self {
            Self::Midnight => DEFAULT_NAME,
            Self::Light => "Light",
            Self::Dark => "Dark",
            Self::Dracula => "Dracula",
            Self::Nord => "Nord",
            Self::SolarizedLight => "Solarized Light",
            Self::SolarizedDark => "Solarized Dark",
            Self::GruvboxLight => "Gruvbox Light",
            Self::GruvboxDark => "Gruvbox Dark",
            Self::CatppuccinLatte => "Catppuccin Latte",
            Self::CatppuccinFrappe => "Catppuccin Frappé",
            Self::CatppuccinMacchiato => "Catppuccin Macchiato",
            Self::CatppuccinMocha => "Catppuccin Mocha",
            Self::TokyoNight => "Tokyo Night",
            Self::TokyoNightStorm => "Tokyo Night Storm",
            Self::TokyoNightLight => "Tokyo Night Light",
            Self::KanagawaWave => "Kanagawa Wave",
            Self::KanagawaDragon => "Kanagawa Dragon",
            Self::KanagawaLotus => "Kanagawa Lotus",
            Self::Moonfly => "Moonfly",
            Self::Nightfly => "Nightfly",
            Self::Oxocarbon => "Oxocarbon",
            Self::Ferra => "Ferra",
        }
    }

    /// Resolve a legacy display name to its stable id.
    pub fn from_name(name: &str) -> Option<Self> {
        Self::ALL
            .iter()
            .copied()
            .find(|candidate| candidate.name() == name)
    }
}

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

/// Display name of a theme, used for display and legacy persisted names.
pub fn name(theme: &Theme) -> String {
    theme.to_string()
}

/// Resolve the active catalog index from the stable id, falling back to the
/// legacy display name for settings files written before ids existed.
pub fn resolve_index(theme_id: Option<ThemeId>, legacy_name: &str) -> usize {
    theme_id
        .map(ThemeId::index)
        .or_else(|| ThemeId::from_name(legacy_name).map(ThemeId::index))
        .unwrap_or(0)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashSet;

    #[test]
    fn catalog_starts_with_midnight_and_includes_every_iced_theme() {
        let themes = catalog();
        assert_eq!(themes.len(), Theme::ALL.len() + 1);
        assert_eq!(themes.len(), ThemeId::ALL.len());
        assert_eq!(name(&themes[0]), DEFAULT_NAME);

        for (theme, id) in themes.iter().zip(ThemeId::ALL) {
            assert_eq!(name(theme), id.name());
            assert_eq!(
                id.index(),
                ThemeId::ALL.iter().position(|item| *item == id).unwrap()
            );
        }

        let names: HashSet<String> = themes.iter().map(name).collect();
        assert_eq!(names.len(), themes.len(), "theme names must be unique ids");
        assert!(names.contains("Nord"));
        assert!(names.contains("Catppuccin Latte"));
    }

    #[test]
    fn legacy_names_resolve_when_no_stable_id_is_saved() {
        assert_eq!(resolve_index(None, "Light"), ThemeId::Light.index());
        assert_eq!(
            resolve_index(Some(ThemeId::Nord), "Light"),
            ThemeId::Nord.index()
        );
        assert_eq!(resolve_index(None, "unknown"), 0);
    }
}
