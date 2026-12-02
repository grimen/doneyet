use super::BuiltinTheme;
use crate::theme::{BarStyle, GlyphSet, GraphGlyphs, Theme, TreeGlyphs};

pub const BUILTIN: BuiltinTheme = BuiltinTheme {
    name: "ascii",
    build: theme,
};

pub fn theme() -> Theme {
    Theme {
        glyphs: GlyphSet {
            queued: '.',
            waiting: '~',
            in_progress: '>',
            success: '+',
            failure: 'x',
            cancelled: '/',
            skipped: '-',
            timed_out: 'T',
            startup_failure: 'x',
            action_required: '!',
            neutral: '*',
            stale: '*',
            unknown_conclusion: '?',
            unknown_phase: '~',
        },
        bar: BarStyle {
            width: 12,
            filled: '#',
            empty: '.',
        },
        connector: '|',
        tree: TreeGlyphs::ascii(),
        graph: GraphGlyphs::ascii(),
        title_separator: '>',
        no_duration: '-',
        annotation_glyph: '!',
        ..Theme::default()
    }
}
