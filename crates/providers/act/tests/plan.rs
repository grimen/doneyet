mod common;

use common::{FAIL_LIST, MIXED_LIST};
use doneyet_act::plan::{PlannedJob, container_name, for_event, parse_list};

#[test]
fn parses_the_act_list_table() {
    let jobs = parse_list(FAIL_LIST);
    assert_eq!(
        jobs[0],
        PlannedJob {
            stage: 0,
            job_id: "build".to_string(),
            name: "build".to_string(),
            workflow: "ci".to_string(),
            file: "ci.yml".to_string(),
            events: vec!["push".to_string()],
        }
    );
    let ids: Vec<&str> = jobs.iter().map(|job| job.job_id.as_str()).collect();
    assert_eq!(ids, ["build", "test", "deploy"]);
    assert_eq!(jobs[2].stage, 2);
}

#[test]
fn names_with_spaces_survive() {
    let jobs = parse_list(MIXED_LIST);
    let lint = jobs.iter().find(|job| job.job_id == "lint").expect("lint");
    assert_eq!(lint.name, "Lint code");
    assert_eq!(lint.workflow, "pr checks");
    assert_eq!(lint.events, ["pull_request"]);
}

#[test]
fn junk_parses_to_nothing() {
    assert!(parse_list("").is_empty());
    assert!(parse_list("Error: no workflows found\n").is_empty());
}

#[test]
fn rows_without_a_job_id_are_skipped() {
    let table = format!("{FAIL_LIST}3\n");
    let ids: Vec<String> = parse_list(&table)
        .into_iter()
        .map(|job| job.job_id)
        .collect();
    assert_eq!(ids, ["build", "test", "deploy"]);
}

#[test]
fn act_runs_push_when_no_event_is_named() {
    let (event, jobs) = for_event(parse_list(MIXED_LIST), &[]);
    assert_eq!(event, "push");
    let ids: Vec<&str> = jobs.iter().map(|job| job.job_id.as_str()).collect();
    assert_eq!(ids, ["build", "test", "deploy"]);
}

#[test]
fn a_named_event_selects_its_jobs() {
    let args = ["-W", ".github/workflows/pr.yml", "pull_request"].map(String::from);
    let (event, jobs) = for_event(parse_list(MIXED_LIST), &args);
    assert_eq!(event, "pull_request");
    let ids: Vec<&str> = jobs.iter().map(|job| job.job_id.as_str()).collect();
    assert_eq!(ids, ["lint"]);
}

#[test]
fn container_names_match_what_act_creates() {
    assert_eq!(
        container_name("ci", "slow"),
        "act-ci-slow-1ee9e1a35db3213bda74847d720fece3358d34ae5cfa6efa2594db2a10467e83"
    );
    assert_eq!(
        container_name("ci", "test"),
        "act-ci-test-4dd2818dd777dbd387fd209fcdd4bf6b72aaca91b75aed5a0f49c9d6b0515b62"
    );
}

#[test]
fn container_names_are_sanitized_like_act() {
    let name = container_name("pr checks", "Lint code");
    assert!(name.starts_with("act-pr-checks-Lint-code-"), "{name}");
    assert_eq!(name.len(), "act-pr-checks-Lint-code-".len() + 64, "{name}");
}
