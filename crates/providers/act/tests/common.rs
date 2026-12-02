#![allow(dead_code)]

use doneyet_act::{ActRun, RunInfo, plan};
use doneyet_core::model::RepoRef;

pub const PASS: &str = include_str!("../fixtures/pass.jsonl");
pub const FAIL: &str = include_str!("../fixtures/fail.jsonl");
pub const FAIL_LIST: &str = include_str!("../fixtures/fail.list.txt");
pub const MIXED_LIST: &str = include_str!("../fixtures/mixed.list.txt");

pub fn info() -> RunInfo {
    RunInfo {
        repo: RepoRef {
            owner: "acme".to_string(),
            name: "api".to_string(),
        },
        title: "fix flaky clock".to_string(),
        branch: Some("main".to_string()),
        sha: "abc123".to_string(),
        event: "push".to_string(),
        started_at: "2026-12-01T20:32:00Z".parse().expect("timestamp"),
    }
}

pub fn planned_fail_run() -> ActRun {
    ActRun::new(info(), plan::parse_list(FAIL_LIST))
}

pub fn feed(run: &mut ActRun, stream: &str) {
    for line in stream.lines() {
        run.apply_line(line);
    }
}

pub fn feed_until(run: &mut ActRun, stream: &str, marker: &str) {
    for line in stream.lines() {
        run.apply_line(line);
        if line.contains(marker) {
            return;
        }
    }
    panic!("marker {marker:?} not in stream");
}
