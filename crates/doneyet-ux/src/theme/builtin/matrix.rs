use super::BuiltinTheme;
use crate::theme::{BarStyle, GlyphSet, GraphGlyphs, InkColor, Pen, PhaseInk, Theme, TreeGlyphs};

pub const BUILTIN: BuiltinTheme = BuiltinTheme {
    name: "matrix",
    build: theme,
};

pub fn theme() -> Theme {
    use InkColor::Rgb;
    let code = Pen::bold_colored(Rgb(0, 255, 65));
    let trace = Pen::colored(Rgb(0, 143, 17));
    let idle = Pen::colored(Rgb(0, 100, 0));
    let red_pill = Pen::bold_colored(Rgb(255, 40, 40));
    let blue_pill = Pen::colored(Rgb(60, 120, 255));
    Theme {
        glyphs: GlyphSet {
            queued: '·',
            waiting: '·',
            success: '✓',
            failure: '✗',
            startup_failure: '✗',
            skipped: '-',
            ..GlyphSet::default()
        },
        ink: PhaseInk {
            queued: idle,
            waiting: idle,
            in_progress: code,
            success: trace,
            failure: red_pill,
            timed_out: red_pill,
            startup_failure: red_pill,
            cancelled: blue_pill,
            action_required: code,
            skipped: Pen::dimmed(),
            neutral: idle,
            stale: idle,
            unknown_conclusion: idle,
            unknown_phase: idle,
        },
        bar: BarStyle {
            width: 16,
            filled: '█',
            empty: '░',
        },
        connector: '┆',
        tree: TreeGlyphs::default(),
        graph: GraphGlyphs::default(),
        emphasis: code,
        title_separator: ':',
        no_duration: '-',
        annotation: code,
        annotation_glyph: '!',
        spinner: "ｱｶｻﾀﾅﾊﾏﾔﾗﾜ".to_string(),
        rainbow: vec![
            Rgb(0, 59, 0),
            Rgb(0, 100, 0),
            Rgb(0, 143, 17),
            Rgb(0, 200, 40),
            Rgb(0, 255, 65),
            Rgb(180, 255, 180),
        ],
    }
}
