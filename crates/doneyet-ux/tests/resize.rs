use std::sync::{Arc, Mutex};

use common::{SharedBuf, active_world, now};
use doneyet_core::graph::{GraphNode, JobGraph};
use doneyet_core::model::World;
use doneyet_core::ports::Renderer;
use doneyet_ux::layout::layout_by_name;
use doneyet_ux::{InlineRedraw, LayoutSwitch, TermRenderer};

mod common;

const CLEAR: &str = "\x1b[H\x1b[2J";

type Size = Arc<Mutex<(usize, Option<usize>)>>;

fn size(width: usize, height: Option<usize>) -> Size {
    Arc::new(Mutex::new((width, height)))
}

fn source(size: &Size) -> Box<dyn Fn() -> (usize, Option<usize>) + Send> {
    let size = size.clone();
    Box::new(move || *size.lock().unwrap())
}

fn graph_world() -> World {
    let mut world = active_world();
    world.graph = Some(JobGraph {
        nodes: [
            "build (linux-x64)",
            "test (macos-arm64)",
            "deploy (linux-x64)",
        ]
        .iter()
        .zip([vec![], vec!["build"], vec!["test"]])
        .map(|(name, needs)| GraphNode {
            key: name.split(' ').next().unwrap().to_string(),
            name: name.to_string(),
            needs: needs.into_iter().map(String::from).collect(),
        })
        .collect(),
    });
    world
}

#[test]
fn the_renderer_reads_the_size_for_every_frame() {
    let buf = SharedBuf::new();
    let current = size(120, None);
    let now = now();
    let mut renderer = TermRenderer::new(Box::new(buf.clone()), false, 80, Box::new(move || now))
        .with_layout(LayoutSwitch::new(layout_by_name("columns").unwrap()))
        .with_size(source(&current));
    let world = graph_world();
    renderer.render(&world, &[]).expect("render");
    let wide = buf.take_string();
    let side_by_side = |text: &str| {
        text.lines()
            .any(|line| line.contains("build (linux-x64)") && line.contains("test (macos-arm64)"))
    };
    assert!(side_by_side(&wide), "columns fit 120:\n{wide}");
    assert!(!wide.contains(CLEAR), "{wide:?}");
    *current.lock().unwrap() = (30, None);
    renderer.render(&world, &[]).expect("render");
    let narrow = buf.take_string();
    assert!(
        narrow.starts_with(CLEAR),
        "a resize starts afresh: {narrow:?}"
    );
    assert!(!side_by_side(&narrow), "stages fit 30:\n{narrow}");
    renderer.render(&world, &[]).expect("render");
    let again = buf.take_string();
    assert!(!again.contains(CLEAR), "same size, plain redraw: {again:?}");
    assert!(again.starts_with("\x1b["), "{again:?}");
}

#[test]
fn a_resize_reprints_the_banner_above_the_frame() {
    let buf = SharedBuf::new();
    let current = size(100, None);
    let now = now();
    let mut renderer = TermRenderer::new(Box::new(buf.clone()), false, 80, Box::new(move || now))
        .with_size(source(&current))
        .with_banner(Some("q quit".to_string()));
    let world = active_world();
    renderer.render(&world, &[]).expect("render");
    assert!(
        !buf.take_string().contains("q quit"),
        "the banner is printed once already"
    );
    *current.lock().unwrap() = (100, Some(6));
    renderer.render(&world, &[]).expect("render");
    let resized = buf.take_string();
    let after = resized.strip_prefix(CLEAR).expect("cleared");
    let lines: Vec<&str> = after.lines().collect();
    assert_eq!(lines[0], "q quit");
    assert_eq!(
        lines.len(),
        1 + 6,
        "the frame fits the new height: {after:?}"
    );
}

#[test]
fn the_board_redraw_starts_afresh_when_the_window_changes() {
    let buf = SharedBuf::new();
    let mut redraw = InlineRedraw::new(buf.clone()).with_banner(Some("q quit".to_string()));
    redraw
        .write_sized("a\nb\nc\nd", (80, None), false)
        .expect("write");
    assert_eq!(buf.take_string(), "a\nb\nc\nd\n");
    redraw
        .write_sized("a\nb\nc\nd", (80, None), false)
        .expect("write");
    assert!(buf.take_string().starts_with("\x1b[4F"));
    redraw
        .write_sized("a\nb\nc\nd", (40, Some(3)), false)
        .expect("write");
    assert_eq!(
        buf.take_string(),
        format!("{CLEAR}q quit\na\n… 2 more lines\nd\n")
    );
}
