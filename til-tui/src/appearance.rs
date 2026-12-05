use ratatui::style::Color;

#[derive(Clone, Copy, Default, Debug, PartialEq, Eq)]
pub(crate) enum Appearance {
    #[default]
    Dark,
    Light,
}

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

impl Appearance {
    const ALL: [Self; 2] = [Self::Dark, Self::Light];

    pub(crate) fn toggled(self) -> Self {
        match self {
            Self::Dark => Self::Light,
            Self::Light => Self::Dark,
        }
    }

    pub(crate) fn label(self) -> &'static str {
        match self {
            Self::Dark => "dark",
            Self::Light => "light",
        }
    }

    pub(crate) fn display_name(self) -> &'static str {
        match self {
            Self::Dark => "다크",
            Self::Light => "라이트",
        }
    }

    pub(crate) fn from_label(label: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|theme| theme.label() == label)
    }

    pub(crate) fn palette(self) -> &'static Palette {
        match self {
            Self::Dark => &DARK,
            Self::Light => &LIGHT,
        }
    }
}
