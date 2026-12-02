use super::BuiltinTheme;
use crate::theme::{BarStyle, GlyphSet, GraphGlyphs, InkColor, Pen, PhaseInk, Theme, TreeGlyphs};

pub const BUILTIN: BuiltinTheme = BuiltinTheme {
    name: "neon",
    build: theme,
};

pub fn theme() -> Theme {
    use InkColor::*;
    Theme {
        glyphs: GlyphSet {
            queued: '·',
            success: '✓',
            failure: '✗',
            startup_failure: '✗',
            ..GlyphSet::default()
        },
        ink: PhaseInk {
            queued: Pen::dimmed(),
            waiting: Pen::dimmed(),
            in_progress: Pen::bold_colored(BrightYellow),
            success: Pen::bold_colored(BrightGreen),
            failure: Pen::bold_colored(BrightRed),
            cancelled: Pen::colored(BrightMagenta),
            timed_out: Pen::bold_colored(BrightRed),
            startup_failure: Pen::bold_colored(BrightRed),
            action_required: Pen::colored(BrightYellow),
            unknown_phase: Pen::colored(BrightYellow),
            ..PhaseInk::default()
        },
        bar: BarStyle {
            width: 14,
            filled: '━',
            empty: '─',
        },
        connector: '┃',
        tree: TreeGlyphs {
            branch: '┣',
            last: '┗',
            dash: '━',
        },
        graph: GraphGlyphs {
            lines: "━┃┏┓┗┛┣┫┳┻╋".to_string(),
        },
        emphasis: Pen::bold_colored(BrightMagenta),
        title_separator: '»',
        annotation: Pen::colored(BrightYellow),
        annotation_glyph: '▲',
        spinner: "⠋⠙⠹⠸⠼⠴⠦⠧⠇⠏".to_string(),
        ..Theme::default()
    }
}
