use std::io::{IsTerminal, Write};

use doneyet_core::event::DomainEvent;
use doneyet_core::graph::arrange;
use doneyet_core::model::{Conclusion, Job, Outcome, Phase, RunsPage, Step, World};
use doneyet_core::ports::{RenderError, RenderResult, Renderer};
use jiff::Timestamp;
use unicode_width::UnicodeWidthStr;

use crate::format::{bar_string_chars, conclusion_word, fit, format_duration, pad_to, phase_label};
use crate::layout::{JobLayout, JobView, LayoutSwitch, Row};
use crate::theme::{Pen, Theme};

const DURATION_COL: usize = 7;
const TREE_INDENT: usize = 3;
const MAX_NAME_COL: usize = 32;

pub(crate) struct Palette {
    pub(crate) enabled: bool,
}

impl Palette {
    pub(crate) fn paint(&self, pen: &Pen, text: &str) -> String {
        if self.enabled {
            format!("{}{text}{}", pen.style().render(), anstyle::Reset.render())
        } else {
            text.to_string()
        }
    }
}

struct Metrics {
    name_col: usize,
    bar_width: usize,
    max_seconds: i64,
    width: usize,
}

impl Metrics {
    fn compute(world: &World, names: &[&str], theme: &Theme, width: usize, now: Timestamp) -> Self {
        let name_col = name_column_width(names.iter().copied(), width);
        Self {
            name_col,
            bar_width: bar_width_for(width, name_col, theme.bar.width),
            max_seconds: max_job_seconds(world, now),
            width,
        }
    }
}

pub struct TermRenderer {
    writer: Box<dyn Write + Send>,
    theme: Theme,
    color: bool,
    width: usize,
    now: Box<dyn Fn() -> Timestamp + Send>,
    screen: Screen,
    tick: usize,
    last_world: Option<World>,
    layout: LayoutSwitch,
    size: Option<SizeSource>,
}

impl TermRenderer {
    pub fn new(
        writer: Box<dyn Write + Send>,
        color: bool,
        width: usize,
        now: Box<dyn Fn() -> Timestamp + Send>,
    ) -> Self {
        Self::with_theme(writer, Theme::default(), color, width, now)
    }

    pub fn with_theme(
        writer: Box<dyn Write + Send>,
        theme: Theme,
        color: bool,
        width: usize,
        now: Box<dyn Fn() -> Timestamp + Send>,
    ) -> Self {
        Self {
            writer,
            theme,
            color,
            width,
            now,
            screen: Screen::default(),
            tick: 0,
            last_world: None,
            layout: LayoutSwitch::default(),
            size: None,
        }
    }

    pub fn with_layout(mut self, layout: LayoutSwitch) -> Self {
        self.layout = layout;
        self
    }

    pub fn with_size(mut self, size: SizeSource) -> Self {
        self.size = Some(size);
        self
    }

    pub fn with_banner(mut self, banner: Option<String>) -> Self {
        self.screen.banner = banner;
        self
    }

    pub fn frame_text(world: &World, color: bool, width: usize, now: Timestamp) -> String {
        Self::frame_text_with(world, &Theme::default(), color, width, now)
    }

    pub fn frame_text_with(
        world: &World,
        theme: &Theme,
        color: bool,
        width: usize,
        now: Timestamp,
    ) -> String {
        Self::frame_text_at(world, theme, color, width, now, 0)
    }

    pub fn frame_text_at(
        world: &World,
        theme: &Theme,
        color: bool,
        width: usize,
        now: Timestamp,
        tick: usize,
    ) -> String {
        Self::frame_text_layout(
            world,
            theme,
            color,
            width,
            now,
            tick,
            LayoutSwitch::default().get(),
        )
    }

    pub fn frame_text_layout(
        world: &World,
        theme: &Theme,
        color: bool,
        width: usize,
        now: Timestamp,
        tick: usize,
        layout: &dyn JobLayout,
    ) -> String {
        let palette = Palette { enabled: color };
        let view = job_view(world, theme, &palette, (width, None), now, tick);
        layout.draw(&view).join("\n")
    }

    fn draw(&mut self, world: &World) -> RenderResult<()> {
        let size = self.size.as_ref().map_or((self.width, None), |size| size());
        let palette = Palette {
            enabled: self.color,
        };
        let now = (self.now)();
        let view = job_view(world, &self.theme, &palette, size, now, self.tick);
        let text = self.layout.get().draw(&view).join("\n");
        let out = self.screen.draw(&text, size, self.color);
        self.writer
            .write_all(out.as_bytes())
            .and_then(|_| self.writer.flush())
            .map_err(|e| RenderError(e.to_string()))
    }

    pub fn finish_text_with(outcome: &Outcome, theme: &Theme, color: bool) -> String {
        let palette = Palette { enabled: color };
        let pen = theme.ink.conclusion_pen(&outcome.conclusion);
        let glyph = theme.glyphs.conclusion_glyph(&outcome.conclusion);
        let glyph = palette.paint(pen, glyph.encode_utf8(&mut [0u8; 4]));
        let label = palette.paint(pen, &conclusion_word(&outcome.conclusion));
        format!("{glyph} {label}")
    }
}

impl Renderer for TermRenderer {
    fn render(&mut self, world: &World, _events: &[DomainEvent]) -> RenderResult<()> {
        let drawn = self.draw(world);
        self.tick = self.tick.wrapping_add(1);
        self.last_world = Some(world.clone());
        drawn
    }

    fn finish(&mut self, outcome: &Outcome) -> RenderResult<()> {
        if let Some(mut world) = self.last_world.take() {
            if !world.run.phase.is_terminal() {
                world.run.updated_at = (self.now)();
            }
            world.run.phase = Phase::Done(outcome.conclusion.clone());
            self.draw(&world)?;
            self.screen.lines = 0;
            return Ok(());
        }
        let summary = Self::finish_text_with(outcome, &self.theme, self.color);
        self.screen.lines = 0;
        self.writer
            .write_all(format!("{summary}\n").as_bytes())
            .and_then(|_| self.writer.flush())
            .map_err(|e| RenderError(e.to_string()))
    }
}

pub fn stdout_color() -> bool {
    color_from_env(
        |key| std::env::var(key).ok(),
        std::io::stdout().is_terminal(),
    )
}

pub fn color_from_env(var: impl Fn(&str) -> Option<String>, terminal: bool) -> bool {
    let set = |key: &str| var(key).filter(|value| !value.is_empty());
    if set("NO_COLOR").is_some() {
        return false;
    }
    if set("CLICOLOR_FORCE").is_some_and(|value| value != "0") {
        return true;
    }
    if set("TERM").as_deref() == Some("dumb") || set("CLICOLOR").as_deref() == Some("0") {
        return false;
    }
    terminal
}

pub fn board_frame(page: &RunsPage, color: bool, width: usize, now: Timestamp) -> String {
    board_frame_with(page, &Theme::default(), color, width, now)
}

pub fn board_frame_with(
    page: &RunsPage,
    theme: &Theme,
    color: bool,
    width: usize,
    now: Timestamp,
) -> String {
    board_frame_at(page, theme, color, width, now, 0)
}

pub fn board_frame_at(
    page: &RunsPage,
    theme: &Theme,
    color: bool,
    width: usize,
    now: Timestamp,
    tick: usize,
) -> String {
    let running = page.runs.iter().filter(|run| run.phase.is_active()).count();
    let shown = page.runs.len();
    let header = format!("{running} running · {shown} shown");
    let table = runs_table_at(page, theme, color, width, now, tick);
    if table.is_empty() {
        header
    } else {
        format!("{header}\n{table}")
    }
}

fn job_view<'a>(
    world: &'a World,
    theme: &'a Theme,
    palette: &'a Palette,
    (width, height): (usize, Option<usize>),
    now: Timestamp,
    tick: usize,
) -> JobView<'a> {
    let graph = world.graph.as_ref().filter(|graph| !graph.nodes.is_empty());
    JobView {
        world,
        graph,
        stages: arrange(graph, &world.jobs),
        theme,
        palette,
        now,
        tick,
        width,
        height,
    }
}

pub fn fit_frame(text: &str, height: Option<usize>, color: bool) -> String {
    let lines: Vec<&str> = text.lines().collect();
    let Some(height) = height
        .map(|height| height.max(3))
        .filter(|height| lines.len() > *height)
    else {
        return text.to_string();
    };
    let kept = height - 3;
    let hidden = lines.len() - 2 - kept;
    let elision =
        Palette { enabled: color }.paint(&Pen::dimmed(), &format!("… {hidden} more lines"));
    let mut fitted: Vec<&str> = lines[..=kept].to_vec();
    fitted.push(&elision);
    fitted.push(lines[lines.len() - 1]);
    fitted.join("\n")
}

pub fn inline_frame(previous_lines: usize, text: &str) -> (String, usize) {
    let lines: Vec<&str> = text.lines().collect();
    let redrawing = previous_lines > 0;
    let mut out = String::new();
    if redrawing {
        out.push_str(&format!("\x1b[{previous_lines}F"));
    }
    for line in &lines {
        out.push_str(line);
        if redrawing {
            out.push_str("\x1b[K");
        }
        out.push('\n');
    }
    if previous_lines > lines.len() {
        let stale = previous_lines - lines.len();
        for _ in 0..stale {
            out.push_str("\x1b[K\n");
        }
        out.push_str(&format!("\x1b[{stale}F"));
    }
    (out, lines.len())
}

pub type SizeSource = Box<dyn Fn() -> (usize, Option<usize>) + Send>;

#[derive(Default)]
struct Screen {
    lines: usize,
    size: Option<(usize, Option<usize>)>,
    banner: Option<String>,
}

impl Screen {
    fn draw(&mut self, text: &str, size: (usize, Option<usize>), color: bool) -> String {
        let resized = self.lines > 0 && self.size.is_some_and(|last| last != size);
        self.size = Some(size);
        let text = fit_frame(text, size.1, color);
        let (out, lines) = if resized {
            let mut out = "\x1b[H\x1b[2J".to_string();
            if let Some(banner) = &self.banner {
                out.push_str(banner);
                out.push('\n');
            }
            let (frame, lines) = inline_frame(0, &text);
            out.push_str(&frame);
            (out, lines)
        } else {
            inline_frame(self.lines, &text)
        };
        self.lines = lines;
        out
    }
}

pub struct InlineRedraw<W: Write> {
    writer: W,
    screen: Screen,
}

impl<W: Write> InlineRedraw<W> {
    pub fn new(writer: W) -> Self {
        Self {
            writer,
            screen: Screen::default(),
        }
    }

    pub fn with_banner(mut self, banner: Option<String>) -> Self {
        self.screen.banner = banner;
        self
    }

    pub fn write_frame(&mut self, text: &str) -> std::io::Result<()> {
        let (out, next) = inline_frame(self.screen.lines, text);
        self.screen.lines = next;
        self.writer.write_all(out.as_bytes())?;
        self.writer.flush()
    }

    pub fn write_sized(
        &mut self,
        text: &str,
        size: (usize, Option<usize>),
        color: bool,
    ) -> std::io::Result<()> {
        let out = self.screen.draw(text, size, color);
        self.writer.write_all(out.as_bytes())?;
        self.writer.flush()
    }
}

pub fn runs_table(page: &RunsPage, color: bool, width: usize, now: Timestamp) -> String {
    runs_table_with(page, &Theme::default(), color, width, now)
}

pub fn runs_table_with(
    page: &RunsPage,
    theme: &Theme,
    color: bool,
    width: usize,
    now: Timestamp,
) -> String {
    runs_table_at(page, theme, color, width, now, 0)
}

pub fn runs_table_at(
    page: &RunsPage,
    theme: &Theme,
    color: bool,
    width: usize,
    now: Timestamp,
    tick: usize,
) -> String {
    let palette = Palette { enabled: color };
    let mut lines = Vec::new();
    for run_model in &page.runs {
        let pen = theme.ink.pen(&run_model.phase);
        let glyph = palette.paint(
            pen,
            theme
                .glyph_at(&run_model.phase, tick)
                .encode_utf8(&mut [0u8; 4]),
        );
        let number = format!("#{}", run_model.run_number);
        let name = pad_to(&fit(&run_model.name, 14), 14);
        let branch = pad_to(
            &fit(run_model.head_branch.as_deref().unwrap_or("-"), 18),
            18,
        );
        let event = pad_to(&fit(&run_model.event, 12), 12);
        let age = format_duration((now - run_model.created_at).as_secs().max(0));
        let fixed = 2 + 7 + 1 + 14 + 1 + 18 + 1 + 12 + 1 + UnicodeWidthStr::width(age.as_str());
        let title_max = width.saturating_sub(fixed);
        let title = if title_max >= 3 {
            pad_to(&fit(&run_model.display_title, title_max), title_max)
        } else {
            String::new()
        };
        let line = format!("{glyph} {number:<6} {name} {title} {branch} {event} {age}");
        lines.push(line.trim_end().to_string());
    }
    lines.join("\n")
}

fn interesting_step(step: &Step) -> bool {
    matches!(
        &step.phase,
        Phase::InProgress
            | Phase::Done(Conclusion::Failure | Conclusion::TimedOut | Conclusion::StartupFailure)
    )
}

fn name_column_width<'a>(names: impl Iterator<Item = &'a str>, width: usize) -> usize {
    let longest = names.map(UnicodeWidthStr::width).max().unwrap_or(0);
    longest
        .min(MAX_NAME_COL)
        .min(width.saturating_sub(DURATION_COL + 5).max(4))
}

fn bar_width_for(width: usize, name_col: usize, max_bar: usize) -> usize {
    let available = width.saturating_sub(name_col + DURATION_COL + 5);
    if available < 3 {
        0
    } else {
        available.min(max_bar)
    }
}

fn max_job_seconds(world: &World, now: Timestamp) -> i64 {
    world
        .jobs
        .iter()
        .filter_map(|job| job_seconds(job, now))
        .max()
        .unwrap_or(0)
}

pub(crate) fn job_seconds(job: &Job, now: Timestamp) -> Option<i64> {
    let start = job.started_at?;
    match &job.phase {
        Phase::Done(_) => job.completed_at.map(|end| (end - start).as_secs().max(0)),
        _ => Some((now - start).as_secs().max(0)),
    }
}

pub(crate) fn header_line(world: &World, theme: &Theme, palette: &Palette, width: usize) -> String {
    let run = &world.run;
    let repo = world.repo.to_string();
    let number = format!("#{}", run.run_number);
    let separator = format!(" {} ", theme.title_separator);
    let separator_width = UnicodeWidthStr::width(separator.as_str());
    let overhead = UnicodeWidthStr::width(repo.as_str())
        + 2 * separator_width
        + UnicodeWidthStr::width(number.as_str());
    let middle_max = width.saturating_sub(overhead);
    let middle = if middle_max >= 3 {
        let full = format!("{}{separator}{}", run.name, run.display_title);
        format!("{}{separator}", fit(&full, middle_max))
    } else {
        String::new()
    };
    let painted_repo = palette.paint(&theme.emphasis, &repo);
    format!("{painted_repo}{separator}{middle}{number}")
}

pub(crate) fn status_line(
    world: &World,
    theme: &Theme,
    palette: &Palette,
    width: usize,
    now: Timestamp,
    tick: usize,
) -> String {
    let run = &world.run;
    let glyph = theme.glyph_at(&run.phase, tick).to_string();
    let label = phase_label(&run.phase);
    let start = run.run_started_at.unwrap_or(run.created_at);
    let elapsed_secs = match &run.phase {
        Phase::Done(_) => (run.updated_at - start).as_secs().max(0),
        _ => (now - start).as_secs().max(0),
    };
    let elapsed = format_duration(elapsed_secs);
    let base = UnicodeWidthStr::width(glyph.as_str())
        + 1
        + UnicodeWidthStr::width(label.as_str())
        + 2
        + UnicodeWidthStr::width(elapsed.as_str());
    let eta_text = if run.phase.is_active() {
        world
            .stats
            .as_ref()
            .and_then(|stats| stats.remaining_secs(elapsed_secs))
            .map(|remaining| format!(" (~{} left)", format_duration(remaining)))
            .filter(|eta| UnicodeWidthStr::width(eta.as_str()) + base <= width)
            .unwrap_or_default()
    } else {
        String::new()
    };
    let pen = theme.ink.pen(&run.phase);
    let painted_eta = if eta_text.is_empty() {
        String::new()
    } else {
        palette.paint(&Pen::dimmed(), &eta_text)
    };
    format!(
        "{} {}  {elapsed}{painted_eta}",
        palette.paint(pen, &glyph),
        palette.paint(pen, &label)
    )
}

pub(crate) fn job_rows(view: &JobView, rows: &[Row]) -> Vec<String> {
    tree_lines(
        view.world,
        view.theme,
        view.palette,
        view.now,
        view.tick,
        view.width,
        rows,
    )
}

pub(crate) fn job_details(view: &JobView, job: &Job, width: usize) -> Vec<(String, usize)> {
    let tree = &view.theme.tree;
    let lines = |palette: &Palette| {
        children(
            view.world,
            job,
            view.theme,
            palette,
            width.saturating_sub(3),
            view.tick,
        )
    };
    let plain = lines(&Palette { enabled: false });
    let count = plain.len();
    plain
        .iter()
        .zip(lines(view.palette))
        .enumerate()
        .map(|(index, (plain, painted))| {
            let elbow = if index + 1 == count {
                tree.last
            } else {
                tree.branch
            };
            let prefix = format!("{elbow}{} ", tree.dash);
            let width = prefix.width() + plain.width();
            (
                format!("{}{painted}", view.palette.paint(&Pen::dimmed(), &prefix)),
                width,
            )
        })
        .collect()
}

pub(crate) fn has_children(world: &World, job: &Job) -> bool {
    job.steps.iter().any(interesting_step)
        || world.job_logs.iter().any(|log| log.job_id == job.id)
        || (job_is_failed(&job.phase) && world.annotations.iter().any(|a| a.job_id == job.id))
}

fn children(
    world: &World,
    job: &Job,
    theme: &Theme,
    palette: &Palette,
    width: usize,
    tick: usize,
) -> Vec<String> {
    let mut children = Vec::new();
    for step in job.steps.iter().filter(|s| interesting_step(s)) {
        children.push(step_line(step, theme, palette, width, tick));
    }
    if let Some(tail) = world.job_logs.iter().find(|log| log.job_id == job.id) {
        if tail.pending {
            children.push(palette.paint(&Pen::dimmed(), &fit("logs when the job finishes", width)));
        }
        for line in &tail.lines {
            children.push(fit(line, width));
        }
    }
    if job_is_failed(&job.phase) {
        for annotation in world.annotations.iter().filter(|a| a.job_id == job.id) {
            children.push(annotation_line(annotation, theme, palette, width));
        }
    }
    children
}

fn tree_lines(
    world: &World,
    theme: &Theme,
    palette: &Palette,
    now: Timestamp,
    tick: usize,
    width: usize,
    rows: &[Row],
) -> Vec<String> {
    let tree = &theme.tree;
    let names: Vec<&str> = rows
        .iter()
        .filter_map(|row| row.parts().map(|(job, _)| job.name.as_str()))
        .collect();
    let metrics = Metrics::compute(world, &names, theme, width.saturating_sub(TREE_INDENT), now);
    let child_width = width.saturating_sub(2 * TREE_INDENT);
    let last_job = rows.iter().rposition(|row| row.parts().is_some());
    let mut lines = Vec::new();
    for (index, row) in rows.iter().enumerate() {
        let Some((job, note)) = row.parts() else {
            lines.push(palette.paint(&Pen::dimmed(), theme.connector.encode_utf8(&mut [0; 4])));
            continue;
        };
        let (elbow, pipe) = if Some(index) == last_job {
            (tree.last, ' ')
        } else {
            (tree.branch, theme.connector)
        };
        let job_prefix = palette.paint(&Pen::dimmed(), &format!("{elbow}{} ", tree.dash));
        let extra = Extra {
            reference: world
                .stats
                .as_ref()
                .filter(|_| job.phase.is_active())
                .and_then(|stats| stats.last_job_secs(&job.name)),
            note,
        };
        lines.push(format!(
            "{job_prefix}{}",
            job_line(job, theme, palette, &metrics, now, tick, extra)
        ));
        let children = children(world, job, theme, palette, child_width, tick);
        let count = children.len();
        for (position, child) in children.into_iter().enumerate() {
            let elbow = if position + 1 == count {
                tree.last
            } else {
                tree.branch
            };
            let prefix = palette.paint(&Pen::dimmed(), &format!("{pipe}  {elbow}{} ", tree.dash));
            lines.push(format!("{prefix}{child}").trim_end().to_string());
        }
    }
    lines
}

struct Extra<'a> {
    reference: Option<i64>,
    note: Option<&'a str>,
}

fn job_line(
    job: &Job,
    theme: &Theme,
    palette: &Palette,
    layout: &Metrics,
    now: Timestamp,
    tick: usize,
    extra: Extra<'_>,
) -> String {
    let reference = extra.reference;
    let glyph = palette.paint(
        theme.ink.pen(&job.phase),
        theme.glyph_at(&job.phase, tick).encode_utf8(&mut [0u8; 4]),
    );
    let name = fit(
        &job.name,
        layout
            .name_col
            .min(layout.width.saturating_sub(DURATION_COL + 5).max(4)),
    );
    let name_pad = pad_to(&name, layout.name_col);
    let seconds = job_seconds(job, now);
    let duration = match seconds {
        Some(secs) => format_duration(secs),
        None => theme.no_duration.to_string(),
    };
    let duration_field = format!("{duration:>DURATION_COL$}");
    let (filled, scale) = match (seconds, reference) {
        (Some(secs), Some(last)) if last > 0 => (secs.min(last), last),
        (Some(secs), _) => (secs, layout.max_seconds),
        (None, _) => (0, layout.max_seconds),
    };
    let bar_cells = if layout.bar_width > 0 && filled > 0 {
        bar_string_chars(
            theme.bar.filled,
            theme.bar.empty,
            filled,
            scale,
            layout.bar_width,
        )
    } else {
        String::new()
    };
    let bar = if bar_cells.is_empty() {
        String::new()
    } else {
        paint_bar(&bar_cells, theme.ink.pen(&job.phase), theme, palette, tick)
    };
    let plain_width = 1 + 1 + name_pad.width() + 2 + DURATION_COL + 1 + bar_cells.width();
    let line = format!("{glyph} {name_pad}  {duration_field} {bar}");
    let line = line.trim_end().to_string();
    let label = match (extra.note, reference) {
        (Some(note), _) => Some(note.to_string()),
        (None, Some(last)) => Some(format!("last {}", format_duration(last))),
        (None, None) => None,
    };
    match label {
        Some(label) if plain_width + 2 + label.width() <= layout.width => {
            format!("{line}  {}", palette.paint(&Pen::dimmed(), &label))
        }
        _ => line,
    }
}

fn paint_bar(bar: &str, pen: &Pen, theme: &Theme, palette: &Palette, tick: usize) -> String {
    let colors = theme.rainbow.len();
    if colors == 0 || !palette.enabled {
        return palette.paint(pen, bar);
    }
    bar.chars()
        .enumerate()
        .map(|(index, cell)| {
            let cell_pen = if cell == theme.bar.filled {
                Pen::colored(theme.rainbow[(index + colors - tick % colors) % colors])
            } else {
                Pen::dimmed()
            };
            palette.paint(&cell_pen, cell.encode_utf8(&mut [0u8; 4]))
        })
        .collect()
}

fn step_line(step: &Step, theme: &Theme, palette: &Palette, width: usize, tick: usize) -> String {
    let glyph = palette.paint(
        theme.ink.pen(&step.phase),
        theme.glyph_at(&step.phase, tick).encode_utf8(&mut [0u8; 4]),
    );
    let name = fit(&step.name, width.saturating_sub(2));
    format!("{glyph} {name}")
}

fn job_is_failed(phase: &Phase) -> bool {
    matches!(
        phase,
        Phase::Done(Conclusion::Failure | Conclusion::TimedOut | Conclusion::StartupFailure)
    )
}

fn annotation_line(
    annotation: &doneyet_core::model::Annotation,
    theme: &Theme,
    palette: &Palette,
    width: usize,
) -> String {
    let location = match (&annotation.path, annotation.start_line) {
        (Some(path), Some(line)) => format!("{path}:{line} "),
        (Some(path), None) => format!("{path} "),
        (None, _) => String::new(),
    };
    let text = fit(
        &format!("{location}{}", annotation.message),
        width.saturating_sub(2),
    );
    let glyph = palette.paint(
        &theme.annotation,
        theme.annotation_glyph.encode_utf8(&mut [0u8; 4]),
    );
    format!("{glyph} {text}")
}
