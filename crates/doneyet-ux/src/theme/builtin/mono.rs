use super::BuiltinTheme;
use crate::theme::{BarStyle, Pen, PhaseInk, Theme};

pub const BUILTIN: BuiltinTheme = BuiltinTheme {
    name: "mono",
    build: theme,
};

pub fn theme() -> Theme {
    let plain = Pen::plain();
    Theme {
        ink: PhaseInk {
            queued: plain,
            waiting: plain,
            in_progress: Pen::bold(),
            success: plain,
            failure: Pen::bold(),
            cancelled: plain,
            skipped: Pen::dimmed(),
            timed_out: Pen::bold(),
            startup_failure: Pen::bold(),
            action_required: Pen::bold(),
            neutral: Pen::dimmed(),
            stale: Pen::dimmed(),
            unknown_conclusion: Pen::dimmed(),
            unknown_phase: plain,
        },
        bar: BarStyle {
            width: 12,
            filled: '■',
            empty: '□',
        },
        annotation: Pen::bold(),
        spinner: "◐◓◑◒".to_string(),
        ..Theme::default()
    }
}
