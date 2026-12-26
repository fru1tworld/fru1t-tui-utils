use ratatui::style::Color;
pub use tui_kit::appearance::Appearance;
use two_face::theme::EmbeddedThemeName;

pub const DEFAULT: Appearance = Appearance::Light;

pub struct Palette {
    pub added: Color,
    pub removed: Color,
    pub added_word: Color,
    pub removed_word: Color,
    pub selection: Color,
    pub brackets: [Color; 6],
    pub syntax: EmbeddedThemeName,
}

const DARK: Palette = Palette {
    added: Color::Rgb(24, 48, 34),
    removed: Color::Rgb(54, 29, 35),
    added_word: Color::Rgb(40, 88, 59),
    removed_word: Color::Rgb(100, 44, 54),
    selection: Color::DarkGray,
    brackets: [
        Color::Rgb(235, 203, 139),
        Color::Rgb(180, 142, 173),
        Color::Rgb(136, 192, 208),
        Color::Rgb(208, 135, 112),
        Color::Rgb(129, 161, 193),
        Color::Rgb(163, 190, 140),
    ],
    syntax: EmbeddedThemeName::Nord,
};

const LIGHT: Palette = Palette {
    added: Color::Rgb(230, 255, 236),
    removed: Color::Rgb(255, 235, 233),
    added_word: Color::Rgb(171, 242, 188),
    removed_word: Color::Rgb(255, 193, 192),
    selection: Color::Rgb(208, 215, 222),
    brackets: [
        Color::Rgb(154, 103, 0),
        Color::Rgb(130, 80, 223),
        Color::Rgb(9, 105, 218),
        Color::Rgb(188, 76, 0),
        Color::Rgb(17, 99, 41),
        Color::Rgb(207, 34, 46),
    ],
    syntax: EmbeddedThemeName::Github,
};

impl Palette {
    pub fn of(appearance: Appearance) -> &'static Self {
        match appearance {
            Appearance::Dark => &DARK,
            Appearance::Light => &LIGHT,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn light_is_the_default_and_each_theme_has_its_own_palette() {
        assert_eq!(DEFAULT, Appearance::Light);
        assert_eq!(Palette::of(DEFAULT).syntax, EmbeddedThemeName::Github);
        assert_eq!(
            Palette::of(DEFAULT.toggled()).syntax,
            EmbeddedThemeName::Nord
        );
    }
}
