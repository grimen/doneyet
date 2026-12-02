use super::BuiltinTheme;
use crate::theme::{BarStyle, GlyphSet, InkColor, Pen, PhaseInk, Theme};

pub const BUILTIN: BuiltinTheme = BuiltinTheme {
    name: "nyan",
    build: theme,
};

pub fn theme() -> Theme {
    use InkColor::Rgb;
    let pink = Pen::bold_colored(Rgb(255, 153, 204));
    let star = Pen::colored(Rgb(255, 255, 153));
    Theme {
        glyphs: GlyphSet {
            queued: '☆',
            waiting: '☆',
            success: '★',
            skipped: '·',
            neutral: '·',
            stale: '·',
            ..GlyphSet::default()
        },
        ink: PhaseInk {
            queued: star,
            waiting: star,
            in_progress: pink,
            success: Pen::colored(Rgb(144, 213, 150)),
            failure: Pen::bold_colored(Rgb(235, 100, 100)),
            timed_out: Pen::bold_colored(Rgb(235, 100, 100)),
            startup_failure: Pen::bold_colored(Rgb(235, 100, 100)),
            cancelled: Pen::colored(Rgb(240, 180, 110)),
            action_required: Pen::colored(Rgb(240, 180, 110)),
            ..PhaseInk::default()
        },
        bar: BarStyle {
            width: 16,
            filled: '━',
            empty: '·',
        },
        connector: '┊',
        emphasis: pink,
        title_separator: '~',
        annotation: pink,
        annotation_glyph: '✶',
        spinner: "✧✦✶✦".to_string(),
        rainbow: vec![
            Rgb(240, 128, 128),
            Rgb(240, 180, 110),
            Rgb(238, 221, 130),
            Rgb(144, 213, 150),
            Rgb(125, 180, 230),
            Rgb(176, 140, 220),
        ],
        ..Theme::default()
    }
}
