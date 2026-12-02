use common::{active_world, failed_world, now};
use doneyet_core::stats::WorkflowStats;
use doneyet_ux::TermRenderer;
use unicode_width::UnicodeWidthStr;

mod common;

fn stats_with_median(seconds: i64) -> WorkflowStats {
    use doneyet_core::model::{Conclusion, Phase, WorkflowRun};
    use jiff::Timestamp;
    let started: Timestamp = "2026-09-21T10:00:00Z".parse().unwrap();
    let finished = started
        .checked_add(jiff::Span::new().seconds(seconds))
        .unwrap();
    let run = WorkflowRun {
        id: 1,
        run_number: 1,
        name: "ci.yml".to_string(),
        display_title: String::new(),
        head_branch: None,
        head_sha: String::new(),
        event: "push".to_string(),
        phase: Phase::Done(Conclusion::Success),
        actor: String::new(),
        html_url: String::new(),
        created_at: started,
        run_started_at: Some(started),
        updated_at: finished,
    };
    WorkflowStats::from_runs(&[run])
}

#[test]
fn running_run_with_stats_shows_eta() {
    let mut world = active_world();
    world.stats = Some(stats_with_median(200));
    let frame = TermRenderer::frame_text(&world, false, 60, now());
    assert!(
        frame.contains("3m12s (~8s left)"),
        "elapsed 3m12s of 3m20s median: {frame}"
    );
}

#[test]
fn no_stats_means_no_eta() {
    let frame = TermRenderer::frame_text(&active_world(), false, 60, now());
    assert!(!frame.contains("(~"), "{frame}");
}

#[test]
fn past_median_omits_eta() {
    let mut world = active_world();
    world.stats = Some(stats_with_median(60));
    let frame = TermRenderer::frame_text(&world, false, 60, now());
    assert!(!frame.contains("(~"), "192s elapsed vs 60s median: {frame}");
}

#[test]
fn finished_runs_never_show_eta() {
    let mut world = failed_world();
    world.stats = Some(stats_with_median(3600));
    let frame = TermRenderer::frame_text(&world, false, 60, now());
    assert!(!frame.contains("(~"), "{frame}");
}

#[test]
fn eta_respects_declared_width() {
    for width in [40usize, 60, 100] {
        let mut world = active_world();
        world.stats = Some(stats_with_median(200));
        let frame = TermRenderer::frame_text(&world, false, width, now());
        for line in frame.lines() {
            assert!(UnicodeWidthStr::width(line) <= width, "{width}: {line:?}");
        }
    }
}

fn with_last_jobs(world: &mut doneyet_core::model::World, jobs: &[(&str, i64)]) {
    use doneyet_core::model::{Conclusion, Job, Phase};
    let started: jiff::Timestamp = "2026-09-20T10:00:00Z".parse().unwrap();
    let past: Vec<Job> = jobs
        .iter()
        .enumerate()
        .map(|(index, (name, secs))| Job {
            id: index as u64,
            run_id: 2840,
            name: name.to_string(),
            phase: Phase::Done(Conclusion::Success),
            started_at: Some(started),
            completed_at: Some(
                started
                    .checked_add(jiff::Span::new().seconds(*secs))
                    .unwrap(),
            ),
            runner_name: None,
            labels: Vec::new(),
            steps: Vec::new(),
        })
        .collect();
    world.stats = Some(WorkflowStats::from_runs(&[]).with_last_jobs(&past));
}

fn row<'a>(frame: &'a str, job: &str) -> &'a str {
    frame
        .lines()
        .find(|line| line.contains(job))
        .unwrap_or_else(|| panic!("no row for {job}: {frame}"))
}

#[test]
fn a_running_job_shows_its_last_duration_and_fills_toward_it() {
    let mut world = active_world();
    with_last_jobs(&mut world, &[("deploy (linux-x64)", 82)]);
    let frame = TermRenderer::frame_text(&world, false, 80, now());
    let deploy = row(&frame, "deploy (linux-x64)");
    assert!(deploy.contains("41s"), "{deploy}");
    assert!(deploy.ends_with("last 1m22s"), "{deploy}");
    let filled = deploy.chars().filter(|c| *c == '█').count();
    let empty = deploy.chars().filter(|c| *c == '░').count();
    assert!(filled + empty > 0, "{deploy}");
    assert!(
        (filled as i64 * 2 - (filled + empty) as i64).abs() <= 1,
        "41s of 82s fills half the bar: {deploy}"
    );
}

#[test]
fn a_running_job_past_its_last_duration_has_a_full_bar() {
    let mut world = active_world();
    with_last_jobs(&mut world, &[("deploy (linux-x64)", 20)]);
    let frame = TermRenderer::frame_text(&world, false, 80, now());
    let deploy = row(&frame, "deploy (linux-x64)");
    assert!(!deploy.contains('░'), "{deploy}");
    assert!(deploy.ends_with("last 20s"), "{deploy}");
}

#[test]
fn a_queued_job_shows_its_last_duration() {
    let mut world = active_world();
    with_last_jobs(&mut world, &[("notify (linux-x64)", 5)]);
    let frame = TermRenderer::frame_text(&world, false, 80, now());
    let notify = row(&frame, "notify (linux-x64)");
    assert!(
        notify.contains('—') && notify.ends_with("last 5s"),
        "{notify}"
    );
}

#[test]
fn finished_jobs_do_not_repeat_last_time() {
    let mut world = active_world();
    with_last_jobs(&mut world, &[("build (linux-x64)", 300)]);
    let frame = TermRenderer::frame_text(&world, false, 80, now());
    assert!(
        !row(&frame, "build (linux-x64)").contains("last"),
        "{frame}"
    );
}

#[test]
fn without_job_history_rows_are_unchanged() {
    let mut world = active_world();
    world.stats = Some(stats_with_median(200));
    let with_median = TermRenderer::frame_text(&world, false, 80, now());
    assert!(!with_median.contains("last"), "{with_median}");
}

#[test]
fn the_reference_never_overflows_a_narrow_terminal() {
    let mut world = active_world();
    with_last_jobs(
        &mut world,
        &[("deploy (linux-x64)", 82), ("notify (linux-x64)", 5)],
    );
    for width in [40, 50, 60] {
        let frame = TermRenderer::frame_text(&world, false, width, now());
        for line in frame.lines() {
            assert!(line.width() <= width, "{width}: {line:?}");
        }
    }
}
