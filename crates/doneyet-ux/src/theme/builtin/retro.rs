use super::BuiltinTheme;
use crate::theme::{BarStyle, GraphGlyphs, InkColor, Pen, PhaseInk, Theme, TreeGlyphs};

pub const BUILTIN: BuiltinTheme = BuiltinTheme {
    name: "retro",
    build: theme,
};

pub fn theme() -> Theme {
    use InkColor::*;
    let phosphor = Pen::colored(Green);
    let bright = Pen::bold_colored(BrightGreen);
    Theme {
        glyphs: super::ascii::theme().glyphs,
        ink: PhaseInk {
            queued: phosphor,
            waiting: phosphor,
            in_progress: bright,
            success: phosphor,
            failure: bright,
            cancelled: phosphor,
            skipped: Pen::dimmed(),
            timed_out: bright,
            startup_failure: bright,
            action_required: bright,
            neutral: Pen::dimmed(),
            stale: Pen::dimmed(),
            unknown_conclusion: Pen::dimmed(),
            unknown_phase: phosphor,
        },
        bar: BarStyle {
            width: 12,
            filled: '▓',
            empty: '░',
        },
        connector: ':',
        tree: TreeGlyphs::ascii(),
        graph: GraphGlyphs::ascii(),
        emphasis: bright,
        title_separator: ':',
        no_duration: '-',
        annotation: bright,
        annotation_glyph: '!',
        spinner: "<^>v".to_string(),
        rainbow: Vec::new(),
    }
}
