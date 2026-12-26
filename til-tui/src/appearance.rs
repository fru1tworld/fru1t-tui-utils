use ratatui::style::Color;
use tui_kit::appearance::Appearance;

pub(crate) const DEFAULT_APPEARANCE: Appearance = Appearance::Dark;

pub(crate) struct Palette {
    pub(crate) accent: Color,
    pub(crate) today: Color,
    pub(crate) status: Color,
}

const DARK: Palette = Palette {
    accent: Color::Cyan,
    today: Color::Yellow,
    status: Color::Yellow,
};

const LIGHT: Palette = Palette {
    accent: Color::Rgb(9, 105, 218),
    today: Color::Rgb(154, 103, 0),
    status: Color::Rgb(188, 76, 0),
};

pub(crate) fn palette(appearance: Appearance) -> &'static Palette {
    match appearance {
        Appearance::Dark => &DARK,
        Appearance::Light => &LIGHT,
    }
}
