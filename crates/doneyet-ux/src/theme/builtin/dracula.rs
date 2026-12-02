use super::BuiltinTheme;
use crate::theme::{InkColor, Pen, PhaseInk, Theme};

pub const BUILTIN: BuiltinTheme = BuiltinTheme {
    name: "dracula",
    build: theme,
};

pub fn theme() -> Theme {
    use InkColor::Rgb;
    let green = Pen::colored(Rgb(80, 250, 123));
    let red = Pen::bold_colored(Rgb(255, 85, 85));
    let yellow = Pen::colored(Rgb(241, 250, 140));
    let orange = Pen::colored(Rgb(255, 184, 108));
    let comment = Pen::colored(Rgb(98, 114, 164));
    Theme {
        ink: PhaseInk {
            queued: comment,
            waiting: comment,
            in_progress: yellow,
            success: green,
            failure: red,
            cancelled: orange,
            skipped: comment,
            timed_out: red,
            startup_failure: red,
            action_required: orange,
            neutral: comment,
            stale: comment,
            unknown_conclusion: comment,
            unknown_phase: yellow,
        },
        emphasis: Pen::bold_colored(Rgb(189, 147, 249)),
        annotation: Pen::colored(Rgb(255, 121, 198)),
        spinner: "◜◠◝◞◡◟".to_string(),
        ..Theme::default()
    }
}
