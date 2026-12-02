use super::Theme;

pub mod ascii;
pub mod classic;
pub mod default;
pub mod dracula;
pub mod matrix;
pub mod mono;
pub mod neon;
pub mod nyan;
pub mod retro;

#[derive(Debug, Clone, Copy)]
pub struct BuiltinTheme {
    pub name: &'static str,
    pub build: fn() -> Theme,
}

pub const ALL: &[BuiltinTheme] = &[
    default::BUILTIN,
    classic::BUILTIN,
    ascii::BUILTIN,
    neon::BUILTIN,
    mono::BUILTIN,
    retro::BUILTIN,
    dracula::BUILTIN,
    nyan::BUILTIN,
    matrix::BUILTIN,
];

pub const NAMES: [&str; ALL.len()] = {
    let mut names = [""; ALL.len()];
    let mut index = 0;
    while index < names.len() {
        names[index] = ALL[index].name;
        index += 1;
    }
    names
};

pub fn find(name: &str) -> Option<Theme> {
    ALL.iter()
        .find(|builtin| builtin.name == name)
        .map(|builtin| (builtin.build)())
}
