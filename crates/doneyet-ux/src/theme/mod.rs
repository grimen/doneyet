use doneyet_core::model::{Conclusion, Phase};
use serde::{Deserialize, Serialize};

pub mod builtin;

pub use builtin::BuiltinTheme;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum InkColor {
    Black,
    Red,
    Green,
    Yellow,
    Blue,
    Magenta,
    Cyan,
    White,
    BrightBlack,
    BrightRed,
    BrightGreen,
    BrightYellow,
    BrightBlue,
    BrightMagenta,
    BrightCyan,
    BrightWhite,
    Rgb(u8, u8, u8),
}

impl InkColor {
    fn color(self) -> anstyle::Color {
        use anstyle::AnsiColor as Ansi;
        let ansi = match self {
            InkColor::Black => Ansi::Black,
            InkColor::Red => Ansi::Red,
            InkColor::Green => Ansi::Green,
            InkColor::Yellow => Ansi::Yellow,
            InkColor::Blue => Ansi::Blue,
            InkColor::Magenta => Ansi::Magenta,
            InkColor::Cyan => Ansi::Cyan,
            InkColor::White => Ansi::White,
            InkColor::BrightBlack => Ansi::BrightBlack,
            InkColor::BrightRed => Ansi::BrightRed,
            InkColor::BrightGreen => Ansi::BrightGreen,
            InkColor::BrightYellow => Ansi::BrightYellow,
            InkColor::BrightBlue => Ansi::BrightBlue,
            InkColor::BrightMagenta => Ansi::BrightMagenta,
            InkColor::BrightCyan => Ansi::BrightCyan,
            InkColor::BrightWhite => Ansi::BrightWhite,
            InkColor::Rgb(r, g, b) => return anstyle::Color::Rgb(anstyle::RgbColor(r, g, b)),
        };
        anstyle::Color::Ansi(ansi)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct Pen {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub color: Option<InkColor>,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub bold: bool,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub dimmed: bool,
}

impl Pen {
    pub const fn plain() -> Self {
        Self {
            color: None,
            bold: false,
            dimmed: false,
        }
    }

    pub const fn colored(color: InkColor) -> Self {
        Self {
            color: Some(color),
            bold: false,
            dimmed: false,
        }
    }

    pub const fn bold() -> Self {
        Self {
            color: None,
            bold: true,
            dimmed: false,
        }
    }

    pub const fn dimmed() -> Self {
        Self {
            color: None,
            bold: false,
            dimmed: true,
        }
    }

    pub const fn bold_colored(color: InkColor) -> Self {
        Self {
            color: Some(color),
            bold: true,
            dimmed: false,
        }
    }

    pub fn style(&self) -> anstyle::Style {
        let mut style = anstyle::Style::new();
        if let Some(color) = self.color {
            style = style.fg_color(Some(color.color()));
        }
        if self.bold {
            style = style.effects(anstyle::Effects::BOLD);
        }
        if self.dimmed {
            style = style.effects(anstyle::Effects::DIMMED);
        }
        style
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct GlyphSet {
    pub queued: char,
    pub waiting: char,
    pub in_progress: char,
    pub success: char,
    pub failure: char,
    pub cancelled: char,
    pub skipped: char,
    pub timed_out: char,
    pub startup_failure: char,
    pub action_required: char,
    pub neutral: char,
    pub stale: char,
    pub unknown_conclusion: char,
    pub unknown_phase: char,
}

impl Default for GlyphSet {
    fn default() -> Self {
        Self {
            queued: '○',
            waiting: '◌',
            in_progress: '◐',
            success: '✔',
            failure: '✖',
            cancelled: '⊘',
            skipped: '↷',
            timed_out: '⏱',
            startup_failure: '✖',
            action_required: '⚠',
            neutral: '●',
            stale: '●',
            unknown_conclusion: '✳',
            unknown_phase: '◌',
        }
    }
}

impl GlyphSet {
    pub fn glyph(&self, phase: &Phase) -> char {
        match phase {
            Phase::Queued => self.queued,
            Phase::Waiting => self.waiting,
            Phase::InProgress => self.in_progress,
            Phase::Done(conclusion) => self.conclusion_glyph(conclusion),
            Phase::Other(_) => self.unknown_phase,
        }
    }

    pub fn conclusion_glyph(&self, conclusion: &Conclusion) -> char {
        match conclusion {
            Conclusion::Success => self.success,
            Conclusion::Failure => self.failure,
            Conclusion::Cancelled => self.cancelled,
            Conclusion::Skipped => self.skipped,
            Conclusion::TimedOut => self.timed_out,
            Conclusion::StartupFailure => self.startup_failure,
            Conclusion::ActionRequired => self.action_required,
            Conclusion::Neutral => self.neutral,
            Conclusion::Stale => self.stale,
            Conclusion::Other(_) => self.unknown_conclusion,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct PhaseInk {
    pub queued: Pen,
    pub waiting: Pen,
    pub in_progress: Pen,
    pub success: Pen,
    pub failure: Pen,
    pub cancelled: Pen,
    pub skipped: Pen,
    pub timed_out: Pen,
    pub startup_failure: Pen,
    pub action_required: Pen,
    pub neutral: Pen,
    pub stale: Pen,
    pub unknown_conclusion: Pen,
    pub unknown_phase: Pen,
}

impl Default for PhaseInk {
    fn default() -> Self {
        Self {
            queued: Pen::dimmed(),
            waiting: Pen::dimmed(),
            in_progress: Pen::colored(InkColor::Yellow),
            success: Pen::colored(InkColor::Green),
            failure: Pen::colored(InkColor::Red),
            cancelled: Pen::colored(InkColor::Yellow),
            skipped: Pen::dimmed(),
            timed_out: Pen::colored(InkColor::Red),
            startup_failure: Pen::colored(InkColor::Red),
            action_required: Pen::colored(InkColor::Yellow),
            neutral: Pen::dimmed(),
            stale: Pen::dimmed(),
            unknown_conclusion: Pen::dimmed(),
            unknown_phase: Pen::colored(InkColor::Yellow),
        }
    }
}

impl PhaseInk {
    pub fn pen(&self, phase: &Phase) -> &Pen {
        match phase {
            Phase::Queued => &self.queued,
            Phase::Waiting => &self.waiting,
            Phase::InProgress => &self.in_progress,
            Phase::Done(conclusion) => self.conclusion_pen(conclusion),
            Phase::Other(_) => &self.unknown_phase,
        }
    }

    pub fn conclusion_pen(&self, conclusion: &Conclusion) -> &Pen {
        match conclusion {
            Conclusion::Success => &self.success,
            Conclusion::Failure => &self.failure,
            Conclusion::Cancelled => &self.cancelled,
            Conclusion::Skipped => &self.skipped,
            Conclusion::TimedOut => &self.timed_out,
            Conclusion::StartupFailure => &self.startup_failure,
            Conclusion::ActionRequired => &self.action_required,
            Conclusion::Neutral => &self.neutral,
            Conclusion::Stale => &self.stale,
            Conclusion::Other(_) => &self.unknown_conclusion,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct BarStyle {
    pub width: usize,
    pub filled: char,
    pub empty: char,
}

impl Default for BarStyle {
    fn default() -> Self {
        Self {
            width: 12,
            filled: '█',
            empty: '░',
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct TreeGlyphs {
    pub branch: char,
    pub last: char,
    pub dash: char,
}

impl Default for TreeGlyphs {
    fn default() -> Self {
        Self {
            branch: '├',
            last: '└',
            dash: '─',
        }
    }
}

impl TreeGlyphs {
    pub const fn ascii() -> Self {
        Self {
            branch: '|',
            last: '`',
            dash: '-',
        }
    }
}

/// Lines of the job graph views.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct GraphGlyphs {
    /// The columns view's lines, eleven characters in this order:
    /// `─│┌┐└┘├┤┬┴┼`. Missing characters fall back to these.
    pub lines: String,
}

impl Default for GraphGlyphs {
    fn default() -> Self {
        Self {
            lines: "─│┌┐└┘├┤┬┴┼".to_string(),
        }
    }
}

impl GraphGlyphs {
    pub fn ascii() -> Self {
        Self {
            lines: "-|+++++++++".to_string(),
        }
    }

    pub fn line(&self, index: usize) -> char {
        self.lines
            .chars()
            .nth(index)
            .or_else(|| GraphGlyphs::default().lines.chars().nth(index))
            .unwrap_or(' ')
    }
}

/// How output looks. Plain data: renderers read it, the engine and providers
/// never see it. Loadable from JSON; missing fields take the `classic` values.
/// Every outcome must stay distinguishable without colour.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Theme {
    /// One character per phase and conclusion.
    pub glyphs: GlyphSet,
    /// One pen per phase and conclusion.
    pub ink: PhaseInk,
    pub bar: BarStyle,
    /// The vertical line that continues a tree branch.
    pub connector: char,
    pub tree: TreeGlyphs,
    /// Lines of the job graph views (`--layout`, the `g` key).
    pub graph: GraphGlyphs,
    /// The repo name on the first line.
    pub emphasis: Pen,
    /// Between the parts of the first line: repo, workflow, title, run number.
    pub title_separator: char,
    /// Shown where a duration is unknown.
    pub no_duration: char,
    pub annotation: Pen,
    pub annotation_glyph: char,
    /// Frames that replace the in-progress glyph, one per redraw; empty for none.
    /// No frame may equal the queued or a finished glyph.
    pub spinner: String,
    /// Colours cycled over filled bar cells, rippling each redraw; empty for none.
    pub rainbow: Vec<InkColor>,
}

impl Default for Theme {
    fn default() -> Self {
        Self {
            glyphs: GlyphSet::default(),
            ink: PhaseInk::default(),
            bar: BarStyle::default(),
            connector: '│',
            tree: TreeGlyphs::default(),
            graph: GraphGlyphs::default(),
            emphasis: Pen::bold(),
            title_separator: '›',
            no_duration: '—',
            annotation: Pen::colored(InkColor::Yellow),
            annotation_glyph: '⚠',
            spinner: String::new(),
            rainbow: Vec::new(),
        }
    }
}

impl Theme {
    pub fn glyph_at(&self, phase: &Phase, tick: usize) -> char {
        let frames = self.spinner.chars().count();
        if *phase == Phase::InProgress && frames > 0 {
            self.spinner
                .chars()
                .nth(tick % frames)
                .unwrap_or(self.glyphs.in_progress)
        } else {
            self.glyphs.glyph(phase)
        }
    }

    pub fn ascii() -> Self {
        builtin::ascii::theme()
    }
}

pub const BUILTIN_THEMES: &[&str] = &builtin::NAMES;

pub const RANDOM_THEME: &str = "random";

pub fn pick_theme(seed: u64) -> &'static str {
    BUILTIN_THEMES[(seed % BUILTIN_THEMES.len() as u64) as usize]
}

pub fn pick_random_theme() -> &'static str {
    let nanos = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|elapsed| elapsed.subsec_nanos() as u64 ^ elapsed.as_secs())
        .unwrap_or(0);
    pick_theme(nanos ^ u64::from(std::process::id()))
}

pub fn theme_by_name(name: &str) -> Option<Theme> {
    builtin::find(name)
}

#[derive(Debug, thiserror::Error)]
pub enum ThemeLoadError {
    #[error(
        "theme file {path:?} does not exist (built-in themes: {builtins}, or random)",
        builtins = BUILTIN_THEMES.join(", ")
    )]
    FileNotFound { path: String },
    #[error("invalid theme in {path:?}: {source}")]
    Invalid {
        path: String,
        #[source]
        source: serde_json::Error,
    },
}

pub fn load_theme(spec: &str) -> Result<Theme, ThemeLoadError> {
    let spec = if spec == RANDOM_THEME {
        pick_random_theme()
    } else {
        spec
    };
    if let Some(theme) = theme_by_name(spec) {
        return Ok(theme);
    }
    let contents = std::fs::read_to_string(spec).map_err(|_| ThemeLoadError::FileNotFound {
        path: spec.to_string(),
    })?;
    serde_json::from_str(&contents).map_err(|source| ThemeLoadError::Invalid {
        path: spec.to_string(),
        source,
    })
}
