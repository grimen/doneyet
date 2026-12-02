use doneyet_core::model::{Conclusion, Phase, WorkflowRun};
use doneyet_core::stats::WorkflowStats;

fn run(id: u64, name: &str, conclusion: Conclusion, duration_secs: i64) -> WorkflowRun {
    let started = "2026-09-21T10:00:00Z".parse::<jiff::Timestamp>().unwrap();
    let completed = started
        .checked_add(jiff::Span::new().seconds(duration_secs))
        .unwrap();
    WorkflowRun {
        id,
        run_number: id,
        name: name.to_string(),
        display_title: String::new(),
        head_branch: None,
        head_sha: String::new(),
        event: "push".to_string(),
        phase: Phase::Done(conclusion),
        actor: String::new(),
        html_url: String::new(),
        created_at: started,
        run_started_at: Some(started),
        updated_at: completed,
    }
}

#[test]
fn empty_history_yields_no_median() {
    let stats = WorkflowStats::from_runs(&[]);
    assert_eq!(stats.median_duration_secs(), None);
    assert_eq!(stats.samples(), 0);
}

#[test]
fn median_over_odd_sample_count() {
    let runs = [
        run(1, "ci", Conclusion::Success, 100),
        run(2, "ci", Conclusion::Success, 300),
        run(3, "ci", Conclusion::Failure, 200),
    ];
    let stats = WorkflowStats::from_runs(&runs);
    assert_eq!(stats.samples(), 3);
    assert_eq!(stats.median_duration_secs(), Some(200));
}

#[test]
fn median_over_even_sample_count_rounds() {
    let runs = [
        run(1, "ci", Conclusion::Success, 100),
        run(2, "ci", Conclusion::Success, 201),
    ];
    let stats = WorkflowStats::from_runs(&runs);
    assert_eq!(stats.median_duration_secs(), Some(151));
}

#[test]
fn censored_and_unfinished_runs_are_excluded() {
    let runs = [
        run(1, "ci", Conclusion::Cancelled, 5),
        run(2, "ci", Conclusion::Skipped, 7),
        run(3, "ci", Conclusion::StartupFailure, 1),
        run(4, "ci", Conclusion::Success, 120),
        run(5, "ci", Conclusion::TimedOut, 240),
    ];
    let stats = WorkflowStats::from_runs(&runs);
    assert_eq!(stats.samples(), 2);
    assert_eq!(stats.median_duration_secs(), Some(180));
}

#[test]
fn in_progress_runs_are_ignored() {
    let mut active = run(9, "ci", Conclusion::Success, 0);
    active.phase = Phase::InProgress;
    let runs = [run(1, "ci", Conclusion::Success, 60), active];
    let stats = WorkflowStats::from_runs(&runs);
    assert_eq!(stats.samples(), 1);
    assert_eq!(stats.median_duration_secs(), Some(60));
}

#[test]
fn remaining_time_derives_from_elapsed() {
    let runs = [run(1, "ci", Conclusion::Success, 200)];
    let stats = WorkflowStats::from_runs(&runs);
    assert_eq!(stats.remaining_secs(40), Some(160));
    assert_eq!(
        stats.remaining_secs(200),
        Some(0),
        "exactly at median still reports zero"
    );
    assert_eq!(stats.remaining_secs(250), None, "past the median: no ETA");
    assert_eq!(WorkflowStats::from_runs(&[]).remaining_secs(10), None);
}

#[test]
fn stats_roundtrip_through_serde() {
    let stats = WorkflowStats::from_runs(&[run(1, "ci", Conclusion::Success, 42)]);
    let json = serde_json::to_string(&stats).unwrap();
    let back: WorkflowStats = serde_json::from_str(&json).unwrap();
    assert_eq!(back, stats);
}

fn past_job(name: &str, phase: Phase, secs: Option<i64>) -> doneyet_core::model::Job {
    let started = "2026-09-21T10:00:00Z".parse::<jiff::Timestamp>().unwrap();
    doneyet_core::model::Job {
        id: 1,
        run_id: 2840,
        name: name.to_string(),
        phase,
        started_at: Some(started),
        completed_at: secs.map(|secs| {
            started
                .checked_add(jiff::Span::new().seconds(secs))
                .unwrap()
        }),
        runner_name: None,
        labels: Vec::new(),
        steps: Vec::new(),
    }
}

#[test]
fn last_job_durations_come_from_jobs_that_succeeded() {
    let stats = WorkflowStats::from_runs(&[]).with_last_jobs(&[
        past_job("build", Phase::Done(Conclusion::Success), Some(121)),
        past_job("test", Phase::Done(Conclusion::Failure), Some(62)),
        past_job("deploy", Phase::InProgress, None),
    ]);
    assert_eq!(stats.last_job_secs("build"), Some(121));
    assert_eq!(
        stats.last_job_secs("test"),
        None,
        "a failed job is no yardstick"
    );
    assert_eq!(stats.last_job_secs("deploy"), None);
    assert_eq!(stats.last_job_secs("lint"), None);
    assert!(stats.has_job_history());
    assert!(!WorkflowStats::from_runs(&[]).has_job_history());
}

#[test]
fn stats_recorded_before_job_history_still_load() {
    let old: WorkflowStats =
        serde_json::from_str(r#"{"median_duration_secs":179,"samples":2}"#).expect("old stats");
    assert_eq!(old.median_duration_secs(), Some(179));
    assert_eq!(old.last_job_secs("build"), None);
    let plain = serde_json::to_string(&WorkflowStats::from_runs(&[])).expect("json");
    assert!(!plain.contains("last_job"), "no history, no field: {plain}");
}
