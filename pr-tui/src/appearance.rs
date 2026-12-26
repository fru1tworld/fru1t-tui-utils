//! 다크·라이트 테마와 테마별 색.

use ratatui::style::Color;
use tui_kit::appearance::Appearance;

/// 저장된 테마가 없을 때 쓰는 테마.
pub(crate) const DEFAULT: Appearance = Appearance::Dark;

pub(crate) struct Palette {
    /// 제목 줄의 범위, 키 힌트, 고른 참조.
    pub(crate) accent: Color,
    pub(crate) stack: Color,
    pub(crate) comment: Color,
    pub(crate) reference: Color,
    /// 상태 줄과 불러오는 중 표시.
    pub(crate) notice: Color,
    /// 오류와 미해결 스레드.
    pub(crate) danger: Color,
}

const DARK: Palette = Palette {
    accent: Color::Cyan,
    stack: Color::Magenta,
    comment: Color::Cyan,
    reference: Color::Green,
    notice: Color::Yellow,
    danger: Color::Red,
};

/// 흰 배경에서 흐려지는 cyan, yellow 대신 대비가 큰 색을 쓴다.
const LIGHT: Palette = Palette {
    accent: Color::Rgb(9, 105, 218),
    stack: Color::Rgb(130, 80, 223),
    comment: Color::Rgb(17, 99, 41),
    reference: Color::Rgb(188, 76, 0),
    notice: Color::Rgb(154, 103, 0),
    danger: Color::Rgb(207, 34, 46),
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
    fn the_default_theme_keeps_the_original_terminal_colors() {
        let dark = palette(DEFAULT);

        assert_eq!(
            (
                dark.accent,
                dark.stack,
                dark.comment,
                dark.notice,
                dark.danger
            ),
            (
                Color::Cyan,
                Color::Magenta,
                Color::Cyan,
                Color::Yellow,
                Color::Red
            )
        );
    }

    #[test]
    fn the_light_theme_avoids_colors_that_fade_on_white() {
        let light = palette(Appearance::Light);

        for color in [
            light.accent,
            light.stack,
            light.comment,
            light.reference,
            light.notice,
            light.danger,
        ] {
            assert!(matches!(color, Color::Rgb(..)), "{color:?}");
        }
    }
}
