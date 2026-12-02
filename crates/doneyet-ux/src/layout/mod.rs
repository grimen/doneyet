use std::borrow::Cow;
use std::fmt;
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};

use doneyet_core::graph::{JobGraph, Slot};
use doneyet_core::model::{Job, Phase, World};
use jiff::Timestamp;
use unicode_width::UnicodeWidthStr;

use crate::format::{fit, format_duration};
use crate::renderer::{Palette, header_line, job_details, job_rows, job_seconds, status_line};
use crate::theme::{Pen, Theme};

pub mod builtin;

/// How a run is drawn: the whole frame, from the first line to the status
/// line. The view carries the run, its graph when the provider knows it
/// (`GraphSource`), and the shared parts (header, job tree, status) so
/// layouts look alike without having to.
/// Add one as a module in `layout/builtin/` and list it in `builtin::ALL`;
/// `--layout`, the `g` key and `doneyet layouts` follow from that list.
pub trait JobLayout: Send + Sync {
    /// The `--layout` value and the name in `doneyet layouts`.
    fn name(&self) -> &'static str;
    /// One line for `doneyet layouts`.
    fn about(&self) -> &'static str;
    /// Every line of the frame, at most `view.width()` wide. A layout that
    /// can't fit, or needs a graph the run lacks, draws another layout's
    /// frame (`columns` falls back to `stages`).
    fn draw(&self, view: &JobView) -> Vec<String>;
}

impl fmt::Debug for dyn JobLayout {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.name())
    }
}

pub const LAYOUT_NAMES: [&str; builtin::ALL.len()] = {
    let mut names = [""; builtin::ALL.len()];
    let mut index = 0;
    while index < names.len() {
        names[index] = builtin::ALL[index].name;
        index += 1;
    }
    names
};

pub fn layout_by_name(name: &str) -> Option<&'static dyn JobLayout> {
    builtin::ALL
        .iter()
        .find(|entry| entry.name == name)
        .map(|entry| entry.layout)
}

pub fn parse_layout(name: &str) -> Result<&'static dyn JobLayout, String> {
    layout_by_name(name).ok_or_else(|| {
        let (last, rest) = LAYOUT_NAMES.split_last().expect("at least one layout");
        format!("unknown layout {name:?} ({} or {last})", rest.join(", "))
    })
}

/// A row of the job tree: a job with an optional dim note after it, or a
/// connector line between groups.
pub struct Row<'a>(Option<(Cow<'a, Job>, Option<String>)>);

impl<'a> Row<'a> {
    pub fn job(job: Cow<'a, Job>, note: Option<String>) -> Self {
        Self(Some((job, note)))
    }

    pub fn gap() -> Self {
        Self(None)
    }

    pub(crate) fn parts(&self) -> Option<(&Job, Option<&str>)> {
        self.0
            .as_ref()
            .map(|(job, note)| (job.as_ref(), note.as_deref()))
    }
}

/// What a layout draws from: the run, its graph, the jobs grouped into
/// stages, and the renderer's drawing helpers so every layout looks alike.
pub struct JobView<'a> {
    pub(crate) world: &'a World,
    pub(crate) graph: Option<&'a JobGraph>,
    pub(crate) stages: Vec<Vec<Slot<'a>>>,
    pub(crate) theme: &'a Theme,
    pub(crate) palette: &'a Palette,
    pub(crate) now: Timestamp,
    pub(crate) tick: usize,
    pub(crate) width: usize,
    pub(crate) height: Option<usize>,
}

impl<'a> JobView<'a> {
    pub fn world(&self) -> &'a World {
        self.world
    }

    /// The job graph, when the provider knows it and it has nodes.
    pub fn graph(&self) -> Option<&'a JobGraph> {
        self.graph
    }

    /// The first line: repo, workflow, title and run number.
    pub fn header(&self) -> String {
        header_line(self.world, self.theme, self.palette, self.width)
    }

    /// The last line: the run's phase, elapsed time and estimate.
    pub fn status(&self) -> String {
        status_line(
            self.world,
            self.theme,
            self.palette,
            self.width,
            self.now,
            self.tick,
        )
    }

    /// Rows for every job, in the provider's order.
    pub fn list(&self) -> Vec<Row<'a>> {
        self.world
            .jobs
            .iter()
            .map(|job| Row::job(Cow::Borrowed(job), None))
            .collect()
    }

    /// Jobs grouped by stage (see `doneyet_core::graph::arrange`); one stage
    /// of every job without a graph.
    pub fn stages(&self) -> &[Vec<Slot<'a>>] {
        &self.stages
    }

    pub fn theme(&self) -> &'a Theme {
        self.theme
    }

    pub fn width(&self) -> usize {
        self.width
    }

    /// The most lines the frame may have when it is redrawn in place on a
    /// terminal; `None` when the height doesn't matter (pipes, recordings).
    /// A taller frame is cut in the middle, so a layout whose graph wouldn't
    /// fit should draw a shorter layout instead.
    pub fn height(&self) -> Option<usize> {
        self.height
    }

    /// The slot's job, or a queued stand-in for a node without jobs yet.
    pub fn job(&self, slot: &Slot<'a>) -> Cow<'a, Job> {
        match (slot.job, slot.node) {
            (Some(job), _) => Cow::Borrowed(job),
            (None, node) => Cow::Owned(Job {
                id: 0,
                run_id: self.world.run.id,
                name: node.map_or_else(String::new, |node| {
                    if node.name.contains("${{") {
                        node.key.clone()
                    } else {
                        node.name.clone()
                    }
                }),
                phase: Phase::Queued,
                started_at: None,
                completed_at: None,
                runner_name: None,
                labels: Vec::new(),
                steps: Vec::new(),
            }),
        }
    }

    /// Whether every job of the node has finished (false while it has none).
    pub fn node_done(&self, key: &str) -> bool {
        let mut mine = self.world.jobs.iter().filter(|job| {
            self.graph
                .and_then(|graph| graph.node_for(&job.name))
                .is_some_and(|node| node.key == key)
        });
        let mut any = false;
        let all = mine.all(|job| {
            any = true;
            job.phase.is_terminal()
        });
        any && all
    }

    /// The job tree: one line per job (glyph, name, duration, bar, note) with
    /// its running steps, log tail and annotations below it.
    pub fn tree(&self, rows: &[Row]) -> Vec<String> {
        job_rows(self, rows)
    }

    /// Rows for every job that has steps, logs or annotations to show.
    pub fn detailed(&self) -> Vec<Row<'a>> {
        self.world
            .jobs
            .iter()
            .filter(|job| crate::renderer::has_children(self.world, job))
            .map(|job| Row::job(Cow::Borrowed(job), None))
            .collect()
    }

    /// A job's steps, log tail and annotations as tree lines at most `width`
    /// wide, each with its display width.
    pub fn details(&self, job: &Job, width: usize) -> Vec<(String, usize)> {
        job_details(self, job, width)
    }

    /// A compact `glyph name  duration` cell at most `max` wide, and its
    /// width.
    pub fn cell(&self, job: &Job, max: usize, with_duration: bool) -> (String, usize) {
        let glyph = self.theme.glyph_at(&job.phase, self.tick);
        let duration = job_seconds(job, self.now)
            .filter(|_| with_duration)
            .map(|secs| format!("  {}", format_duration(secs)))
            .unwrap_or_default();
        let name = fit(&job.name, max.saturating_sub(2 + duration.width()));
        let used = 2 + name.width() + duration.width();
        let painted = format!(
            "{} {name}{}",
            self.palette.paint(
                self.theme.ink.pen(&job.phase),
                glyph.encode_utf8(&mut [0; 4])
            ),
            self.dim(&duration)
        );
        (painted, used)
    }

    pub fn dim(&self, text: &str) -> String {
        if text.is_empty() {
            String::new()
        } else {
            self.palette.paint(&Pen::dimmed(), text)
        }
    }
}

/// The layout a renderer draws with, changeable while it runs (a key press).
#[derive(Debug, Clone, Default)]
pub struct LayoutSwitch(Arc<AtomicUsize>);

impl LayoutSwitch {
    pub fn new(layout: &dyn JobLayout) -> Self {
        let index = LAYOUT_NAMES
            .iter()
            .position(|name| *name == layout.name())
            .unwrap_or(0);
        Self(Arc::new(AtomicUsize::new(index)))
    }

    pub fn get(&self) -> &'static dyn JobLayout {
        builtin::ALL[self.0.load(Ordering::Relaxed) % builtin::ALL.len()].layout
    }

    pub fn cycle(&self) -> &'static dyn JobLayout {
        let next = (self.0.load(Ordering::Relaxed) + 1) % builtin::ALL.len();
        self.0.store(next, Ordering::Relaxed);
        builtin::ALL[next].layout
    }
}
