use super::JobLayout;

mod boxes;
mod columns;
mod graph;
mod stages;

pub struct BuiltinLayout {
    pub name: &'static str,
    pub layout: &'static dyn JobLayout,
}

pub const ALL: [BuiltinLayout; 3] = [stages::BUILTIN, columns::BUILTIN, boxes::BUILTIN];
