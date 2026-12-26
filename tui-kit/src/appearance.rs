//! Dark and light theme choice; each app maps it to its own palette.

use rusqlite::{Connection, Result};

use crate::sqlite;

/// Key under which [`load`] and [`save`] keep the theme in a settings table.
pub const SETTING_KEY: &str = "appearance";

/// Color theme the user picked. There is no `Default`; each app chooses its own fallback.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Appearance {
    Dark,
    Light,
}

impl Appearance {
    pub const ALL: [Self; 2] = [Self::Dark, Self::Light];

    /// The other theme.
    pub fn toggled(self) -> Self {
        match self {
            Self::Dark => Self::Light,
            Self::Light => Self::Dark,
        }
    }

    /// Stable identifier used for storage and CLI flags.
    pub fn label(self) -> &'static str {
        match self {
            Self::Dark => "dark",
            Self::Light => "light",
        }
    }

    /// Name shown to the user.
    pub fn display_name(self) -> &'static str {
        match self {
            Self::Dark => "다크",
            Self::Light => "라이트",
        }
    }

    /// Inverse of [`label`](Self::label).
    pub fn from_label(label: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|theme| theme.label() == label)
    }
}

/// Reads the saved theme from the `settings` table, or `None` when unset or unrecognized.
pub fn load(connection: &Connection) -> Result<Option<Appearance>> {
    let label = sqlite::setting(connection, SETTING_KEY)?;
    Ok(label.as_deref().and_then(Appearance::from_label))
}

/// Saves the theme to the `settings` table.
pub fn save(connection: &Connection, appearance: Appearance) -> Result<()> {
    sqlite::set_setting(connection, SETTING_KEY, appearance.label())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn labels_round_trip() {
        for appearance in Appearance::ALL {
            assert_eq!(Appearance::from_label(appearance.label()), Some(appearance));
        }
        assert_eq!(Appearance::from_label("sepia"), None);
    }

    #[test]
    fn toggling_twice_returns_to_the_same_theme() {
        assert_eq!(Appearance::Dark.toggled(), Appearance::Light);
        assert_eq!(Appearance::Light.toggled().toggled(), Appearance::Light);
    }

    #[test]
    fn display_names_are_korean() {
        assert_eq!(Appearance::Dark.display_name(), "다크");
        assert_eq!(Appearance::Light.display_name(), "라이트");
    }

    #[test]
    fn saved_theme_round_trips_and_overwrites() {
        let connection = Connection::open_in_memory().unwrap();
        sqlite::create_settings_table(&connection).unwrap();

        assert_eq!(load(&connection).unwrap(), None);
        save(&connection, Appearance::Light).unwrap();
        assert_eq!(load(&connection).unwrap(), Some(Appearance::Light));
        save(&connection, Appearance::Dark).unwrap();
        assert_eq!(load(&connection).unwrap(), Some(Appearance::Dark));
    }

    #[test]
    fn unrecognized_saved_label_reads_as_unset() {
        let connection = Connection::open_in_memory().unwrap();
        sqlite::create_settings_table(&connection).unwrap();
        sqlite::set_setting(&connection, SETTING_KEY, "sepia").unwrap();

        assert_eq!(load(&connection).unwrap(), None);
    }
}
