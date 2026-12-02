use super::BuiltinTheme;
use crate::theme::{BarStyle, GlyphSet, Theme};

pub const BUILTIN: BuiltinTheme = BuiltinTheme {
    name: "default",
    build: theme,
};

pub fn theme() -> Theme {
    Theme {
        glyphs: GlyphSet {
            queued: '○',
            waiting: '○',
            in_progress: '◉',
            success: '●',
            failure: '✖',
            cancelled: '⊘',
            skipped: '○',
            timed_out: '◷',
            startup_failure: '✖',
            action_required: '◍',
            neutral: '●',
            stale: '●',
            unknown_conclusion: '●',
            unknown_phase: '○',
        },
        bar: BarStyle {
            width: 12,
            filled: '•',
            empty: '·',
        },
        connector: '┆',
        title_separator: '·',
        annotation_glyph: '•',
        spinner: "◌◎◉◎".to_string(),
        ..Theme::default()
    }
}
