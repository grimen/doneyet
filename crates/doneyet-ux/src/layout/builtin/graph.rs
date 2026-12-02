use std::borrow::Cow;

use doneyet_core::graph::{GraphNode, Slot};
use doneyet_core::model::Job;

use crate::layout::{JobView, Row};
use crate::theme::GraphGlyphs;

const MIN_COLUMN: usize = 8;

pub(super) enum Cell<'a> {
    Job(Cow<'a, Job>, Option<&'a GraphNode>),
    Pass(&'a str),
}

impl Cell<'_> {
    fn carries(&self) -> Option<&str> {
        match self {
            Cell::Job(_, node) => node.map(|node| node.key.as_str()),
            Cell::Pass(key) => Some(key),
        }
    }

    fn feeds(&self, right: &Cell) -> bool {
        match (self.carries(), right) {
            (Some(key), Cell::Job(_, Some(target))) => target.needs.iter().any(|need| need == key),
            (Some(key), Cell::Pass(passing)) => *passing == key,
            _ => false,
        }
    }
}

pub(super) struct Grid<'a> {
    pub cells: Vec<Vec<Cell<'a>>>,
    pub widths: Vec<usize>,
    pub with_duration: bool,
    pub joins: Vec<Vec<[bool; 4]>>,
    pub rows: usize,
    pub trunk: String,
}

impl Grid<'_> {
    pub fn into(&self, column: usize, row: usize) -> bool {
        column > 0 && self.joins[column - 1][row][1]
    }

    pub fn gutter(&self, column: usize, row: usize) -> Option<[bool; 4]> {
        self.joins.get(column).map(|gutter| gutter[row])
    }
}

pub(super) fn grid<'a>(
    view: &JobView<'a>,
    frame: usize,
    gutter: usize,
    detail: &dyn Fn(&Job) -> usize,
) -> Option<Grid<'a>> {
    let stages = view.stages();
    if stages.len() < 2 {
        return None;
    }
    let cells = route(view, stages);
    let trunk = format!("{}  ", view.theme().connector);
    let width = view.width().saturating_sub(trunk.chars().count());
    let fixed = gutter * (cells.len() - 1) + frame * cells.len();
    let sized = |with_duration: bool, with_details: bool| -> Vec<usize> {
        cells
            .iter()
            .map(|column| {
                column
                    .iter()
                    .map(|cell| match cell {
                        Cell::Job(job, _) => view
                            .cell(job, usize::MAX, with_duration)
                            .1
                            .max(if with_details { detail(job) } else { 0 }),
                        Cell::Pass(_) => 0,
                    })
                    .max()
                    .unwrap_or(0)
            })
            .collect()
    };
    let natural = |with_duration: bool| sized(with_duration, false);
    let fits = |widths: &[usize]| widths.iter().sum::<usize>() + fixed <= width;
    let (widths, with_duration) = if fits(&sized(true, true)) {
        (sized(true, true), true)
    } else if fits(&natural(true)) {
        (natural(true), true)
    } else if fits(&natural(false)) {
        (natural(false), false)
    } else {
        let share = width.saturating_sub(fixed) / cells.len();
        if share < MIN_COLUMN {
            return None;
        }
        let capped = natural(false).into_iter().map(|w| w.min(share)).collect();
        (capped, false)
    };
    let rows = cells.iter().map(Vec::len).max().unwrap_or(0);
    let joins = cells
        .windows(2)
        .map(|pair| joins(&pair[0], &pair[1], rows))
        .collect();
    Some(Grid {
        cells,
        widths,
        with_duration,
        joins,
        rows,
        trunk,
    })
}

pub(super) fn tall_enough(view: &JobView, graph_lines: usize) -> bool {
    view.height().is_none_or(|height| graph_lines + 2 <= height)
}

pub(super) fn frame(view: &JobView, graph: Vec<String>, details: bool) -> Vec<String> {
    let mut lines = vec![view.header()];
    lines.extend(graph);
    let detailed = if details { view.detailed() } else { Vec::new() };
    if !detailed.is_empty() {
        let rows: Vec<Row> = std::iter::once(Row::gap()).chain(detailed).collect();
        lines.extend(view.tree(&rows));
        lines.push(String::new());
    }
    lines.push(view.status());
    lines
}

pub(super) fn route<'a>(view: &JobView<'a>, stages: &[Vec<Slot<'a>>]) -> Vec<Vec<Cell<'a>>> {
    let column_of = |key: &str| {
        stages.iter().position(|stage| {
            stage
                .iter()
                .any(|slot| slot.node.is_some_and(|node| node.key == key))
        })
    };
    let mut lanes: Vec<(&'a str, usize)> = Vec::new();
    for (column, stage) in stages.iter().enumerate() {
        for node in stage.iter().filter_map(|slot| slot.node) {
            for need in &node.needs {
                let Some(from) = column_of(need) else {
                    continue;
                };
                if from + 1 >= column {
                    continue;
                }
                match lanes.iter_mut().find(|(key, _)| *key == need.as_str()) {
                    Some(lane) => lane.1 = lane.1.max(column - 1),
                    None => lanes.push((need.as_str(), column - 1)),
                }
            }
        }
    }
    let mut cells: Vec<Vec<Cell<'a>>> = Vec::new();
    for (column, stage) in stages.iter().enumerate() {
        let mut here: Vec<Cell<'a>> = stage
            .iter()
            .map(|slot| Cell::Job(view.job(slot), slot.node))
            .collect();
        for (key, until) in &lanes {
            let from = column_of(key).unwrap_or(0);
            if from < column && column <= *until {
                here.push(Cell::Pass(key));
            }
        }
        if let Some(previous) = cells.last() {
            let center = |cell: &Cell| {
                let rows: Vec<usize> = previous
                    .iter()
                    .enumerate()
                    .filter(|(_, left)| left.feeds(cell))
                    .map(|(row, _)| row)
                    .collect();
                if rows.is_empty() {
                    usize::MAX
                } else {
                    rows.iter().sum::<usize>() * 2 / rows.len()
                }
            };
            here.sort_by_key(|cell| center(cell));
        }
        cells.push(here);
    }
    cells
}

pub(super) fn joins(left: &[Cell], right: &[Cell], rows: usize) -> Vec<[bool; 4]> {
    let mut edges: Vec<(usize, usize)> = Vec::new();
    for (from, source) in left.iter().enumerate() {
        for (to, target) in right.iter().enumerate() {
            if source.feeds(target) {
                edges.push((from, to));
            }
        }
    }
    let mut flags = vec![[false; 4]; rows];
    for (from, to) in &edges {
        flags[*from][0] = true;
        flags[*to][1] = true;
    }
    let mut remaining = edges;
    while let Some(first) = remaining.pop() {
        let mut group = vec![first];
        let mut grew = true;
        while grew {
            grew = false;
            remaining.retain(|edge| {
                let linked = group.iter().any(|(f, t)| *f == edge.0 || *t == edge.1);
                if linked {
                    group.push(*edge);
                    grew = true;
                }
                !linked
            });
        }
        let used = group.iter().flat_map(|(f, t)| [*f, *t]);
        let low = used.clone().min().unwrap_or(0);
        let high = used.max().unwrap_or(0);
        for (row, flag) in flags.iter_mut().enumerate().take(high + 1).skip(low) {
            flag[2] |= row > low;
            flag[3] |= row < high;
        }
    }
    flags
}

pub(super) fn join_glyph(
    glyphs: &GraphGlyphs,
    left: bool,
    right: bool,
    up: bool,
    down: bool,
) -> char {
    let index = match (left, right, up, down) {
        (false, false, false, false) => return ' ',
        (_, _, false, false) => 0,
        (false, false, _, _) => 1,
        (false, true, false, true) => 2,
        (false, true, true, false) => 4,
        (true, false, true, false) => 5,
        (false, true, true, true) => 6,
        (true, false, _, true) => 7,
        (true, true, false, true) => 8,
        (true, true, true, false) => 9,
        (true, true, true, true) => 10,
    };
    glyphs.line(index)
}
