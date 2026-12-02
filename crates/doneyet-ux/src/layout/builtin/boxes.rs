use super::BuiltinLayout;
use super::columns::Columns;
use super::graph::{Cell, Grid, frame, grid, join_glyph, tall_enough};
use crate::layout::{JobLayout, JobView};

pub const BUILTIN: BuiltinLayout = BuiltinLayout {
    name: "boxes",
    layout: &Boxes,
};

const FRAME: usize = 4;
const GUTTER: usize = 5;

pub struct Boxes;

impl JobLayout for Boxes {
    fn name(&self) -> &'static str {
        BUILTIN.name
    }

    fn about(&self) -> &'static str {
        "a graph of boxes holding each job's steps and logs; needs a wide, tall terminal"
    }

    fn draw(&self, view: &JobView) -> Vec<String> {
        let widest = |job: &doneyet_core::model::Job| {
            view.details(job, usize::MAX)
                .iter()
                .map(|(_, width)| *width)
                .max()
                .unwrap_or(0)
        };
        let graph = grid(view, FRAME, GUTTER, &widest)
            .map(|grid| lines(view, &grid))
            .filter(|lines| tall_enough(view, lines.len()));
        match graph {
            Some(graph) => frame(view, graph, false),
            None => Columns.draw(view),
        }
    }
}

fn lines(view: &JobView, grid: &Grid) -> Vec<String> {
    let glyphs = &view.theme().graph;
    let line = |index: usize| glyphs.line(index).to_string();
    let edge = |on: bool| {
        if on {
            view.dim(&line(1))
        } else {
            " ".to_string()
        }
    };
    let mut lines = Vec::new();
    for row in 0..grid.rows {
        let details: Vec<Vec<(String, usize)>> = grid
            .cells
            .iter()
            .enumerate()
            .map(|(column, entries)| match entries.get(row) {
                Some(Cell::Job(job, _)) => view.details(job, grid.widths[column]),
                _ => Vec::new(),
            })
            .collect();
        let height = 3 + details.iter().map(Vec::len).max().unwrap_or(0);
        let mut block = vec![view.dim(&grid.trunk); height];
        for (column, entries) in grid.cells.iter().enumerate() {
            let width = grid.widths[column];
            let span = width + FRAME;
            let inside = &details[column];
            for (at, part) in block.iter_mut().enumerate() {
                match entries.get(row) {
                    Some(Cell::Job(job, _)) if at == 1 => {
                        let (text, used) = view.cell(job, width, grid.with_duration);
                        let opens = if grid.into(column, row) { 7 } else { 1 };
                        let leaves = grid.gutter(column, row).is_some_and(|[left, ..]| left);
                        part.push_str(&format!(
                            "{} {text}{} {}",
                            view.dim(&line(opens)),
                            " ".repeat(width - used),
                            view.dim(&line(if leaves { 6 } else { 1 }))
                        ));
                    }
                    Some(Cell::Job(..)) if at == 0 || at == inside.len() + 2 => {
                        let (left, right) = if at == 0 { (2, 3) } else { (4, 5) };
                        let rule = line(0).repeat(width + 2);
                        part.push_str(&view.dim(&format!("{}{rule}{}", line(left), line(right))));
                    }
                    Some(Cell::Job(..)) if at < inside.len() + 2 => {
                        let (text, used) = &inside[at - 2];
                        part.push_str(&format!(
                            "{} {text}{} {}",
                            view.dim(&line(1)),
                            " ".repeat(width - used),
                            view.dim(&line(1))
                        ));
                    }
                    Some(Cell::Pass(_)) if at == 1 => {
                        part.push_str(&view.dim(&line(0).repeat(span)))
                    }
                    _ => part.push_str(&" ".repeat(span)),
                }
            }
            let Some([left, right, up, down]) = grid.gutter(column, row) else {
                continue;
            };
            for (at, part) in block.iter_mut().enumerate() {
                if at == 1 {
                    part.push_str(&format!(
                        "{}{}{}",
                        if left {
                            view.dim(&line(0).repeat(2))
                        } else {
                            "  ".to_string()
                        },
                        view.dim(&join_glyph(glyphs, left, right, up, down).to_string()),
                        if right {
                            view.dim(&line(0).repeat(2))
                        } else {
                            "  ".to_string()
                        },
                    ));
                } else {
                    part.push_str(&format!("  {}  ", edge(if at == 0 { up } else { down })));
                }
            }
        }
        lines.extend(block.into_iter().map(|part| part.trim_end().to_string()));
    }
    lines
}
