use super::BuiltinLayout;
use super::graph::{Cell, Grid, frame, grid, join_glyph, tall_enough};
use super::stages::Stages;
use crate::layout::{JobLayout, JobView};

pub const BUILTIN: BuiltinLayout = BuiltinLayout {
    name: "columns",
    layout: &Columns,
};

const GUTTER: usize = 6;

pub struct Columns;

impl JobLayout for Columns {
    fn name(&self) -> &'static str {
        BUILTIN.name
    }

    fn about(&self) -> &'static str {
        "stages as columns, left to right, joined by lines; needs a wide terminal"
    }

    fn draw(&self, view: &JobView) -> Vec<String> {
        match grid(view, 0, GUTTER, &|_| 0).filter(|grid| tall_enough(view, grid.rows + 1)) {
            Some(grid) => frame(view, lines(view, &grid), true),
            None => Stages.draw(view),
        }
    }
}

fn lines(view: &JobView, grid: &Grid) -> Vec<String> {
    let glyphs = &view.theme().graph;
    let dash = |count: usize| view.dim(&glyphs.line(0).to_string().repeat(count));
    let mut lines = vec![view.dim(&view.theme().connector.to_string())];
    for row in 0..grid.rows {
        let mut line = view.dim(&grid.trunk);
        for (column, entries) in grid.cells.iter().enumerate() {
            let width = grid.widths[column];
            let passing = matches!(entries.get(row), Some(Cell::Pass(_)));
            let (text, used) = match entries.get(row) {
                Some(Cell::Job(job, _)) => view.cell(job, width, grid.with_duration),
                Some(Cell::Pass(_)) => (dash(width), width),
                None => (String::new(), 0),
            };
            line.push_str(&text);
            let Some([left, right, up, down]) = grid.gutter(column, row) else {
                break;
            };
            let pad = width - used;
            if left && passing {
                line.push_str(&dash(pad + 2));
            } else if left {
                line.push(' ');
                line.push_str(&dash(pad + 1));
            } else {
                line.push_str(&" ".repeat(pad + 2));
            }
            line.push_str(&view.dim(&join_glyph(glyphs, left, right, up, down).to_string()));
            let next_passes = matches!(grid.cells[column + 1].get(row), Some(Cell::Pass(_)));
            if right && next_passes {
                line.push_str(&dash(3));
            } else if right {
                line.push_str(&dash(2));
                line.push(' ');
            } else {
                line.push_str("   ");
            }
        }
        lines.push(line.trim_end().to_string());
    }
    lines
}
