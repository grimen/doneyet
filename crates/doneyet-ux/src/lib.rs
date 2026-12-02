pub mod format;
pub mod glyph;
pub mod layout;
pub mod record;
pub mod renderer;
pub mod replay;
pub mod theme;
pub mod writer;

pub use layout::{JobLayout, LayoutSwitch};
pub use record::{JsonlRenderer, TeeRenderer};
pub use renderer::{
    InlineRedraw, SizeSource, TermRenderer, board_frame, board_frame_at, board_frame_with,
    color_from_env, fit_frame, inline_frame, runs_table, runs_table_at, runs_table_with,
    stdout_color,
};
pub use replay::{ReplayError, ReplayEvent, frame_deltas, parse_records, read_records};
pub use theme::{
    BUILTIN_THEMES, BarStyle, GlyphSet, GraphGlyphs, InkColor, Pen, PhaseInk, Theme,
    ThemeLoadError, TreeGlyphs, load_theme, theme_by_name,
};
