use super::BuiltinTheme;
use crate::theme::Theme;

pub const BUILTIN: BuiltinTheme = BuiltinTheme {
    name: "classic",
    build: Theme::default,
};
