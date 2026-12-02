use common::{SharedBuf, active_world, now, ts};
use doneyet_core::graph::{GraphNode, JobGraph};
use doneyet_core::model::{Conclusion, Job, Phase, World};
use doneyet_core::ports::Renderer;
use doneyet_ux::layout::{
    JobLayout, JobView, LAYOUT_NAMES, LayoutSwitch, layout_by_name, parse_layout,
};
use doneyet_ux::{TermRenderer, Theme, theme_by_name};

mod common;

fn job(id: u64, name: &str, phase: Phase, start: &str, end: Option<&str>) -> Job {
    Job {
        id,
        run_id: 2841,
        name: name.to_string(),
        phase,
        started_at: Some(ts(start)),
        completed_at: end.map(ts),
        runner_name: None,
        labels: Vec::new(),
        steps: Vec::new(),
    }
}

fn node(key: &str, name: &str, needs: &[&str]) -> GraphNode {
    GraphNode {
        key: key.to_string(),
        name: name.to_string(),
        needs: needs.iter().map(|need| need.to_string()).collect(),
    }
}

fn graph_world() -> World {
    let mut world = active_world();
    let done = Phase::Done(Conclusion::Success);
    world.jobs = vec![
        job(
            1,
            "lint",
            done.clone(),
            "2026-09-21T10:00:02Z",
            Some("2026-09-21T10:00:10Z"),
        ),
        job(
            2,
            "Build it",
            done,
            "2026-09-21T10:00:02Z",
            Some("2026-09-21T10:00:13Z"),
        ),
        job(
            3,
            "test (ubuntu)",
            Phase::InProgress,
            "2026-09-21T10:02:00Z",
            None,
        ),
        job(
            4,
            "test (macos)",
            Phase::InProgress,
            "2026-09-21T10:02:30Z",
            None,
        ),
    ];
    world.graph = Some(JobGraph {
        nodes: vec![
            node("lint", "lint", &[]),
            node("build", "Build it", &[]),
            node("test", "test", &["build"]),
            node("deploy", "deploy", &["test", "lint"]),
        ],
    });
    world
}

fn layout(name: &str) -> &'static dyn JobLayout {
    layout_by_name(name).expect("built-in layout")
}

fn frame(world: &World, name: &str, width: usize) -> String {
    TermRenderer::frame_text_layout(
        world,
        &Theme::default(),
        false,
        width,
        now(),
        0,
        layout(name),
    )
}

fn line_of(frame: &str, needle: &str) -> usize {
    frame
        .lines()
        .position(|line| line.contains(needle))
        .unwrap_or_else(|| panic!("{needle:?} not in\n{frame}"))
}

fn golden(name: &str, actual: &str) {
    let path = format!("{}/tests/snapshots/{name}.txt", env!("CARGO_MANIFEST_DIR"));
    if std::env::var("UPDATE_SNAPSHOTS").is_ok() {
        std::fs::write(&path, actual).expect("write golden snapshot");
        return;
    }
    let expected = std::fs::read_to_string(&path)
        .unwrap_or_else(|e| panic!("missing golden {path}: {e}; run with UPDATE_SNAPSHOTS=1"));
    assert_eq!(actual, expected, "golden mismatch for {name}");
}

#[test]
fn stages_group_parallel_jobs_and_name_what_blocked_jobs_wait_for() {
    let text = frame(&graph_world(), "stages", 60);
    let order: Vec<usize> = [
        "lint",
        "Build it",
        "test (ubuntu)",
        "test (macos)",
        "deploy",
    ]
    .iter()
    .map(|name| line_of(&text, name))
    .collect();
    assert!(order.windows(2).all(|pair| pair[0] < pair[1]), "{text}");
    let lines: Vec<&str> = text.lines().collect();
    let gap = &lines[order[1] + 1..order[2]];
    assert_eq!(gap, ["│"], "one connector line between stages:\n{text}");
    let deploy = lines[order[4]];
    assert!(deploy.starts_with("└─"), "{deploy}");
    assert!(deploy.ends_with("waits for test"), "lint is done: {deploy}");
    assert!(
        !lines[order[2]].contains("waits"),
        "running jobs wait for nothing"
    );
    golden("graph_stages_plain", &text);
}

#[test]
fn columns_draw_stages_left_to_right_with_connectors() {
    let text = frame(&graph_world(), "columns", 80);
    let lines: Vec<&str> = text.lines().collect();
    let (lint, build, macos) = (lines[2], lines[3], lines[4]);
    let at = |line: &str, needle: &str| {
        line.find(needle)
            .unwrap_or_else(|| panic!("{needle:?} not in {line:?}\n{text}"))
    };
    assert!(at(build, "Build it") < at(build, "┬"));
    assert!(at(build, "┬") < at(build, "test (ubuntu)"));
    assert!(
        at(build, "test (ubuntu)") < at(build, "┤"),
        "joins deploy's line"
    );
    assert!(at(macos, "└") < at(macos, "test (macos)"));
    assert!(at(macos, "test (macos)") < at(macos, "┘"));
    assert!(at(lint, "lint") < at(lint, "┬") && at(lint, "┬") < at(lint, "deploy"));
    for line in text.lines() {
        assert!(
            unicode_width::UnicodeWidthStr::width(line) <= 80,
            "{line:?}"
        );
    }
    golden("graph_columns_plain", &text);
}

#[test]
fn a_need_that_skips_a_stage_is_drawn_through_it() {
    let text = frame(&graph_world(), "columns", 80);
    let lint = text.lines().nth(2).expect("lint row");
    let between =
        &lint[lint.find("lint").expect("lint") + "lint".len()..lint.find('┬').expect("join")];
    assert!(
        between.contains("──────") && !between.contains("test"),
        "lint's line runs through the test column into deploy: {lint:?}"
    );
}

#[test]
fn columns_use_the_theme_line_glyphs() {
    let theme = theme_by_name("ascii").expect("ascii theme");
    let text = TermRenderer::frame_text_layout(
        &graph_world(),
        &theme,
        false,
        80,
        now(),
        0,
        layout("columns"),
    );
    assert!(!text.contains('┌') && !text.contains('─'), "{text}");
    assert!(text.contains('+'), "{text}");
    golden("graph_columns_ascii", &text);
}

#[test]
fn columns_too_narrow_to_fit_fall_back_to_stages() {
    let world = graph_world();
    assert_eq!(frame(&world, "columns", 30), frame(&world, "stages", 30));
}

#[test]
fn without_a_graph_every_layout_is_todays_list() {
    let world = active_world();
    let today = TermRenderer::frame_text(&world, false, 60, now());
    for name in LAYOUT_NAMES {
        assert_eq!(frame(&world, name, 60), today, "{name}");
    }
}

#[test]
fn layouts_are_listed_once_cycle_in_order_and_are_found_by_name() {
    assert_eq!(LAYOUT_NAMES, ["stages", "columns", "boxes"]);
    assert!(layout_by_name("tree").is_none());
    let switch = LayoutSwitch::default();
    assert_eq!(
        switch.get().name(),
        "stages",
        "the first listed is the default"
    );
    assert_eq!(switch.cycle().name(), "columns");
    assert_eq!(switch.cycle().name(), "boxes");
    assert_eq!(switch.clone().cycle().name(), "stages", "wraps around");
    assert_eq!(LayoutSwitch::new(layout("columns")).get().name(), "columns");
    for name in LAYOUT_NAMES {
        assert!(!layout(name).about().is_empty());
    }
}

#[test]
fn the_renderer_draws_whatever_layout_the_switch_holds() {
    let buf = SharedBuf::new();
    let switch = LayoutSwitch::default();
    let now = now();
    let mut renderer = TermRenderer::new(Box::new(buf.clone()), false, 80, Box::new(move || now))
        .with_layout(switch.clone());
    let world = graph_world();
    renderer.render(&world, &[]).expect("render");
    assert!(buf.take_string().contains("waits for test"));
    switch.cycle();
    renderer.render(&world, &[]).expect("render");
    assert!(
        buf.take_string().contains('┬'),
        "the next layout is columns"
    );
}

fn queued_world(nodes: Vec<GraphNode>) -> World {
    let mut world = active_world();
    world.jobs = Vec::new();
    world.graph = Some(JobGraph { nodes });
    world
}

fn joins_by_row(world: &World) -> Vec<String> {
    let text = frame(world, "columns", 120);
    text.lines()
        .skip(2)
        .take_while(|line| !line.starts_with("◐ in_progress"))
        .map(|line| {
            line.chars()
                .skip(3)
                .filter(|ch| "│┌┐└┘├┤┬┴┼".contains(*ch))
                .collect()
        })
        .collect()
}

#[test]
fn columns_join_lines_that_cross_and_meet() {
    let world = queued_world(vec![
        node("x", "x", &[]),
        node("a", "a", &[]),
        node("b", "b", &[]),
        node("c", "c", &["a"]),
        node("d", "d", &["b"]),
    ]);
    assert_eq!(joins_by_row(&world), ["┌", "┼", "┘"]);
}

#[test]
fn columns_carry_a_line_past_rows_that_take_no_part() {
    let world = queued_world(vec![
        node("a", "a", &[]),
        node("m", "m", &[]),
        node("d", "d", &[]),
        node("n", "n", &[]),
        node("c", "c", &["a", "d"]),
    ]);
    assert_eq!(joins_by_row(&world), ["┬", "│", "┘", ""]);
}

#[test]
fn columns_branch_into_rows_without_a_line_of_their_own() {
    let world = queued_world(vec![
        node("a", "a", &[]),
        node("x", "x", &[]),
        node("b", "b", &[]),
        node("c", "c", &["a", "b"]),
        node("d", "d", &["b"]),
    ]);
    assert_eq!(joins_by_row(&world), ["┬", "├", "┘"]);
}

#[test]
fn columns_close_a_group_on_a_row_that_both_feeds_and_is_fed() {
    let world = queued_world(vec![
        node("a", "a", &[]),
        node("b", "b", &[]),
        node("c", "c", &["a", "b"]),
        node("d", "d", &["b"]),
    ]);
    assert_eq!(joins_by_row(&world), ["┬", "┴"]);
}

#[test]
fn columns_draw_one_line_for_a_need_shared_by_later_stages() {
    let world = queued_world(vec![
        node("a", "a", &[]),
        node("b", "b", &["a"]),
        node("c", "c", &["b"]),
        node("e", "e", &["b", "a"]),
        node("d", "d", &["c", "a"]),
    ]);
    let text = frame(&world, "columns", 120);
    let lanes = text
        .lines()
        .filter(|line| !line.contains('○') && line.contains('─'))
        .count();
    assert_eq!(lanes, 1, "one lane carries a to e and d:\n{text}");
}

#[test]
fn columns_ignore_unknown_needs_cycles_and_jobs_outside_the_graph() {
    let mut world = queued_world(vec![
        node("a", "a", &["ghost"]),
        node("b", "b", &["a", "c"]),
        node("c", "c", &["b"]),
    ]);
    world.jobs = vec![job(
        9,
        "stray",
        Phase::InProgress,
        "2026-09-21T10:02:00Z",
        None,
    )];
    let text = frame(&world, "columns", 120);
    for name in ["○ a", "○ b", "○ c", "◐ stray"] {
        line_of(&text, name);
    }
    assert!(line_of(&text, "○ b") < line_of(&text, "○ c"), "{text}");
}

#[test]
fn a_graph_of_one_stage_is_drawn_by_the_first_layout() {
    let world = queued_world(vec![node("a", "a", &[]), node("b", "b", &[])]);
    assert_eq!(frame(&world, "columns", 120), frame(&world, "stages", 120));
}

#[test]
fn columns_drop_durations_before_they_shorten_names() {
    let world = graph_world();
    let text = frame(&world, "columns", 50);
    assert_ne!(text, frame(&world, "stages", 50), "still columns");
    let build = text.lines().nth(3).expect("build row");
    assert!(build.contains("Build it") && build.contains("test (ubuntu)"));
    assert!(
        !build.contains("11s") && !build.contains("1m13s"),
        "{build}"
    );
}

#[test]
fn columns_shorten_names_when_even_bare_names_do_not_fit() {
    let world = graph_world();
    let text = frame(&world, "columns", 40);
    assert_ne!(text, frame(&world, "stages", 40), "still columns");
    let build = text.lines().nth(3).expect("build row");
    assert!(
        build.contains('…') && !build.contains("test (ubuntu)"),
        "{build}"
    );
    for line in text.lines() {
        assert!(
            unicode_width::UnicodeWidthStr::width(line) <= 40,
            "{line:?}"
        );
    }
}

#[test]
fn layouts_parse_by_name_and_unknown_names_list_the_choices() {
    assert_eq!(parse_layout("columns").expect("columns").name(), "columns");
    assert_eq!(
        parse_layout("tree").expect_err("unknown"),
        "unknown layout \"tree\" (stages, columns or boxes)"
    );
    assert_eq!(format!("{:?}", layout("columns")), "columns");
}

#[test]
fn a_job_not_started_yet_is_named_by_its_key_when_its_name_is_an_expression() {
    let world = queued_world(vec![
        node("build", "build", &[]),
        node("e2e", "e2e ${{ matrix.os }}", &["build"]),
    ]);
    let text = frame(&world, "stages", 60);
    assert!(text.contains("○ e2e") && !text.contains("${{"), "{text}");
}

struct RunTitle;

impl JobLayout for RunTitle {
    fn name(&self) -> &'static str {
        "title"
    }

    fn about(&self) -> &'static str {
        "the run title"
    }

    fn draw(&self, view: &JobView) -> Vec<String> {
        vec![view.world().run.display_title.clone()]
    }
}

fn custom(world: &World, layout: &dyn JobLayout) -> String {
    TermRenderer::frame_text_layout(world, &Theme::default(), false, 60, now(), 0, layout)
}

#[test]
fn a_layout_draws_the_whole_frame() {
    assert_eq!(custom(&graph_world(), &RunTitle), "build & test");
    assert_eq!(
        custom(&active_world(), &RunTitle),
        "build & test",
        "with or without a graph"
    );
}

struct Upside;

impl JobLayout for Upside {
    fn name(&self) -> &'static str {
        "upside"
    }

    fn about(&self) -> &'static str {
        "status first, then the jobs, then the header"
    }

    fn draw(&self, view: &JobView) -> Vec<String> {
        let mut lines = vec![view.status()];
        lines.extend(view.tree(&view.list()));
        lines.push(view.header());
        lines
    }
}

#[test]
fn a_layout_builds_its_frame_from_the_shared_parts() {
    let world = active_world();
    let today = TermRenderer::frame_text(&world, false, 60, now());
    let mut lines: Vec<&str> = today.lines().collect();
    let header = lines.remove(0);
    let status = lines.pop().expect("status line");
    let expected = [vec![status], lines, vec![header]].concat().join("\n");
    assert_eq!(custom(&world, &Upside), expected);
    let view_graph = custom(&graph_world(), &GraphKnown);
    assert_eq!(view_graph, "graph: 4 nodes");
    assert_eq!(custom(&active_world(), &GraphKnown), "no graph");
}

struct GraphKnown;

impl JobLayout for GraphKnown {
    fn name(&self) -> &'static str {
        "graph-known"
    }

    fn about(&self) -> &'static str {
        "whether the provider knows the graph"
    }

    fn draw(&self, view: &JobView) -> Vec<String> {
        vec![view.graph().map_or_else(
            || "no graph".to_string(),
            |graph| format!("graph: {} nodes", graph.nodes.len()),
        )]
    }
}

#[test]
fn graph_layouts_list_steps_logs_and_annotations_below_the_graph() {
    let mut world = active_world();
    world.jobs[1].steps.clear();
    world.annotations = vec![doneyet_core::model::Annotation {
        job_id: 2,
        path: None,
        start_line: None,
        message: "tests failed".to_string(),
    }];
    world.job_logs = vec![doneyet_core::model::JobLog {
        job_id: 1,
        lines: vec!["Compiling api".to_string()],
        pending: false,
    }];
    world.graph = Some(JobGraph {
        nodes: vec![
            node("build", "build", &[]),
            node("test", "test", &["build"]),
            node("deploy", "deploy", &["test"]),
            node("notify", "notify", &["deploy"]),
        ],
    });
    for name in ["columns", "stages"] {
        let text = frame(&world, name, 160);
        for detail in ["Roll out", "Compiling api", "tests failed"] {
            assert!(text.contains(detail), "{name} misses {detail:?}:\n{text}");
        }
    }
}

#[test]
fn columns_join_the_details_to_the_graph_and_set_them_apart_from_the_status() {
    let mut world = graph_world();
    world.jobs[2].steps = vec![doneyet_core::model::Step {
        number: 1,
        name: "cargo nextest run".to_string(),
        phase: Phase::InProgress,
        started_at: None,
        completed_at: None,
    }];
    let theme = Theme::default();
    let text = frame(&world, "columns", 100);
    let lines: Vec<&str> = text.lines().collect();
    let first_detail = lines
        .iter()
        .rposition(|line| line.contains("test (ubuntu)"))
        .expect("the job is listed below the graph");
    assert_eq!(
        lines[first_detail - 1],
        theme.connector.to_string(),
        "a branch joins the details to the graph:\n{text}"
    );
    assert!(lines[first_detail - 2].contains("test (macos)"), "{text}");
    let status = lines.len() - 1;
    assert!(lines[status].contains("in_progress"), "{text}");
    assert_eq!(lines[status - 1], "", "space before the status:\n{text}");
    assert!(lines[status - 2].contains("cargo nextest run"), "{text}");
}

#[test]
fn columns_without_details_keep_the_status_right_below_the_graph() {
    let text = frame(&graph_world(), "columns", 100);
    let lines: Vec<&str> = text.lines().collect();
    assert!(lines[lines.len() - 2].contains("test (macos)"), "{text}");
}

#[test]
fn columns_draw_the_graph_inside_the_tree_trunk() {
    let theme = Theme::default();
    let trunk = format!("{}  ", theme.connector);
    let text = frame(&graph_world(), "columns", 100);
    let lines: Vec<&str> = text.lines().collect();
    let graph = &lines[2..lines.len() - 1];
    assert_eq!(graph.len(), 3, "{text}");
    for line in graph {
        assert!(
            line.starts_with(&trunk),
            "{line:?} hangs off the trunk:\n{text}"
        );
    }
    for width in [60, 72, 100] {
        let text = frame(&graph_world(), "columns", width);
        for line in text.lines() {
            assert!(line.chars().count() <= width, "{width}: {line:?}\n{text}");
        }
    }
}

#[test]
fn boxes_draw_each_job_in_a_box_joined_at_its_sides() {
    let text = frame(&graph_world(), "boxes", 100);
    let lines: Vec<&str> = text.lines().collect();
    let lint = line_of(&text, "lint");
    assert!(lines[lint - 1].contains("┌────"), "{text}");
    assert!(lines[lint].contains("│ ✔ lint  8s"), "{text}");
    assert!(lines[lint + 1].contains("└────"), "{text}");
    let build = line_of(&text, "Build it");
    assert!(lines[build].contains("├──┬──┤ ◐ test (ubuntu)"), "{text}");
    let macos = line_of(&text, "test (macos)");
    assert!(lines[macos].contains("└──┤ ◐ test (macos)"), "{text}");
    let branch = lines[build]
        .chars()
        .position(|ch| ch == '┬')
        .expect("build branches");
    for between in [build + 1, build + 2] {
        assert_eq!(lines[between].chars().nth(branch), Some('│'), "{text}");
    }
    assert!(
        lines[line_of(&text, "deploy")].contains("─┤ ○ deploy"),
        "{text}"
    );
    for line in text.lines() {
        assert!(
            unicode_width::UnicodeWidthStr::width(line) <= 100,
            "{line:?}"
        );
    }
    golden("graph_boxes_plain", &text);
}

#[test]
fn boxes_use_the_theme_line_glyphs() {
    let theme = theme_by_name("ascii").expect("ascii theme");
    let text = TermRenderer::frame_text_layout(
        &graph_world(),
        &theme,
        false,
        100,
        now(),
        0,
        layout("boxes"),
    );
    assert!(!text.contains('┌') && !text.contains('─'), "{text}");
    golden("graph_boxes_ascii", &text);
}

#[test]
fn boxes_fall_back_to_columns_then_stages_when_they_do_not_fit() {
    let world = graph_world();
    let columns = frame(&world, "columns", 45);
    assert!(columns.contains('┬'), "columns still fit:\n{columns}");
    assert_eq!(frame(&world, "boxes", 45), columns);
    assert_eq!(frame(&world, "boxes", 30), frame(&world, "stages", 30));
}

fn detailed_world(log: &str) -> World {
    let mut world = graph_world();
    world.jobs[2].steps = vec![doneyet_core::model::Step {
        number: 1,
        name: "cargo nextest run".to_string(),
        phase: Phase::InProgress,
        started_at: None,
        completed_at: None,
    }];
    world.job_logs = vec![doneyet_core::model::JobLog {
        job_id: 3,
        lines: vec![log.to_string(), "Finished dev profile".to_string()],
        pending: false,
    }];
    world
}

fn between(lines: &[&str], from: usize, needle: &str) -> usize {
    from + lines[from..]
        .iter()
        .position(|line| line.contains(needle))
        .unwrap_or_else(|| panic!("{needle:?} below line {from}"))
}

#[test]
fn boxes_hold_each_jobs_details_inside_its_box() {
    let text = frame(&detailed_world("Compiling serde"), "boxes", 120);
    let lines: Vec<&str> = text.lines().collect();
    let ubuntu = line_of(&text, "test (ubuntu)");
    let step = between(&lines, ubuntu, "cargo nextest run");
    let log = between(&lines, ubuntu, "Finished dev profile");
    let column =
        |line: &str, needle: &str| line[..line.find(needle).expect("needle")].chars().count();
    let left = column(lines[ubuntu], "◐ test (ubuntu)") - 2;
    let bottom = ubuntu
        + lines[ubuntu..]
            .iter()
            .position(|line| line.chars().nth(left) == Some('└'))
            .expect("the box closes");
    assert!(ubuntu < step && step < log && log < bottom, "{text}");
    for line in &lines[ubuntu..bottom] {
        assert_eq!(
            line.chars().nth(left),
            Some(if line == &lines[ubuntu] { '┤' } else { '│' }),
            "{line:?}\n{text}"
        );
    }
    let build = line_of(&text, "Build it");
    assert!(
        lines[log].chars().nth(left - 3) == Some('│'),
        "build's line runs alongside:\n{text}"
    );
    assert!(build < step);
    assert!(
        !lines
            .iter()
            .any(|line| line.starts_with("├─") || line.starts_with("└─")),
        "nothing is listed below the graph:\n{text}"
    );
    assert!(
        lines[lines.len() - 2]
            .trim_start_matches(['│', ' '])
            .starts_with('└'),
        "{text}"
    );
    for line in &lines {
        assert!(
            unicode_width::UnicodeWidthStr::width(*line) <= 120,
            "{line:?}"
        );
    }
    golden("graph_boxes_details_plain", &text);
}

#[test]
fn boxes_widen_for_their_details_when_there_is_room_and_cut_them_when_not() {
    let long = "Compiling a-crate-with-a-rather-long-name v1.2.3";
    let roomy = frame(&detailed_world(long), "boxes", 160);
    assert!(roomy.contains(long), "{roomy}");
    let tight = frame(&detailed_world(long), "boxes", 90);
    assert!(!tight.contains(long), "{tight}");
    let cut = tight
        .lines()
        .find(|line| line.contains("Compiling a"))
        .unwrap_or_else(|| panic!("{tight}"));
    assert!(cut.contains('…'), "{cut:?}");
    for line in tight.lines() {
        assert!(
            unicode_width::UnicodeWidthStr::width(line) <= 90,
            "{line:?}"
        );
    }
}

#[test]
fn boxes_too_tall_with_their_details_draw_columns() {
    let world = detailed_world("Compiling serde");
    let buf = SharedBuf::new();
    let now = now();
    let mut boxes = TermRenderer::new(Box::new(buf.clone()), false, 120, Box::new(move || now))
        .with_layout(LayoutSwitch::new(layout("boxes")))
        .with_size(Box::new(|| (120, Some(12))));
    boxes.render(&world, &[]).expect("render");
    let drawn = buf.take_string();
    assert!(!drawn.contains('┌'), "boxes need 13 lines:\n{drawn}");
    assert!(drawn.contains('┬'), "columns fit:\n{drawn}");
}

#[test]
fn columns_leave_a_trunk_line_between_the_header_and_the_graph() {
    let theme = Theme::default();
    let text = frame(&graph_world(), "columns", 100);
    let lines: Vec<&str> = text.lines().collect();
    assert_eq!(lines[1], theme.connector.to_string(), "{text}");
    assert!(lines[2].contains("lint"), "{text}");
}

#[test]
fn a_job_whose_log_comes_later_says_so_in_gray() {
    let mut world = active_world();
    world.job_logs = vec![doneyet_core::model::JobLog {
        job_id: 3,
        lines: Vec::new(),
        pending: true,
    }];
    let plain = TermRenderer::frame_text(&world, false, 100, now());
    let deploy = line_of(&plain, "deploy (linux-x64)");
    let note = line_of(&plain, "logs when the job finishes");
    assert!(note > deploy, "{plain}");
    let painted = TermRenderer::frame_text(&world, true, 100, now());
    assert!(
        painted.contains("\x1b[2mlogs when the job finishes"),
        "{painted:?}"
    );
    let boxed = frame(&world_with_graph(world), "boxes", 120);
    assert!(boxed.contains("logs when the job finishes"), "{boxed}");
}

fn world_with_graph(mut world: World) -> World {
    world.graph = Some(JobGraph {
        nodes: vec![
            node("build", "build (linux-x64)", &[]),
            node("test", "test (macos-arm64)", &["build"]),
            node("deploy", "deploy (linux-x64)", &["test"]),
        ],
    });
    world
}
