use std::path::PathBuf;

use assert_cmd::Command;
use doneyet_core::graph::{GraphNode, JobGraph};
use doneyet_core::model::{Conclusion, Job, Outcome, Phase, RepoRef, RunRef, WorkflowRun, World};
use doneyet_core::ports::Renderer;
use doneyet_ux::JsonlRenderer;

fn ts(raw: &str) -> jiff::Timestamp {
    raw.parse().expect("timestamp")
}

fn job(id: u64, name: &str, phase: Phase) -> Job {
    Job {
        id,
        run_id: 7,
        name: name.to_string(),
        phase,
        started_at: Some(ts("2026-09-21T10:00:02Z")),
        completed_at: Some(ts("2026-09-21T10:00:20Z")),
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

fn recording(name: &str) -> PathBuf {
    let path = std::env::temp_dir().join(format!(
        "doneyet-layout-{name}-{}.jsonl",
        std::process::id()
    ));
    let done = Phase::Done(Conclusion::Success);
    let world = World {
        repo: RepoRef {
            owner: "acme".to_string(),
            name: "api".to_string(),
        },
        run: WorkflowRun {
            id: 7,
            run_number: 7,
            name: "ci.yml".to_string(),
            display_title: "graph".to_string(),
            head_branch: Some("main".to_string()),
            head_sha: "abc".to_string(),
            event: "push".to_string(),
            phase: Phase::InProgress,
            actor: "someone".to_string(),
            html_url: String::new(),
            created_at: ts("2026-09-21T10:00:00Z"),
            run_started_at: Some(ts("2026-09-21T10:00:01Z")),
            updated_at: ts("2026-09-21T10:00:30Z"),
        },
        jobs: vec![job(1, "build", done.clone()), job(2, "lint", done)],
        annotations: Vec::new(),
        stats: None,
        job_logs: Vec::new(),
        graph: Some(JobGraph {
            nodes: vec![
                node("build", &[]),
                node("lint", &[]),
                node("deploy", &["build", "lint"]),
            ],
        }),
    };
    let file = std::fs::File::create(&path).expect("create recording");
    let mut renderer = JsonlRenderer::new(file);
    renderer.render(&world, &[]).expect("record a frame");
    renderer
        .finish(&Outcome {
            run: RunRef {
                id: 7,
                name: "ci.yml".to_string(),
            },
            conclusion: Conclusion::Success,
        })
        .expect("record the finish");
    path
}

fn replay(path: &PathBuf, extra: &[&str], config: Option<&str>) -> std::process::Output {
    let mut command = Command::cargo_bin("doneyet").expect("binary");
    command
        .args(["replay", "--no-color", "--width", "100"])
        .arg(path)
        .args(extra);
    match config {
        Some(contents) => {
            let config_path = path.with_extension("toml");
            std::fs::write(&config_path, contents).expect("write config");
            command.env("DONEYET_CONFIG", config_path);
        }
        None => {
            command
                .env_remove("DONEYET_CONFIG")
                .env("HOME", std::env::temp_dir().join("doneyet-no-config-home"));
        }
    }
    command.output().expect("run replay")
}

#[test]
fn replay_draws_stages_by_default_and_other_layouts_on_request() {
    let path = recording("flag");
    let stages = replay(&path, &[], None);
    let columns = replay(&path, &["--layout", "columns"], None);
    std::fs::remove_file(&path).ok();
    let text = |output: &std::process::Output| String::from_utf8_lossy(&output.stdout).to_string();
    assert_eq!(stages.status.code(), Some(0), "{stages:?}");
    assert!(
        text(&stages).lines().any(|line| line.chars().count() == 1),
        "a connector line between stages: {}",
        text(&stages)
    );
    assert!(
        text(&columns).contains('┬') || text(&columns).contains('┐'),
        "{}",
        text(&columns)
    );
}

#[test]
fn the_config_sets_the_layout_and_the_flag_wins() {
    let path = recording("config");
    let from_config = replay(&path, &[], Some("layout = \"columns\"\n"));
    let flag_wins = replay(
        &path,
        &["--layout", "stages"],
        Some("layout = \"columns\"\n"),
    );
    std::fs::remove_file(&path).ok();
    std::fs::remove_file(path.with_extension("toml")).ok();
    assert!(String::from_utf8_lossy(&from_config.stdout).contains('┬'));
    assert!(!String::from_utf8_lossy(&flag_wins.stdout).contains('┬'));
}

#[test]
fn an_unknown_layout_in_the_config_is_an_error() {
    let path = recording("bad-config");
    let output = replay(&path, &[], Some("layout = \"tree\"\n"));
    std::fs::remove_file(&path).ok();
    std::fs::remove_file(path.with_extension("toml")).ok();
    assert_eq!(output.status.code(), Some(4), "{output:?}");
    assert!(String::from_utf8_lossy(&output.stderr).contains("stages, columns or boxes"));
}

#[test]
fn an_unknown_layout_flag_is_refused() {
    let path = recording("bad-flag");
    let output = replay(&path, &["--layout", "tree"], None);
    std::fs::remove_file(&path).ok();
    assert_ne!(output.status.code(), Some(0));
    assert!(String::from_utf8_lossy(&output.stderr).contains("stages, columns or boxes"));
}

#[test]
fn layouts_lists_every_layout_in_cycle_order() {
    let output = Command::cargo_bin("doneyet")
        .expect("binary")
        .arg("layouts")
        .output()
        .expect("run layouts");
    assert_eq!(output.status.code(), Some(0), "{output:?}");
    let stdout = String::from_utf8_lossy(&output.stdout);
    let names: Vec<&str> = stdout
        .lines()
        .filter_map(|line| line.split_whitespace().next())
        .collect();
    assert_eq!(names, doneyet_ux::layout::LAYOUT_NAMES);
    assert!(
        stdout.contains("wait for"),
        "each layout says what it does: {stdout}"
    );
}
