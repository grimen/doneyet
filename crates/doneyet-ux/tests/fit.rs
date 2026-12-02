use common::{SharedBuf, active_world, now};
use doneyet_core::graph::{GraphNode, JobGraph};
use doneyet_core::model::{Job, Phase, World};
use doneyet_core::ports::Renderer;
use doneyet_ux::layout::layout_by_name;
use doneyet_ux::{LayoutSwitch, TermRenderer, fit_frame};

mod common;

#[test]
fn a_frame_that_fits_is_left_alone() {
    let text = "head\na\nb\nstatus";
    assert_eq!(fit_frame(text, None, false), text);
    assert_eq!(fit_frame(text, Some(4), false), text);
}

#[test]
fn a_frame_taller_than_the_window_keeps_its_first_and_last_lines() {
    let text = "head\na\nb\nc\nd\ne\nstatus";
    assert_eq!(
        fit_frame(text, Some(5), false),
        "head\na\nb\n… 3 more lines\nstatus"
    );
    let painted = fit_frame(text, Some(5), true);
    assert!(painted.contains("\x1b[2m… 3 more lines"), "{painted:?}");
}

#[test]
fn a_tiny_window_still_shows_the_first_and_last_lines() {
    let text = "head\na\nb\nc\nstatus";
    assert_eq!(
        fit_frame(text, Some(1), false),
        "head\n… 3 more lines\nstatus"
    );
}

fn job(id: u64, name: &str) -> Job {
    Job {
        id,
        run_id: 2841,
        name: name.to_string(),
        phase: Phase::Queued,
        started_at: None,
        completed_at: None,
        runner_name: None,
        labels: Vec::new(),
        steps: Vec::new(),
    }
}

fn node(key: &str, needs: &[&str]) -> GraphNode {
    GraphNode {
        key: key.to_string(),
        name: key.to_string(),
        needs: needs.iter().map(|need| need.to_string()).collect(),
    }
}

fn graph_world() -> World {
    let mut world = active_world();
    world.jobs = vec![job(1, "a"), job(2, "b"), job(3, "c"), job(4, "d")];
    world.graph = Some(JobGraph {
        nodes: vec![
            node("a", &[]),
            node("b", &[]),
            node("c", &["a", "b"]),
            node("d", &["a"]),
        ],
    });
    world
}

fn rendered(world: &World, layout: &str, height: Option<usize>) -> String {
    let buf = SharedBuf::new();
    let now = now();
    let mut renderer = TermRenderer::new(Box::new(buf.clone()), false, 100, Box::new(move || now))
        .with_layout(LayoutSwitch::new(
            layout_by_name(layout).expect("a built-in layout"),
        ))
        .with_size(Box::new(move || (100, height)));
    renderer.render(world, &[]).expect("render");
    buf.take_string()
}

#[test]
fn the_renderer_never_draws_more_lines_than_the_window_has() {
    let world = active_world();
    let free = rendered(&world, "stages", None);
    assert!(free.lines().count() > 3, "{free}");
    let fitted = rendered(&world, "stages", Some(3));
    assert_eq!(fitted.lines().count(), 3, "{fitted}");
    assert!(fitted.contains("more lines"), "{fitted}");
}

#[test]
fn boxes_too_tall_for_the_window_draw_columns_and_columns_draw_stages() {
    let world = graph_world();
    assert_ne!(
        rendered(&world, "boxes", Some(20)),
        rendered(&world, "columns", Some(20)),
        "boxes fit in 20 lines"
    );
    assert_eq!(
        rendered(&world, "boxes", Some(6)),
        rendered(&world, "columns", Some(6)),
        "six boxed lines and the header and status need eight"
    );
    assert_ne!(
        rendered(&world, "columns", Some(5)),
        rendered(&world, "stages", Some(5)),
        "two graph rows, the space above them, the header and the status fit in five"
    );
    assert_eq!(
        rendered(&world, "columns", Some(4)),
        rendered(&world, "stages", Some(4))
    );
}
