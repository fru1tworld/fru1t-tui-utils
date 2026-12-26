use ratatui::style::Color;
use tui_kit::appearance::Appearance;

pub(crate) const DEFAULT_APPEARANCE: Appearance = Appearance::Dark;

pub(crate) struct Palette {
    /// App title, the active tab, and the keys in the help panel.
    pub(crate) accent: Color,
    /// Status line under the key hints.
    pub(crate) status: Color,
    /// Input borders and the markers for a held Tab or an active filter.
    pub(crate) attention: Color,
    /// Checked boxes and fully completed progress.
    pub(crate) done: Color,
}

const DARK: Palette = Palette {
    accent: Color::Cyan,
    status: Color::Yellow,
    attention: Color::Yellow,
    done: Color::Green,
};

const LIGHT: Palette = Palette {
    accent: Color::Rgb(9, 105, 218),
    status: Color::Rgb(188, 76, 0),
    attention: Color::Rgb(154, 103, 0),
    done: Color::Rgb(26, 127, 55),
};

pub(crate) fn palette(appearance: Appearance) -> &'static Palette {
    match appearance {
        Appearance::Dark => &DARK,
        Appearance::Light => &LIGHT,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dark_palette_keeps_the_original_terminal_colors() {
        let dark = palette(Appearance::Dark);
        assert_eq!(
            (dark.accent, dark.status, dark.attention, dark.done),
            (Color::Cyan, Color::Yellow, Color::Yellow, Color::Green)
        );
    }

    #[test]
    fn light_palette_avoids_the_colors_that_wash_out_on_white() {
        let light = palette(Appearance::Light);
        for color in [light.accent, light.status, light.attention, light.done] {
            assert!(matches!(color, Color::Rgb(..)), "{color:?}");
        }
    }
}
