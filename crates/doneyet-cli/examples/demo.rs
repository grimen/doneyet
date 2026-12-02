#![allow(unsafe_code, reason = "env is set before any thread starts")]

use std::process::ExitCode;
use std::sync::Mutex;
use std::sync::mpsc::Sender;
use std::time::Instant;

use jiff::{SignedDuration, Timestamp};
use serde_json::{Value, json};
use wiremock::matchers::path_regex;
use wiremock::{Mock, MockServer, Request, Respond, ResponseTemplate};

const LIVE_RUN: u64 = 42;
const DEMO_REPO: &str = "acme/demo";
const HEAD_SHA: &str = "c0ffee1000000000000000000000000000000000";
const FINISHED: u64 = 10_000;
const FAILING_SLOT: u64 = 4;
const DEPLOY_SLOT: u64 = 5;
const WORKFLOW_PATH: &str = ".github/workflows/ci.yml";
const WORKFLOW: &str = r#"name: ci
on:
  push:
    branches: [main]
jobs:
  lint:
    runs-on: ubuntu-latest
    steps:
      - run: cargo fmt --check
      - run: cargo clippy
  build:
    runs-on: ubuntu-latest
    steps:
      - run: cargo build --release
      - uses: actions/upload-artifact@v4
  test:
    needs: build
    strategy:
      matrix:
        os: [ubuntu-latest, macos-latest]
    runs-on: ${{ matrix.os }}
    steps:
      - run: cargo nextest run
  deploy:
    needs: [lint, test]
    runs-on: ubuntu-latest
    steps:
      - run: ./deploy staging
"#;
const HISTORY: &[(u64, i64, bool)] = &[(41, 3_600, false), (40, 7_200, true), (39, 10_800, false)];

struct Step {
    name: &'static str,
    start: u64,
    end: u64,
}

struct JobSpec {
    slot: u64,
    name: &'static str,
    label: &'static str,
    steps: &'static [Step],
}

const fn step(name: &'static str, start: u64, end: u64) -> Step {
    Step { name, start, end }
}

const JOBS: &[JobSpec] = &[
    JobSpec {
        slot: 1,
        name: "lint",
        label: "ubuntu-latest",
        steps: &[
            step("Set up job", 1, 2),
            step("cargo fmt --check", 2, 4),
            step("cargo clippy", 4, 9),
        ],
    },
    JobSpec {
        slot: 2,
        name: "build",
        label: "ubuntu-latest",
        steps: &[
            step("Set up job", 1, 2),
            step("cargo build --release", 2, 10),
            step("Upload artifact", 10, 12),
        ],
    },
    JobSpec {
        slot: 3,
        name: "test (ubuntu-latest)",
        label: "ubuntu-latest",
        steps: &[
            step("Set up job", 12, 13),
            step("cargo nextest run", 13, 24),
        ],
    },
    JobSpec {
        slot: FAILING_SLOT,
        name: "test (macos-latest)",
        label: "macos-latest",
        steps: &[
            step("Set up job", 12, 14),
            step("cargo nextest run", 14, 27),
        ],
    },
    JobSpec {
        slot: DEPLOY_SLOT,
        name: "deploy",
        label: "ubuntu-latest",
        steps: &[
            step("Set up job", 27, 28),
            step("Deploy to staging", 28, 31),
        ],
    },
];

fn main() -> ExitCode {
    let mut args: Vec<String> = std::env::args().skip(1).collect();
    let fail = remove_flag(&mut args, "--fail");
    let serve = args.first().is_some_and(|arg| arg == "serve");
    let port = if serve {
        std::env::var("DONEYET_DEMO_PORT")
            .ok()
            .and_then(|port| port.parse().ok())
            .unwrap_or(8787)
    } else {
        0
    };
    let listener = match std::net::TcpListener::bind(("127.0.0.1", port)) {
        Ok(listener) => listener,
        Err(error) => {
            eprintln!("demo: cannot listen on 127.0.0.1:{port}: {error}");
            return ExitCode::from(4);
        }
    };
    let api_base = format!("http://{}", listener.local_addr().expect("bound address"));
    if serve {
        println!("demo: fake GitHub API on {api_base} (ctrl-c to stop)");
        println!("  doneyet watch {DEMO_REPO} --api-base {api_base} --token demo --interval 1");
        println!("  doneyet dash  {DEMO_REPO} --api-base {api_base} --token demo --interval 1");
        println!(
            "  doneyet rerun {LIVE_RUN} --repo {DEMO_REPO} --api-base {api_base} --token demo"
        );
        serve_on(listener, fail, None);
        return ExitCode::SUCCESS;
    }
    let config = std::env::temp_dir().join(format!("doneyet-demo-{}.toml", std::process::id()));
    if let Err(error) = std::fs::write(
        &config,
        format!("api_base = \"{api_base}\"\ninterval = 1\n"),
    ) {
        eprintln!("demo: cannot write {}: {error}", config.display());
        return ExitCode::from(4);
    }
    unsafe {
        std::env::set_var("DONEYET_CONFIG", &config);
        std::env::set_var("DONEYET_TOKEN", "demo");
    }
    let (ready_tx, ready_rx) = std::sync::mpsc::channel();
    std::thread::spawn(move || serve_on(listener, fail, Some(ready_tx)));
    if ready_rx.recv().is_err() {
        eprintln!("demo: fake GitHub API failed to start");
        return ExitCode::from(4);
    }
    let argv = std::iter::once("doneyet".to_string())
        .chain(with_demo_repo(args))
        .collect();
    let code = doneyet_cli::run(argv);
    let _ = std::fs::remove_file(&config);
    code
}

fn serve_on(listener: std::net::TcpListener, fail: bool, ready: Option<Sender<()>>) {
    let runtime = tokio::runtime::Runtime::new().expect("tokio runtime");
    runtime.block_on(async move {
        let server = MockServer::builder().listener(listener).start().await;
        Mock::given(path_regex(r"^/repos/[^/]+/[^/]+/"))
            .respond_with(Demo {
                clock: Mutex::new((Instant::now(), whole_second_now())),
                fail,
            })
            .mount(&server)
            .await;
        if let Some(ready) = ready {
            let _ = ready.send(());
        }
        std::future::pending::<()>().await;
    });
}

fn remove_flag(args: &mut Vec<String>, flag: &str) -> bool {
    let before = args.len();
    args.retain(|arg| arg != flag);
    args.len() != before
}

fn looks_like_repo(arg: &str) -> bool {
    !arg.starts_with(['-', '.', '~', '/']) && arg.split('/').count() == 2 && !arg.ends_with('/')
}

fn with_demo_repo(mut args: Vec<String>) -> Vec<String> {
    if args.first().is_none_or(|arg| arg.starts_with('-')) {
        args.insert(0, "watch".to_string());
    }
    match args[0].as_str() {
        "watch" | "dash" | "runs" if !args[1..].iter().any(|arg| looks_like_repo(arg)) => {
            args.insert(1, DEMO_REPO.to_string());
        }
        "run" | "rerun" | "cancel" if !args.iter().any(|arg| arg == "--repo") => {
            args.extend(["--repo".to_string(), DEMO_REPO.to_string()]);
        }
        _ => {}
    }
    args
}

fn whole_second_now() -> Timestamp {
    Timestamp::from_second(Timestamp::now().as_second()).expect("now is in range")
}

fn at(base: Timestamp, secs: u64) -> String {
    (base + SignedDuration::from_secs(secs as i64)).to_string()
}

fn run_clock(run_id: u64, t: u64, fail: bool) -> Option<(u64, bool)> {
    if run_id == LIVE_RUN {
        return Some((t, fail));
    }
    HISTORY
        .iter()
        .find(|(id, _, _)| *id == run_id)
        .map(|&(_, _, failed)| (FINISHED, failed))
}

fn run_base(run_id: u64, base: Timestamp) -> Timestamp {
    HISTORY
        .iter()
        .find(|(id, _, _)| *id == run_id)
        .map_or(base, |&(_, ago, _)| base - SignedDuration::from_secs(ago))
}

fn job_end(spec: &JobSpec) -> u64 {
    spec.steps.last().map_or(0, |step| step.end)
}

fn run_end(fail: bool) -> u64 {
    if fail {
        JOBS.iter()
            .find(|spec| spec.slot == FAILING_SLOT)
            .map_or(0, job_end)
    } else {
        JOBS.iter().map(job_end).max().unwrap_or(0)
    }
}

fn title(run_id: u64) -> &'static str {
    match run_id {
        LIVE_RUN => "hello, doneyet",
        41 => "tune retry backoff",
        40 => "add ETA to the header",
        _ => "initial pipeline",
    }
}

fn run_json(run_id: u64, t: u64, base: Timestamp, fail: bool) -> Option<Value> {
    let (t, fail) = run_clock(run_id, t, fail)?;
    let base = run_base(run_id, base);
    let end = run_end(fail);
    let (status, conclusion) = if t < 1 {
        ("queued", Value::Null)
    } else if t < end {
        ("in_progress", Value::Null)
    } else {
        ("completed", json!(if fail { "failure" } else { "success" }))
    };
    Some(json!({
        "id": run_id,
        "run_number": run_id,
        "name": "ci.yml",
        "path": WORKFLOW_PATH,
        "display_title": title(run_id),
        "head_branch": "main",
        "head_sha": HEAD_SHA,
        "event": "push",
        "status": status,
        "conclusion": conclusion,
        "actor": { "login": "demo" },
        "html_url": format!("https://github.com/{DEMO_REPO}/actions/runs/{run_id}"),
        "created_at": at(base, 0),
        "run_started_at": at(base, 1),
        "updated_at": at(base, t.min(end)),
    }))
}

fn runs_page_json(t: u64, base: Timestamp, fail: bool) -> Value {
    let runs: Vec<Value> = std::iter::once(LIVE_RUN)
        .chain(HISTORY.iter().map(|(id, _, _)| *id))
        .filter_map(|id| run_json(id, t, base, fail))
        .collect();
    json!({ "total_count": runs.len(), "workflow_runs": runs })
}

fn jobs_json(run_id: u64, t: u64, base: Timestamp, fail: bool) -> Option<Value> {
    let (t, fail) = run_clock(run_id, t, fail)?;
    let base = run_base(run_id, base);
    let jobs: Vec<Value> = JOBS
        .iter()
        .map(|spec| job_json(run_id, spec, t, base, fail))
        .collect();
    Some(json!({ "total_count": jobs.len(), "jobs": jobs }))
}

fn job_json(run_id: u64, spec: &JobSpec, t: u64, base: Timestamp, fail: bool) -> Value {
    let id = run_id * 100 + spec.slot;
    let start = spec.steps.first().map_or(0, |step| step.start);
    let end = job_end(spec);
    let skipped = fail && spec.slot == DEPLOY_SLOT;
    let failing = fail && spec.slot == FAILING_SLOT;
    let (status, conclusion, started, completed, steps) = if skipped && t >= run_end(true) {
        let stamp = json!(at(base, run_end(true)));
        ("completed", json!("skipped"), stamp.clone(), stamp, vec![])
    } else if skipped || t < start {
        ("queued", Value::Null, Value::Null, Value::Null, vec![])
    } else {
        let steps = spec
            .steps
            .iter()
            .enumerate()
            .map(|(index, step)| step_json(step, index as u64 + 1, t, base, failing))
            .collect();
        if t < end {
            (
                "in_progress",
                Value::Null,
                json!(at(base, start)),
                Value::Null,
                steps,
            )
        } else {
            let conclusion = if failing { "failure" } else { "success" };
            let done = json!(at(base, end));
            (
                "completed",
                json!(conclusion),
                json!(at(base, start)),
                done,
                steps,
            )
        }
    };
    let runner = if started.is_null() {
        Value::Null
    } else {
        json!(format!("demo-runner-{}", spec.slot))
    };
    json!({
        "id": id,
        "run_id": run_id,
        "status": status,
        "conclusion": conclusion,
        "name": spec.name,
        "started_at": started,
        "completed_at": completed,
        "runner_name": runner,
        "labels": [spec.label],
        "steps": steps,
    })
}

fn step_json(step: &Step, number: u64, t: u64, base: Timestamp, failing_job: bool) -> Value {
    let last = failing_job && step.name == "cargo nextest run";
    let (status, conclusion, started, completed) = if t < step.start {
        ("queued", Value::Null, Value::Null, Value::Null)
    } else if t < step.end {
        (
            "in_progress",
            Value::Null,
            json!(at(base, step.start)),
            Value::Null,
        )
    } else {
        let conclusion = if last { "failure" } else { "success" };
        (
            "completed",
            json!(conclusion),
            json!(at(base, step.start)),
            json!(at(base, step.end)),
        )
    };
    json!({
        "name": step.name,
        "number": number,
        "status": status,
        "conclusion": conclusion,
        "started_at": started,
        "completed_at": completed,
    })
}

fn locate_job(job_id: u64) -> Option<(u64, &'static JobSpec)> {
    let spec = JOBS.iter().find(|spec| spec.slot == job_id % 100)?;
    Some((job_id / 100, spec))
}

fn annotations_json(job_id: u64, t: u64, fail: bool) -> Value {
    let failed = locate_job(job_id)
        .and_then(|(run_id, spec)| {
            let (t, fail) = run_clock(run_id, t, fail)?;
            Some(fail && spec.slot == FAILING_SLOT && t >= job_end(spec))
        })
        .unwrap_or(false);
    if !failed {
        return json!([]);
    }
    json!([
        {
            "path": "crates/doneyet-app/src/clock.rs",
            "start_line": 42,
            "annotation_level": "failure",
            "message": "clock::eta_counts_down panicked: assertion `left == right` failed (left: 88, right: 87)"
        },
        {
            "path": null,
            "start_line": null,
            "annotation_level": "failure",
            "message": "Process completed with exit code 100."
        }
    ])
}

const TESTS: &[&str] = &[
    "model::phase_parses_github_status",
    "diff::new_job_emits_started",
    "diff::finished_step_emits_completed",
    "stats::median_of_recent_runs",
    "logtail::keeps_the_last_n_lines",
    "theme::partial_theme_falls_back",
    "renderer::frame_matches_golden",
    "engine::push_preempts_polling",
    "engine::timeout_exits_two",
    "retry::backs_off_on_5xx",
];

fn step_lines(name: &str) -> Vec<String> {
    match name {
        "Set up job" => vec![
            "Current runner version: 'demo'".to_string(),
            "Operating System: Demo OS".to_string(),
        ],
        "cargo fmt --check" => vec!["Checking formatting... ok".to_string()],
        "cargo clippy" => ["core", "ux", "github", "app", "cli"]
            .iter()
            .map(|krate| format!("    Checking doneyet-{krate} v0.3.0"))
            .chain(["    Finished `dev` profile".to_string()])
            .collect(),
        "cargo build --release" => [
            "serde", "tokio", "reqwest", "core", "ux", "github", "app", "cli",
        ]
        .iter()
        .map(|krate| format!("   Compiling {krate}"))
        .chain(["    Finished `release` profile".to_string()])
        .collect(),
        "Upload artifact" => vec!["Uploaded doneyet (4.2 MB)".to_string()],
        "cargo nextest run" => TESTS
            .iter()
            .map(|test| format!("        PASS [   0.012s] doneyet {test}"))
            .collect(),
        "Deploy to staging" => vec![
            "Deploying c0ffee1 to staging...".to_string(),
            "Deployed.".to_string(),
        ],
        _ => vec![],
    }
}

fn job_logs(job_id: u64, t: u64, fail: bool) -> Option<String> {
    let (run_id, spec) = locate_job(job_id)?;
    let (t, fail) = run_clock(run_id, t, fail)?;
    if fail && spec.slot == DEPLOY_SLOT {
        return Some(String::new());
    }
    if t < job_end(spec) {
        return None;
    }
    let failing = fail && spec.slot == FAILING_SLOT;
    let mut out = String::new();
    for step in spec.steps {
        out.push_str(&format!("> {}\n", step.name));
        for line in step_lines(step.name) {
            out.push_str(&line);
            out.push('\n');
        }
        if failing && step.name == "cargo nextest run" {
            out.push_str("        FAIL [   0.420s] doneyet clock::eta_counts_down\n");
            out.push_str("error: test run failed\n");
        }
    }
    Some(out)
}

struct Demo {
    clock: Mutex<(Instant, Timestamp)>,
    fail: bool,
}

impl Respond for Demo {
    fn respond(&self, request: &Request) -> ResponseTemplate {
        let (start, base) = *self.clock.lock().expect("demo clock");
        let t = start.elapsed().as_secs();
        let path: Vec<&str> = request.url.path().trim_matches('/').split('/').collect();
        let rest = path.get(3..).unwrap_or(&[]);
        let id = |raw: &str| raw.parse::<u64>().ok();
        let found = |value: Option<Value>| match value {
            Some(value) => ResponseTemplate::new(200).set_body_json(value),
            None => ResponseTemplate::new(404),
        };
        match rest {
            ["actions", "runs"] => found(Some(runs_page_json(t, base, self.fail))),
            ["actions", "runs", run] => {
                found(id(run).and_then(|run| run_json(run, t, base, self.fail)))
            }
            ["actions", "runs", run, "jobs"] => {
                found(id(run).and_then(|run| jobs_json(run, t, base, self.fail)))
            }
            ["actions", "runs", run, "rerun" | "rerun-failed-jobs"]
                if request.method.as_str() == "POST" =>
            {
                if id(run) == Some(LIVE_RUN) {
                    *self.clock.lock().expect("demo clock") = (Instant::now(), whole_second_now());
                }
                ResponseTemplate::new(201)
            }
            ["actions", "jobs", job, "logs"] => {
                match id(job).and_then(|job| job_logs(job, t, self.fail)) {
                    Some(log) => ResponseTemplate::new(200).set_body_string(log),
                    None => ResponseTemplate::new(404),
                }
            }
            ["check-runs", job, "annotations"] => {
                found(id(job).map(|job| annotations_json(job, t, self.fail)))
            }
            ["contents", ".github", "workflows", "ci.yml"] => {
                ResponseTemplate::new(200).set_body_string(WORKFLOW)
            }
            ["pulls", _] => found(Some(json!({ "head": { "sha": HEAD_SHA } }))),
            _ => ResponseTemplate::new(404),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use doneyet_core::model::{Conclusion, Phase, RepoRef, RunsQuery};
    use doneyet_core::ports::{AnnotationSource, GraphSource, LogSource, ProviderError, RunSource};
    use doneyet_github::{GithubConfig, GithubProvider};
    use std::str::FromStr;

    fn base() -> Timestamp {
        "2026-12-01T10:00:00Z".parse().unwrap()
    }

    fn strings(args: &[&str]) -> Vec<String> {
        args.iter().map(|arg| arg.to_string()).collect()
    }

    fn job<'a>(jobs: &'a Value, name: &str) -> &'a Value {
        jobs["jobs"]
            .as_array()
            .unwrap()
            .iter()
            .find(|job| job["name"] == name)
            .unwrap_or_else(|| panic!("no job named {name}: {jobs}"))
    }

    #[test]
    fn no_args_watches_the_demo_repo() {
        assert_eq!(with_demo_repo(vec![]), strings(&["watch", DEMO_REPO]));
    }

    #[test]
    fn listing_commands_get_the_demo_repo_right_after_the_command() {
        assert_eq!(
            with_demo_repo(strings(&["dash", "--json"])),
            strings(&["dash", DEMO_REPO, "--json"])
        );
        assert_eq!(
            with_demo_repo(strings(&["watch", "--logs"])),
            strings(&["watch", DEMO_REPO, "--logs"]),
            "after --logs the repo would be read as the line count"
        );
        assert_eq!(
            with_demo_repo(strings(&["--logs"])),
            strings(&["watch", DEMO_REPO, "--logs"])
        );
    }

    #[test]
    fn run_id_commands_get_the_demo_repo_as_a_flag() {
        assert_eq!(
            with_demo_repo(strings(&["run", "40"])),
            strings(&["run", "40", "--repo", DEMO_REPO])
        );
    }

    #[test]
    fn an_explicit_repo_is_left_alone() {
        assert_eq!(
            with_demo_repo(strings(&["runs", "octo/cat"])),
            strings(&["runs", "octo/cat"])
        );
        assert_eq!(
            with_demo_repo(strings(&["run", "40", "--repo", "octo/cat"])),
            strings(&["run", "40", "--repo", "octo/cat"])
        );
    }

    #[test]
    fn the_live_run_is_queued_before_it_starts() {
        let run = run_json(LIVE_RUN, 0, base(), false).unwrap();
        assert_eq!(run["status"], "queued", "{run}");
        assert_eq!(run["conclusion"], Value::Null, "{run}");
    }

    #[test]
    fn jobs_progress_through_their_steps() {
        let jobs = jobs_json(LIVE_RUN, 5, base(), false).unwrap();
        let lint = job(&jobs, "lint");
        assert_eq!(lint["status"], "in_progress", "{lint}");
        let steps = lint["steps"].as_array().unwrap();
        assert!(
            steps.iter().any(|step| step["status"] == "completed"),
            "{lint}"
        );
        assert!(
            steps.iter().any(|step| step["status"] == "in_progress"),
            "{lint}"
        );
        let deploy = job(&jobs, "deploy");
        assert_eq!(deploy["status"], "queued", "{deploy}");
    }

    #[test]
    fn the_happy_path_ends_in_success() {
        let run = run_json(LIVE_RUN, 120, base(), false).unwrap();
        assert_eq!(run["status"], "completed", "{run}");
        assert_eq!(run["conclusion"], "success", "{run}");
        let jobs = jobs_json(LIVE_RUN, 120, base(), false).unwrap();
        for job in jobs["jobs"].as_array().unwrap() {
            assert_eq!(job["conclusion"], "success", "{job}");
        }
    }

    #[test]
    fn the_failing_path_fails_a_test_job_and_skips_deploy() {
        let run = run_json(LIVE_RUN, 120, base(), true).unwrap();
        assert_eq!(run["conclusion"], "failure", "{run}");
        let jobs = jobs_json(LIVE_RUN, 120, base(), true).unwrap();
        let macos = job(&jobs, "test (macos-latest)");
        assert_eq!(macos["conclusion"], "failure", "{macos}");
        assert_eq!(job(&jobs, "deploy")["conclusion"], "skipped");
        let failed_id = macos["id"].as_u64().unwrap();
        let annotations = annotations_json(failed_id, 120, true);
        assert!(
            annotations
                .as_array()
                .unwrap()
                .iter()
                .any(|a| a["annotation_level"] == "failure"),
            "{annotations}"
        );
        assert!(job_logs(failed_id, 120, true).unwrap().contains("FAIL"));
    }

    #[test]
    fn logs_wait_for_the_job_to_finish_like_github() {
        let jobs = jobs_json(LIVE_RUN, 120, base(), false).unwrap();
        let id = job(&jobs, "test (ubuntu-latest)")["id"].as_u64().unwrap();
        let end = job_end(locate_job(id).unwrap().1);
        for t in 0..end {
            assert_eq!(job_logs(id, t, false), None, "t={t}");
        }
        let whole = job_logs(id, end, false).expect("the finished job's log");
        assert!(whole.contains("> cargo nextest run"), "{whole}");
        assert_eq!(job_logs(id, end + 30, false), Some(whole));
    }

    #[tokio::test]
    async fn the_real_provider_gets_no_log_for_a_running_job() {
        let (_server, provider) = provider_against(false, 20).await;
        let jobs = provider.list_jobs(LIVE_RUN).await.expect("jobs parse");
        let running = jobs
            .iter()
            .find(|job| job.phase == Phase::InProgress)
            .expect("a running job");
        let error = provider.job_logs(running.id).await.expect_err("no log yet");
        assert!(matches!(error, ProviderError::NotFound(_)), "{error:?}");
    }

    #[test]
    fn history_has_finished_runs_of_the_same_workflow() {
        let page = runs_page_json(0, base(), false);
        let runs = page["workflow_runs"].as_array().unwrap();
        assert_eq!(runs[0]["id"], LIVE_RUN, "{page}");
        let finished: Vec<_> = runs
            .iter()
            .filter(|run| run["status"] == "completed" && run["name"] == runs[0]["name"])
            .collect();
        assert!(finished.len() >= 3, "{page}");
    }

    async fn provider_against(fail: bool, elapsed_secs: u64) -> (MockServer, GithubProvider) {
        let server = MockServer::start().await;
        let start = Instant::now()
            .checked_sub(std::time::Duration::from_secs(elapsed_secs))
            .unwrap();
        wiremock::Mock::given(path_regex(r"^/repos/[^/]+/[^/]+/"))
            .respond_with(Demo {
                clock: Mutex::new((start, base())),
                fail,
            })
            .mount(&server)
            .await;
        let provider = GithubProvider::new(
            RepoRef::from_str(DEMO_REPO).unwrap(),
            GithubConfig {
                api_base: server.uri(),
                token: Some("demo".to_string()),
                ..GithubConfig::default()
            },
        )
        .unwrap();
        (server, provider)
    }

    #[tokio::test]
    async fn the_real_provider_reads_the_finished_failing_run() {
        let (_server, provider) = provider_against(true, 120).await;
        let page = provider
            .list_runs(&RunsQuery {
                repo: RepoRef::from_str(DEMO_REPO).unwrap(),
                branch: None,
                head_sha: None,
                event: None,
                limit: 20,
            })
            .await
            .expect("runs page parses");
        assert_eq!(page.runs[0].id, LIVE_RUN);
        let run = provider.get_run(LIVE_RUN).await.expect("run parses");
        assert_eq!(run.phase, Phase::Done(Conclusion::Failure));
        let jobs = provider.list_jobs(LIVE_RUN).await.expect("jobs parse");
        let failed = jobs
            .iter()
            .find(|job| job.phase == Phase::Done(Conclusion::Failure))
            .expect("one failed job");
        let annotations = provider
            .list_annotations(failed.id)
            .await
            .expect("annotations parse");
        assert!(!annotations.is_empty());
        let logs = provider.job_logs(failed.id).await.expect("logs fetch");
        assert!(String::from_utf8_lossy(&logs).contains("FAIL"));
    }

    #[test]
    fn runs_name_their_workflow_file() {
        let run = run_json(LIVE_RUN, 0, base(), false).unwrap();
        assert_eq!(run["path"], ".github/workflows/ci.yml", "{run}");
    }

    #[tokio::test]
    async fn the_real_provider_reads_the_job_graph_of_the_workflow_file() {
        let (_server, provider) = provider_against(false, 0).await;
        let run = provider.get_run(LIVE_RUN).await.expect("run parses");
        let graph = provider
            .job_graph(&run)
            .await
            .expect("workflow parses")
            .expect("the demo serves its workflow file");
        let jobs = provider.list_jobs(LIVE_RUN).await.expect("jobs parse");
        for job in &jobs {
            assert!(
                graph.node_for(&job.name).is_some(),
                "{} has a node",
                job.name
            );
        }
        let deploy = graph.node_for("deploy").expect("deploy");
        assert_eq!(deploy.needs, ["lint", "test"]);
        let stages: Vec<Vec<&str>> = graph
            .stages()
            .iter()
            .map(|stage| stage.iter().map(|node| node.key.as_str()).collect())
            .collect();
        assert_eq!(
            stages,
            [vec!["lint", "build"], vec!["test"], vec!["deploy"]]
        );
    }

    #[tokio::test]
    async fn the_real_provider_sees_the_live_run_in_progress() {
        let (_server, provider) = provider_against(false, 10).await;
        let run = provider.get_run(LIVE_RUN).await.expect("run parses");
        assert_eq!(run.phase, Phase::InProgress);
    }
}
