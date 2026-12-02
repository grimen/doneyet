mod common;

use common::{FAIL, PASS, feed, feed_until, info, planned_fail_run};
use doneyet_act::{ActRun, RUN_ID};
use doneyet_core::model::{Conclusion, Job, Phase};

fn job<'a>(jobs: &'a [Job], name: &str) -> &'a Job {
    jobs.iter()
        .find(|job| job.name == name)
        .unwrap_or_else(|| panic!("no job {name}: {jobs:?}"))
}

fn done(conclusion: Conclusion) -> Phase {
    Phase::Done(conclusion)
}

#[test]
fn before_any_event_everything_is_queued() {
    let run = planned_fail_run();
    let snapshot = run.run().expect("run");
    assert_eq!(snapshot.id, RUN_ID);
    assert_eq!(snapshot.phase, Phase::Queued);
    assert_eq!(snapshot.name, "ci");
    assert_eq!(snapshot.display_title, "fix flaky clock");
    assert_eq!(snapshot.event, "push");
    let jobs = run.jobs();
    let names: Vec<&str> = jobs.iter().map(|job| job.name.as_str()).collect();
    assert_eq!(names, ["build", "test", "deploy"]);
    assert!(jobs.iter().all(|job| job.phase == Phase::Queued));
    assert!(jobs.iter().all(|job| job.run_id == RUN_ID));
}

#[test]
fn mid_run_shows_live_phases() {
    let mut run = planned_fail_run();
    feed_until(&mut run, FAIL, "Run Main Unit tests");
    assert_eq!(run.run().expect("run").phase, Phase::InProgress);
    let jobs = run.jobs();
    assert_eq!(job(&jobs, "build").phase, done(Conclusion::Success));
    assert_eq!(job(&jobs, "test").phase, Phase::InProgress);
    assert_eq!(job(&jobs, "deploy").phase, Phase::Queued);
    let unit = job(&jobs, "test")
        .steps
        .iter()
        .find(|step| step.name == "Unit tests")
        .expect("Unit tests step");
    assert_eq!(unit.phase, Phase::InProgress);
    assert!(unit.started_at.is_some());
    assert!(unit.completed_at.is_none());
}

#[test]
fn a_failed_act_run_concludes_failure() {
    let mut run = planned_fail_run();
    feed(&mut run, FAIL);
    run.finish();
    let snapshot = run.run().expect("run");
    assert_eq!(snapshot.phase, done(Conclusion::Failure));
    let jobs = run.jobs();
    assert_eq!(job(&jobs, "build").phase, done(Conclusion::Success));
    assert_eq!(job(&jobs, "test").phase, done(Conclusion::Failure));
    assert_eq!(
        job(&jobs, "deploy").phase,
        done(Conclusion::Skipped),
        "act never mentions jobs it skips"
    );
    let steps: Vec<(&str, &Phase)> = job(&jobs, "test")
        .steps
        .iter()
        .map(|step| (step.name.as_str(), &step.phase))
        .collect();
    assert_eq!(
        steps,
        [
            ("Set up job", &done(Conclusion::Success)),
            ("Unit tests", &done(Conclusion::Failure)),
            ("Complete job", &done(Conclusion::Success)),
        ]
    );
    let build = job(&jobs, "build");
    assert!(build.started_at.is_some() && build.completed_at.is_some());
    assert_eq!(build.runner_name.as_deref(), Some("act"));
}

#[test]
fn step_output_becomes_the_job_log() {
    let mut run = planned_fail_run();
    feed(&mut run, FAIL);
    let jobs = run.jobs();
    let test =
        String::from_utf8(run.log(job(&jobs, "test").id).expect("log").to_vec()).expect("utf8");
    assert_eq!(test, "PASS tests::one\n");
    let build =
        String::from_utf8(run.log(job(&jobs, "build").id).expect("log").to_vec()).expect("utf8");
    assert!(build.contains("compiling core"), "{build}");
}

#[test]
fn workflow_commands_become_annotations() {
    let mut run = planned_fail_run();
    feed(&mut run, FAIL);
    let jobs = run.jobs();
    let test_id = job(&jobs, "test").id;
    let annotations = run.annotations(test_id);
    let found: Vec<(Option<&str>, Option<u64>, &str)> = annotations
        .iter()
        .map(|a| (a.path.as_deref(), a.start_line, a.message.as_str()))
        .collect();
    assert_eq!(
        found,
        [
            (Some("src/clock.rs"), Some(7), "slow test"),
            (Some("src/lib.rs"), Some(42), "assertion failed"),
        ]
    );
    assert!(annotations.iter().all(|a| a.job_id == test_id));
    assert!(run.annotations(job(&jobs, "build").id).is_empty());
}

#[test]
fn an_unplanned_stream_discovers_jobs_in_order() {
    let mut run = ActRun::new(info(), Vec::new());
    feed(&mut run, PASS);
    run.finish();
    assert_eq!(run.run().expect("run").phase, done(Conclusion::Success));
    let jobs = run.jobs();
    let names: Vec<&str> = jobs.iter().map(|job| job.name.as_str()).collect();
    assert_eq!(names, ["build", "test"]);
    assert!(jobs.iter().all(|j| j.phase == done(Conclusion::Success)));
}

#[test]
fn noise_lines_change_nothing() {
    let mut run = planned_fail_run();
    assert!(!run.apply_line(""));
    assert!(!run.apply_line("level=warning msg= ⚠ Apple M-series ⚠"));
    assert!(!run.apply_line(r#"{"level":"info","msg":"Using docker host"}"#));
    assert_eq!(run.run().expect("run").phase, Phase::Queued);
}

#[test]
fn events_report_whether_they_changed_anything() {
    let mut run = planned_fail_run();
    let first = FAIL.lines().next().expect("line");
    assert!(run.apply_line(first));
}

#[test]
fn act_ending_mid_job_cancels_it() {
    let mut run = planned_fail_run();
    feed_until(&mut run, FAIL, "Run Main Unit tests");
    run.finish();
    assert_eq!(run.run().expect("run").phase, done(Conclusion::Cancelled));
    let jobs = run.jobs();
    assert_eq!(job(&jobs, "test").phase, done(Conclusion::Cancelled));
    let unit = job(&jobs, "test")
        .steps
        .iter()
        .find(|step| step.name == "Unit tests")
        .expect("step");
    assert_eq!(unit.phase, done(Conclusion::Cancelled));
    assert_eq!(job(&jobs, "deploy").phase, done(Conclusion::Skipped));
}

#[test]
fn act_ending_before_any_job_reports_what_it_printed() {
    let mut run = planned_fail_run();
    run.apply_line("Error: Cannot connect to the Docker daemon");
    run.finish();
    let error = run.run().expect_err("a run that never started is an error");
    assert!(error.to_string().contains("Docker daemon"), "{error}");
}

#[test]
fn only_the_last_lines_act_printed_are_reported() {
    let mut run = planned_fail_run();
    for n in 1..=7 {
        run.apply_line(&format!("line {n}"));
    }
    run.finish();
    let error = run.run().expect_err("a run that never started is an error");
    assert!(
        error
            .to_string()
            .ends_with(": line 3 / line 4 / line 5 / line 6 / line 7"),
        "{error}"
    );
}

#[test]
fn a_truncated_json_line_changes_nothing() {
    let mut run = planned_fail_run();
    assert!(!run.apply_line(r#"{"job":"ci/build ","jobID":"build","msg":"⭐ Run"#));
    assert_eq!(run.run().expect("run").phase, Phase::Queued);
}

#[test]
fn a_job_level_message_starts_the_job_without_a_step() {
    let mut run = planned_fail_run();
    assert!(run.apply_line(
        r#"{"dryrun":false,"job":"ci/build ","jobID":"build","level":"info","matrix":{},"msg":"🚀  Start image=node:20-bookworm-slim","time":"2026-12-01T21:32:16+01:00"}"#
    ));
    let jobs = run.jobs();
    let build = job(&jobs, "build");
    assert_eq!(build.phase, Phase::InProgress);
    assert!(build.steps.is_empty(), "{:?}", build.steps);
    assert_eq!(
        build.started_at,
        Some("2026-12-01T20:32:16Z".parse().expect("ts"))
    );
}

#[test]
fn events_from_an_earlier_run_are_ignored() {
    let mut run = planned_fail_run();
    run.ignore_before("2026-12-01T20:32:20Z".parse().expect("ts"));
    feed(&mut run, FAIL);
    let jobs = run.jobs();
    assert_eq!(
        job(&jobs, "build").phase,
        Phase::Queued,
        "build ran before the cut-off"
    );
    assert_eq!(job(&jobs, "test").phase, done(Conclusion::Failure));
}

#[test]
fn an_empty_stream_is_an_error() {
    let mut run = ActRun::new(info(), Vec::new());
    run.finish();
    let error = run.run().expect_err("no jobs");
    assert!(
        error.to_string().contains("without running any job"),
        "{error}"
    );
}

#[test]
fn matrix_instances_replace_their_planned_job() {
    let mut run = planned_fail_run();
    for (name, result) in [("ci/test-1", "success"), ("ci/test-2", "failure")] {
        run.apply_line(&format!(
            r#"{{"job":"{name}","jobID":"test","msg":"⭐ Run Set up job","step":"Set up job","stepid":["--setup-job"],"time":"2026-12-01T21:32:20+01:00"}}"#
        ));
        run.apply_line(&format!(
            r#"{{"job":"{name}","jobID":"test","jobResult":"{result}","msg":"🏁","time":"2026-12-01T21:32:21+01:00"}}"#
        ));
    }
    let names: Vec<String> = run.jobs().into_iter().map(|job| job.name).collect();
    assert_eq!(names, ["build", "test-1", "test-2", "deploy"]);
}
