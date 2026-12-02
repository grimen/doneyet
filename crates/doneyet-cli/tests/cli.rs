use std::time::Duration;

use assert_cmd::Command;
use doneyet_core::model::Conclusion;
use wiremock::matchers::{method, path};
use wiremock::{Mock, MockServer, ResponseTemplate};

fn doneyet() -> Command {
    Command::cargo_bin("doneyet").expect("binary")
}

const ACTIVE_RUN_PAGE: &str = r#"{"total_count":1,"workflow_runs":[{"id":2841,"run_number":2841,"name":"ci.yml","display_title":"build & test","head_branch":"main","head_sha":"abc","event":"push","status":"in_progress","conclusion":null,"actor":{"login":"jonas"},"html_url":"https://github.com/acme/api/actions/runs/2841","created_at":"2026-09-21T10:00:00Z","run_started_at":"2026-09-21T10:00:01Z","updated_at":"2026-09-21T10:00:30Z"}]}"#;

const COMPLETED_RUN_PAGE: &str = r#"{"total_count":1,"workflow_runs":[{"id":2841,"run_number":2841,"name":"ci.yml","display_title":"build & test","head_branch":"main","head_sha":"abc","event":"push","status":"completed","conclusion":"success","actor":{"login":"jonas"},"html_url":"https://github.com/acme/api/actions/runs/2841","created_at":"2026-09-21T10:00:00Z","run_started_at":"2026-09-21T10:00:01Z","updated_at":"2026-09-21T10:03:00Z"}]}"#;

const EMPTY_JOBS: &str = r#"{"total_count":0,"jobs":[]}"#;

const JOB_FILTER_JOBS: &str = r#"{"total_count":2,"jobs":[
  {"id":1,"run_id":2841,"status":"completed","conclusion":"success","name":"make (arm64)","started_at":"2026-09-21T10:00:02Z","completed_at":"2026-09-21T10:01:30Z","runner_name":"gh-runner-01","labels":["arm64"],"steps":[]},
  {"id":2,"run_id":2841,"status":"in_progress","conclusion":null,"name":"test (macos-latest)","started_at":"2026-09-21T10:01:31Z","completed_at":null,"runner_name":null,"labels":["macos-latest"],"steps":[]}
]}"#;

#[test]
fn themes_lists_every_builtin_theme() {
    let output = doneyet().arg("themes").output().expect("run binary");
    assert_eq!(output.status.code(), Some(0), "{output:?}");
    let stdout = String::from_utf8_lossy(&output.stdout);
    let listed: Vec<&str> = stdout.lines().collect();
    assert_eq!(listed, doneyet_ux::theme::BUILTIN_THEMES, "{stdout}");
}

#[tokio::test(flavor = "multi_thread")]
async fn runs_without_a_theme_uses_the_dots_look() {
    let server = MockServer::start().await;
    Mock::given(method("GET"))
        .and(path("/repos/acme/api/actions/runs"))
        .respond_with(
            ResponseTemplate::new(200).set_body_string(doneyet_contract::fixtures::RUNS_PAGE),
        )
        .mount(&server)
        .await;
    let output = doneyet()
        .args([
            "runs",
            "acme/api",
            "--no-color",
            "--api-base",
            &server.uri(),
        ])
        .env_remove("DONEYET_CONFIG")
        .env("HOME", std::env::temp_dir().join("doneyet-no-config-home"))
        .output()
        .expect("run binary");
    assert!(output.status.success(), "{output:?}");
    let stdout = String::from_utf8_lossy(&output.stdout);
    assert!(stdout.contains('●'), "{stdout}");
    assert!(!stdout.contains('✔'), "{stdout}");
}

#[tokio::test(flavor = "multi_thread")]
async fn random_theme_names_its_pick_on_stderr() {
    let server = MockServer::start().await;
    Mock::given(method("GET"))
        .and(path("/repos/acme/api/actions/runs"))
        .respond_with(
            ResponseTemplate::new(200).set_body_string(doneyet_contract::fixtures::RUNS_PAGE),
        )
        .mount(&server)
        .await;
    let output = doneyet()
        .args([
            "runs",
            "acme/api",
            "--theme",
            "random",
            "--api-base",
            &server.uri(),
        ])
        .output()
        .expect("run binary");
    assert!(output.status.success(), "{output:?}");
    let stderr = String::from_utf8_lossy(&output.stderr);
    let picked = stderr
        .lines()
        .find_map(|line| line.strip_prefix("doneyet: random theme: "))
        .unwrap_or_else(|| panic!("no theme note in {stderr}"));
    assert!(
        doneyet_ux::theme::BUILTIN_THEMES.contains(&picked),
        "{picked}"
    );
    assert!(String::from_utf8_lossy(&output.stdout).contains("#2842"));
}

#[tokio::test(flavor = "multi_thread")]
async fn every_builtin_theme_renders_the_runs_table() {
    let server = MockServer::start().await;
    Mock::given(method("GET"))
        .and(path("/repos/acme/api/actions/runs"))
        .respond_with(
            ResponseTemplate::new(200).set_body_string(doneyet_contract::fixtures::RUNS_PAGE),
        )
        .mount(&server)
        .await;
    for name in doneyet_ux::theme::BUILTIN_THEMES {
        let output = doneyet()
            .args([
                "runs",
                "acme/api",
                "--theme",
                name,
                "--api-base",
                &server.uri(),
            ])
            .output()
            .expect("run binary");
        assert!(output.status.success(), "{name}: {output:?}");
        assert!(
            String::from_utf8_lossy(&output.stdout).contains("#2842"),
            "{name}"
        );
    }
}

#[test]
fn completions_bash_exits_zero_and_mentions_doneyet() {
    let output = doneyet()
        .args(["completions", "bash"])
        .output()
        .expect("run binary");
    assert_eq!(output.status.code(), Some(0), "{output:?}");
    let stdout = String::from_utf8_lossy(&output.stdout);
    assert!(stdout.contains("doneyet"), "{stdout}");
}

#[test]
fn completions_zsh_exits_zero_and_mentions_doneyet() {
    let output = doneyet()
        .args(["completions", "zsh"])
        .output()
        .expect("run binary");
    assert_eq!(output.status.code(), Some(0), "{output:?}");
    let stdout = String::from_utf8_lossy(&output.stdout);
    assert!(stdout.contains("doneyet"), "{stdout}");
}

#[test]
fn completions_install_writes_file_and_prints_instruction() {
    let dir = std::env::temp_dir().join(format!("doneyet-install-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    let output = doneyet()
        .args(["completions", "bash", "--install"])
        .env("DONEYET_COMPLETIONS_DIR", &dir)
        .output()
        .expect("run binary");
    assert_eq!(output.status.code(), Some(0), "{output:?}");
    let file = dir.join("doneyet.bash");
    let contents = std::fs::read_to_string(&file).expect("completion file exists");
    assert!(
        !contents.trim().is_empty(),
        "completion file must be non-empty"
    );
    let stdout = String::from_utf8_lossy(&output.stdout);
    assert!(stdout.contains(&dir.display().to_string()), "{stdout}");
    assert!(stdout.contains("source"), "{stdout}");
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn completions_without_install_prints_to_stdout() {
    let dir = std::env::temp_dir().join(format!("doneyet-uninstalled-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).expect("create temp completions dir");
    let output = doneyet()
        .args(["completions", "fish"])
        .env("DONEYET_COMPLETIONS_DIR", &dir)
        .output()
        .expect("run binary");
    assert_eq!(output.status.code(), Some(0), "{output:?}");
    let stdout = String::from_utf8_lossy(&output.stdout);
    assert!(
        !stdout.trim().is_empty(),
        "stdout must carry the completion script"
    );
    assert!(stdout.contains("doneyet"), "{stdout}");
    let mut entries = dir.read_dir().expect("dir readable");
    assert!(
        entries.next().is_none(),
        "--install is what writes files; the completions dir must stay empty"
    );
    let _ = std::fs::remove_dir_all(&dir);
}

#[tokio::test(flavor = "multi_thread")]
async fn runs_command_lists_runs_and_exits_zero() {
    let server = MockServer::start().await;
    Mock::given(method("GET"))
        .and(path("/repos/acme/api/actions/runs"))
        .respond_with(
            ResponseTemplate::new(200).set_body_string(doneyet_contract::fixtures::RUNS_PAGE),
        )
        .expect(1..)
        .mount(&server)
        .await;
    let output = doneyet()
        .args(["runs", "acme/api", "--api-base", &server.uri()])
        .output()
        .expect("run binary");
    assert!(output.status.success(), "{output:?}");
    let stdout = String::from_utf8_lossy(&output.stdout);
    assert!(stdout.contains("#2842"), "{stdout}");
    assert!(stdout.contains("#2841"), "{stdout}");
    assert!(stdout.contains("feat/retries"), "{stdout}");
}

#[tokio::test(flavor = "multi_thread")]
async fn runs_with_explicit_repo_sends_no_branch_filter() {
    let server = MockServer::start().await;
    Mock::given(method("GET"))
        .and(path("/repos/acme/api/actions/runs"))
        .and(wiremock::matchers::query_param_is_missing("branch"))
        .respond_with(
            ResponseTemplate::new(200).set_body_string(doneyet_contract::fixtures::RUNS_PAGE),
        )
        .expect(1..)
        .mount(&server)
        .await;
    let output = doneyet()
        .args(["runs", "acme/api", "--api-base", &server.uri()])
        .output()
        .expect("run binary");
    assert!(output.status.success(), "{output:?}");
}

#[tokio::test(flavor = "multi_thread")]
async fn dash_with_explicit_repo_sends_no_branch_filter() {
    let server = MockServer::start().await;
    Mock::given(method("GET"))
        .and(path("/repos/acme/api/actions/runs"))
        .and(wiremock::matchers::query_param_is_missing("branch"))
        .respond_with(ResponseTemplate::new(200).set_body_string(ACTIVE_RUN_PAGE))
        .expect(1..)
        .mount(&server)
        .await;
    let output = doneyet()
        .args([
            "dash",
            "acme/api",
            "--json",
            "--timeout",
            "1",
            "--interval",
            "1",
            "--api-base",
            &server.uri(),
        ])
        .timeout(Duration::from_secs(30))
        .output()
        .expect("run binary");
    assert_eq!(output.status.code(), Some(2), "{output:?}");
}

#[tokio::test(flavor = "multi_thread")]
async fn watch_with_explicit_repo_sends_no_branch_filter() {
    let server = MockServer::start().await;
    Mock::given(method("GET"))
        .and(path("/repos/acme/api/actions/runs"))
        .and(wiremock::matchers::query_param_is_missing("branch"))
        .respond_with(ResponseTemplate::new(200).set_body_string(COMPLETED_RUN_PAGE))
        .expect(1..)
        .mount(&server)
        .await;
    Mock::given(method("GET"))
        .and(path("/repos/acme/api/actions/runs/2841/jobs"))
        .respond_with(ResponseTemplate::new(200).set_body_string(EMPTY_JOBS))
        .mount(&server)
        .await;
    let output = doneyet()
        .args(["watch", "acme/api", "--api-base", &server.uri()])
        .timeout(Duration::from_secs(30))
        .output()
        .expect("run binary");
    assert_eq!(output.status.code(), Some(0), "{output:?}");
}

#[tokio::test(flavor = "multi_thread")]
async fn watch_commit_sends_no_branch_filter() {
    let server = MockServer::start().await;
    Mock::given(method("GET"))
        .and(path("/repos/acme/api/actions/runs"))
        .and(wiremock::matchers::query_param("head_sha", "abc"))
        .and(wiremock::matchers::query_param_is_missing("branch"))
        .respond_with(ResponseTemplate::new(200).set_body_string(COMPLETED_RUN_PAGE))
        .expect(1..)
        .mount(&server)
        .await;
    let output = doneyet()
        .args([
            "watch",
            "acme/api",
            "--commit",
            "abc",
            "--interval",
            "1",
            "--api-base",
            &server.uri(),
        ])
        .timeout(Duration::from_secs(30))
        .output()
        .expect("run binary");
    assert_eq!(output.status.code(), Some(0), "{output:?}");
}

#[tokio::test(flavor = "multi_thread")]
async fn runs_with_explicit_branch_still_queries_that_branch() {
    let server = MockServer::start().await;
    Mock::given(method("GET"))
        .and(path("/repos/acme/api/actions/runs"))
        .and(wiremock::matchers::query_param("branch", "feat/explicit"))
        .respond_with(
            ResponseTemplate::new(200).set_body_string(doneyet_contract::fixtures::RUNS_PAGE),
        )
        .expect(1..)
        .mount(&server)
        .await;
    let output = doneyet()
        .args([
            "runs",
            "acme/api",
            "--branch",
            "feat/explicit",
            "--api-base",
            &server.uri(),
        ])
        .output()
        .expect("run binary");
    assert!(output.status.success(), "{output:?}");
    let stdout = String::from_utf8_lossy(&output.stdout);
    assert!(stdout.contains("#2841"), "{stdout}");
}

#[tokio::test(flavor = "multi_thread")]
async fn run_command_renders_with_the_chosen_theme() {
    let server = MockServer::start().await;
    Mock::given(method("GET"))
        .and(path("/repos/acme/api/actions/runs/2841"))
        .respond_with(ResponseTemplate::new(200).set_body_string(doneyet_contract::fixtures::RUN))
        .mount(&server)
        .await;
    Mock::given(method("GET"))
        .and(path("/repos/acme/api/actions/runs/2841/jobs"))
        .respond_with(ResponseTemplate::new(200).set_body_string(doneyet_contract::fixtures::JOBS))
        .mount(&server)
        .await;
    Mock::given(method("GET"))
        .and(path("/repos/acme/api/check-runs/399444496/annotations"))
        .respond_with(
            ResponseTemplate::new(200).set_body_string(doneyet_contract::fixtures::ANNOTATIONS),
        )
        .mount(&server)
        .await;
    let output = doneyet()
        .args([
            "run",
            "2841",
            "--repo",
            "acme/api",
            "--theme",
            "ascii",
            "--no-color",
            "--api-base",
            &server.uri(),
        ])
        .output()
        .expect("run binary");
    let stdout = String::from_utf8_lossy(&output.stdout);
    assert!(stdout.contains("#2841"), "{stdout}");
    assert!(
        stdout.is_ascii(),
        "--theme ascii must reach the run view: {stdout}"
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn run_command_exits_zero_on_success_conclusion() {
    let server = MockServer::start().await;
    Mock::given(method("GET"))
        .and(path("/repos/acme/api/actions/runs/2841"))
        .respond_with(ResponseTemplate::new(200).set_body_string(doneyet_contract::fixtures::RUN))
        .expect(1)
        .mount(&server)
        .await;
    Mock::given(method("GET"))
        .and(path("/repos/acme/api/actions/runs/2841/jobs"))
        .respond_with(ResponseTemplate::new(200).set_body_string(doneyet_contract::fixtures::JOBS))
        .expect(1)
        .mount(&server)
        .await;
    let output = doneyet()
        .args([
            "run",
            "2841",
            "--repo",
            "acme/api",
            "--api-base",
            &server.uri(),
        ])
        .output()
        .expect("run binary");
    assert!(output.status.success(), "{output:?}");
    let stdout = String::from_utf8_lossy(&output.stdout);
    assert!(stdout.contains("#2841"), "{stdout}");
    assert!(stdout.contains("success"), "{stdout}");
}

#[tokio::test(flavor = "multi_thread")]
async fn run_command_exits_one_on_failure_conclusion() {
    let failed_run = doneyet_contract::fixtures::RUN.replace("success", "failure");
    let server = MockServer::start().await;
    Mock::given(method("GET"))
        .and(path("/repos/acme/api/actions/runs/2841"))
        .respond_with(ResponseTemplate::new(200).set_body_string(failed_run))
        .expect(1)
        .mount(&server)
        .await;
    Mock::given(method("GET"))
        .and(path("/repos/acme/api/actions/runs/2841/jobs"))
        .respond_with(ResponseTemplate::new(200).set_body_string(EMPTY_JOBS))
        .expect(1)
        .mount(&server)
        .await;
    let output = doneyet()
        .args([
            "run",
            "2841",
            "--repo",
            "acme/api",
            "--api-base",
            &server.uri(),
        ])
        .output()
        .expect("run binary");
    assert_eq!(output.status.code(), Some(1), "{output:?}");
}

#[tokio::test(flavor = "multi_thread")]
async fn watch_command_follows_run_until_terminal() {
    let server = MockServer::start().await;
    Mock::given(method("GET"))
        .and(path("/repos/acme/api/actions/runs"))
        .respond_with(ResponseTemplate::new(200).set_body_string(ACTIVE_RUN_PAGE))
        .up_to_n_times(1)
        .expect(1)
        .mount(&server)
        .await;
    Mock::given(method("GET"))
        .and(path("/repos/acme/api/actions/runs"))
        .respond_with(ResponseTemplate::new(200).set_body_string(COMPLETED_RUN_PAGE))
        .expect(1..)
        .mount(&server)
        .await;
    Mock::given(method("GET"))
        .and(path("/repos/acme/api/actions/runs/2841/jobs"))
        .respond_with(ResponseTemplate::new(200).set_body_string(EMPTY_JOBS))
        .expect(1..)
        .mount(&server)
        .await;
    let output = doneyet()
        .args([
            "watch",
            "acme/api",
            "--interval",
            "1",
            "--api-base",
            &server.uri(),
        ])
        .timeout(Duration::from_secs(30))
        .output()
        .expect("run binary");
    assert_eq!(output.status.code(), Some(0), "{output:?}");
    let stdout = String::from_utf8_lossy(&output.stdout);
    assert!(stdout.contains("in_progress"), "{stdout}");
    assert!(stdout.contains("success"), "{stdout}");
}

#[tokio::test(flavor = "multi_thread")]
async fn watch_with_format_json_emits_jsonl_and_exits_zero() {
    let server = MockServer::start().await;
    Mock::given(method("GET"))
        .and(path("/repos/acme/api/actions/runs"))
        .respond_with(ResponseTemplate::new(200).set_body_string(ACTIVE_RUN_PAGE))
        .up_to_n_times(1)
        .expect(1)
        .mount(&server)
        .await;
    Mock::given(method("GET"))
        .and(path("/repos/acme/api/actions/runs"))
        .respond_with(ResponseTemplate::new(200).set_body_string(COMPLETED_RUN_PAGE))
        .expect(1..)
        .mount(&server)
        .await;
    Mock::given(method("GET"))
        .and(path("/repos/acme/api/actions/runs/2841/jobs"))
        .respond_with(ResponseTemplate::new(200).set_body_string(EMPTY_JOBS))
        .expect(1..)
        .mount(&server)
        .await;
    let output = doneyet()
        .args([
            "watch",
            "acme/api",
            "--format",
            "json",
            "--interval",
            "1",
            "--api-base",
            &server.uri(),
        ])
        .timeout(Duration::from_secs(30))
        .output()
        .expect("run binary");
    assert_eq!(output.status.code(), Some(0), "{output:?}");
    let stdout = String::from_utf8_lossy(&output.stdout);
    let lines: Vec<&str> = stdout.lines().collect();
    assert!(lines.len() >= 2, "expected render + finish lines: {stdout}");
    let first: doneyet_ux::record::RenderRecord =
        serde_json::from_str(lines[0]).expect("line 1 parses as a render record");
    assert_eq!(first.kind, "render", "{first:?}");
    assert_eq!(first.v, 1, "{first:?}");
    assert_eq!(first.world.run.id, 2841, "{first:?}");
    let last: doneyet_ux::record::FinishRecord =
        serde_json::from_str(lines[lines.len() - 1]).expect("last parses as a finish record");
    assert_eq!(last.kind, "finish", "{last:?}");
    assert_eq!(last.outcome.conclusion, Conclusion::Success, "{last:?}");
}

#[tokio::test(flavor = "multi_thread")]
async fn watch_format_json_rejects_commit_mode() {
    let output = doneyet()
        .args(["watch", "acme/api", "--commit", "abc", "--format", "json"])
        .output()
        .expect("run binary");
    assert_eq!(output.status.code(), Some(4), "{output:?}");
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(stderr.contains("json"), "{stderr}");
}

#[tokio::test(flavor = "multi_thread")]
async fn watch_timeout_rejects_commit_mode() {
    let output = doneyet()
        .args(["watch", "acme/api", "--commit", "abc", "--timeout", "10"])
        .output()
        .expect("run binary");
    assert_eq!(output.status.code(), Some(4), "{output:?}");
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(stderr.contains("timeout"), "{stderr}");
}

#[tokio::test(flavor = "multi_thread")]
async fn watch_with_job_filter_filters_rendered_jobs() {
    let server = MockServer::start().await;
    Mock::given(method("GET"))
        .and(path("/repos/acme/api/actions/runs"))
        .respond_with(ResponseTemplate::new(200).set_body_string(ACTIVE_RUN_PAGE))
        .up_to_n_times(1)
        .expect(1)
        .mount(&server)
        .await;
    Mock::given(method("GET"))
        .and(path("/repos/acme/api/actions/runs"))
        .respond_with(ResponseTemplate::new(200).set_body_string(COMPLETED_RUN_PAGE))
        .expect(1..)
        .mount(&server)
        .await;
    Mock::given(method("GET"))
        .and(path("/repos/acme/api/actions/runs/2841/jobs"))
        .respond_with(ResponseTemplate::new(200).set_body_string(JOB_FILTER_JOBS))
        .expect(1..)
        .mount(&server)
        .await;
    let output = doneyet()
        .args([
            "watch",
            "acme/api",
            "--job",
            "test",
            "--interval",
            "1",
            "--api-base",
            &server.uri(),
        ])
        .timeout(Duration::from_secs(30))
        .output()
        .expect("run binary");
    assert_eq!(output.status.code(), Some(0), "{output:?}");
    let stdout = String::from_utf8_lossy(&output.stdout);
    assert!(stdout.contains("test (macos-latest)"), "{stdout}");
    assert!(!stdout.contains("make (arm64)"), "{stdout}");
}

#[tokio::test(flavor = "multi_thread")]
async fn watch_job_filter_rejects_commit_mode() {
    let output = doneyet()
        .args(["watch", "acme/api", "--commit", "abc", "--job", "test"])
        .output()
        .expect("run binary");
    assert_eq!(output.status.code(), Some(4), "{output:?}");
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(stderr.contains("job"), "{stderr}");
}

#[tokio::test(flavor = "multi_thread")]
async fn watch_timeout_exits_two_when_run_never_finishes() {
    let server = MockServer::start().await;
    Mock::given(method("GET"))
        .and(path("/repos/acme/api/actions/runs"))
        .respond_with(ResponseTemplate::new(200).set_body_string(ACTIVE_RUN_PAGE))
        .expect(1..)
        .mount(&server)
        .await;
    Mock::given(method("GET"))
        .and(path("/repos/acme/api/actions/runs/2841/jobs"))
        .respond_with(ResponseTemplate::new(200).set_body_string(EMPTY_JOBS))
        .expect(1..)
        .mount(&server)
        .await;
    let started = std::time::Instant::now();
    let output = doneyet()
        .args([
            "watch",
            "acme/api",
            "--timeout",
            "1",
            "--interval",
            "1",
            "--api-base",
            &server.uri(),
        ])
        .timeout(Duration::from_secs(30))
        .output()
        .expect("run binary");
    let elapsed = started.elapsed();
    assert_eq!(output.status.code(), Some(2), "{output:?}");
    assert!(
        elapsed < Duration::from_secs(3),
        "timeout must exit promptly, took {elapsed:?}"
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn dash_timeout_exits_two_when_runs_never_finish() {
    let server = MockServer::start().await;
    Mock::given(method("GET"))
        .and(path("/repos/acme/api/actions/runs"))
        .respond_with(ResponseTemplate::new(200).set_body_string(ACTIVE_RUN_PAGE))
        .expect(1..)
        .mount(&server)
        .await;
    let started = std::time::Instant::now();
    let output = doneyet()
        .args([
            "dash",
            "acme/api",
            "--timeout",
            "1",
            "--interval",
            "1",
            "--api-base",
            &server.uri(),
        ])
        .timeout(Duration::from_secs(30))
        .output()
        .expect("run binary");
    let elapsed = started.elapsed();
    assert_eq!(output.status.code(), Some(2), "{output:?}");
    assert!(
        elapsed < Duration::from_secs(3),
        "timeout must exit promptly, took {elapsed:?}"
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn dash_json_emits_one_line_per_page() {
    let server = MockServer::start().await;
    Mock::given(method("GET"))
        .and(path("/repos/acme/api/actions/runs"))
        .respond_with(ResponseTemplate::new(200).set_body_string(ACTIVE_RUN_PAGE))
        .expect(1..)
        .mount(&server)
        .await;
    let output = doneyet()
        .args([
            "dash",
            "acme/api",
            "--json",
            "--timeout",
            "1",
            "--interval",
            "1",
            "--api-base",
            &server.uri(),
        ])
        .timeout(Duration::from_secs(30))
        .output()
        .expect("run binary");
    assert_eq!(output.status.code(), Some(2), "{output:?}");
    let stdout = String::from_utf8_lossy(&output.stdout);
    assert!(!stdout.is_empty(), "json mode must emit lines: {stdout}");
    assert!(
        !stdout.contains('\x1b'),
        "no terminal escapes on stdout: {stdout}"
    );
    assert!(
        !stdout.contains("(q quit"),
        "no interactive hint on stdout: {stdout}"
    );
    let lines: Vec<&str> = stdout.lines().collect();
    assert!(
        !lines.is_empty(),
        "expected at least one page line: {stdout}"
    );
    let value: serde_json::Value =
        serde_json::from_str(lines[0]).expect("first line parses as JSON");
    assert_eq!(value["kind"], "page", "{value}");
    assert!(value["ts"].is_u64(), "{value}");
    assert_eq!(value["page"]["total_count"], 1, "{value}");
    assert_eq!(value["page"]["runs"][0]["id"], 2841, "{value}");
}

#[tokio::test(flavor = "multi_thread")]
async fn dash_commit_filters_by_head_sha() {
    let server = MockServer::start().await;
    Mock::given(method("GET"))
        .and(path("/repos/acme/api/actions/runs"))
        .and(wiremock::matchers::query_param("head_sha", "abc1234"))
        .respond_with(ResponseTemplate::new(200).set_body_string(ACTIVE_RUN_PAGE))
        .expect(1..)
        .mount(&server)
        .await;
    let output = doneyet()
        .args([
            "dash",
            "acme/api",
            "--commit",
            "abc1234",
            "--timeout",
            "1",
            "--interval",
            "1",
            "--api-base",
            &server.uri(),
        ])
        .timeout(Duration::from_secs(30))
        .output()
        .expect("run binary");
    assert_eq!(output.status.code(), Some(2), "{output:?}");
}

#[tokio::test(flavor = "multi_thread")]
async fn watch_with_webhook_accepts_push_and_completes() {
    use hmac::{Hmac, KeyInit, Mac};
    use sha2::Sha256;

    let server = MockServer::start().await;
    Mock::given(method("GET"))
        .and(path("/repos/acme/api/actions/runs"))
        .respond_with(ResponseTemplate::new(200).set_body_string(ACTIVE_RUN_PAGE))
        .up_to_n_times(1)
        .expect(1)
        .mount(&server)
        .await;
    Mock::given(method("GET"))
        .and(path("/repos/acme/api/actions/runs"))
        .respond_with(ResponseTemplate::new(200).set_body_string(COMPLETED_RUN_PAGE))
        .expect(1..)
        .mount(&server)
        .await;
    Mock::given(method("GET"))
        .and(path("/repos/acme/api/actions/runs/2841/jobs"))
        .respond_with(ResponseTemplate::new(200).set_body_string(EMPTY_JOBS))
        .expect(1..)
        .mount(&server)
        .await;

    let webhook_port = 39471u16;
    let bin = env!("CARGO_BIN_EXE_doneyet");
    let child = std::process::Command::new(bin)
        .args([
            "watch",
            "acme/api",
            "--interval",
            "30",
            "--webhook",
            &format!("127.0.0.1:{webhook_port}"),
            "--webhook-secret",
            "e2e-secret",
            "--api-base",
            &server.uri(),
        ])
        .env("NO_COLOR", "1")
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::piped())
        .spawn()
        .expect("spawn doneyet");

    let body = r#"{"action":"in_progress","workflow_run":{"id":2841},"repository":{"full_name":"acme/api"}}"#;
    let mut mac = <Hmac<Sha256>>::new_from_slice(b"e2e-secret").unwrap();
    mac.update(body.as_bytes());
    let signature = format!("sha256={}", hex::encode(mac.finalize().into_bytes()));

    let mut delivered = false;
    for _ in 0..100 {
        tokio::time::sleep(Duration::from_millis(100)).await;
        let response = reqwest::Client::new()
            .post(format!("http://127.0.0.1:{webhook_port}/"))
            .header("x-github-event", "workflow_run")
            .header("x-hub-signature-256", &signature)
            .body(body)
            .send()
            .await;
        if let Ok(response) = response {
            assert_eq!(response.status(), 200);
            delivered = true;
            break;
        }
    }
    assert!(delivered, "webhook server never came up");

    let output = child.wait_with_output().expect("wait for doneyet");
    assert_eq!(output.status.code(), Some(0), "{output:?}");
    let stdout = String::from_utf8_lossy(&output.stdout);
    assert!(stdout.contains("in_progress"), "{stdout}");
    assert!(stdout.contains("success"), "{stdout}");
}

#[tokio::test(flavor = "multi_thread")]
async fn watch_with_record_writes_jsonl() {
    let server = MockServer::start().await;
    Mock::given(method("GET"))
        .and(path("/repos/acme/api/actions/runs"))
        .respond_with(ResponseTemplate::new(200).set_body_string(ACTIVE_RUN_PAGE))
        .up_to_n_times(1)
        .expect(1)
        .mount(&server)
        .await;
    Mock::given(method("GET"))
        .and(path("/repos/acme/api/actions/runs"))
        .respond_with(ResponseTemplate::new(200).set_body_string(COMPLETED_RUN_PAGE))
        .expect(1..)
        .mount(&server)
        .await;
    Mock::given(method("GET"))
        .and(path("/repos/acme/api/actions/runs/2841/jobs"))
        .respond_with(ResponseTemplate::new(200).set_body_string(EMPTY_JOBS))
        .expect(1..)
        .mount(&server)
        .await;

    let record_path =
        std::env::temp_dir().join(format!("doneyet-e2e-record-{}.jsonl", std::process::id()));
    let record_arg = record_path.to_string_lossy().to_string();
    let output = doneyet()
        .args([
            "watch",
            "acme/api",
            "--interval",
            "1",
            "--record",
            &record_arg,
            "--api-base",
            &server.uri(),
        ])
        .output()
        .expect("run binary");
    assert_eq!(output.status.code(), Some(0), "{output:?}");

    let recorded = std::fs::read_to_string(&record_path).expect("recording file exists");
    std::fs::remove_file(&record_path).ok();
    let renders = recorded.matches("\"kind\":\"render\"").count();
    let finishes = recorded.matches("\"kind\":\"finish\"").count();
    assert!(renders >= 2, "expected >= 2 render records: {recorded}");
    assert_eq!(
        finishes, 1,
        "expected exactly one finish record: {recorded}"
    );
    assert!(recorded.contains("\"v\":1"), "{recorded}");
    assert!(
        recorded.contains("\"phase\":\"InProgress\""),
        "domain must roundtrip: {recorded}"
    );
}

async fn mount_flip_mocks(server: &MockServer, final_page: String) {
    use std::sync::Arc;
    let final_page = Arc::new(final_page);
    let final_page2 = final_page.clone();
    Mock::given(method("GET"))
        .and(path("/repos/acme/api/actions/runs"))
        .respond_with(ResponseTemplate::new(200).set_body_string(ACTIVE_RUN_PAGE))
        .up_to_n_times(1)
        .expect(1)
        .mount(server)
        .await;
    Mock::given(method("GET"))
        .and(path("/repos/acme/api/actions/runs"))
        .respond_with(ResponseTemplate::new(200).set_body_string(final_page2.as_str().to_string()))
        .expect(1..)
        .mount(server)
        .await;
    Mock::given(method("GET"))
        .and(path("/repos/acme/api/actions/runs/2841/jobs"))
        .respond_with(ResponseTemplate::new(200).set_body_string(EMPTY_JOBS))
        .expect(1..)
        .mount(server)
        .await;
    let _ = final_page;
}

#[tokio::test(flavor = "multi_thread")]
async fn replay_success_recording_renders_and_exits_zero() {
    let server = MockServer::start().await;
    mount_flip_mocks(&server, COMPLETED_RUN_PAGE.to_string()).await;
    let record_path =
        std::env::temp_dir().join(format!("doneyet-replay-ok-{}.jsonl", std::process::id()));
    let record_arg = record_path.to_string_lossy().to_string();
    let watch = doneyet()
        .args([
            "watch",
            "acme/api",
            "--interval",
            "1",
            "--record",
            &record_arg,
            "--api-base",
            &server.uri(),
        ])
        .output()
        .expect("record a watch");
    assert_eq!(watch.status.code(), Some(0), "{watch:?}");
    assert!(record_path.exists(), "recording file must exist");

    let replay = doneyet()
        .args(["replay", &record_arg, "--no-color"])
        .output()
        .expect("replay the recording");
    std::fs::remove_file(&record_path).ok();
    assert_eq!(replay.status.code(), Some(0), "{replay:?}");
    let stdout = String::from_utf8_lossy(&replay.stdout);
    assert!(stdout.contains("in_progress"), "{stdout}");
    assert!(stdout.contains("success"), "{stdout}");
}

#[tokio::test(flavor = "multi_thread")]
async fn replay_failure_recording_exits_one() {
    let server = MockServer::start().await;
    mount_flip_mocks(&server, COMPLETED_RUN_PAGE.replace("success", "failure")).await;
    let record_path =
        std::env::temp_dir().join(format!("doneyet-replay-fail-{}.jsonl", std::process::id()));
    let record_arg = record_path.to_string_lossy().to_string();
    let watch = doneyet()
        .args([
            "watch",
            "acme/api",
            "--interval",
            "1",
            "--record",
            &record_arg,
            "--api-base",
            &server.uri(),
        ])
        .output()
        .expect("record a failing watch");
    assert_eq!(watch.status.code(), Some(1), "{watch:?}");

    let replay = doneyet()
        .args(["replay", &record_arg, "--no-color"])
        .output()
        .expect("replay the failure");
    std::fs::remove_file(&record_path).ok();
    assert_eq!(replay.status.code(), Some(1), "{replay:?}");
    let stdout = String::from_utf8_lossy(&replay.stdout);
    assert!(stdout.contains("failure"), "{stdout}");
}

#[tokio::test(flavor = "multi_thread")]
async fn replay_malformed_file_errors_with_exit_four() {
    let path =
        std::env::temp_dir().join(format!("doneyet-replay-bad-{}.jsonl", std::process::id()));
    std::fs::write(&path, "definitely not jsonl\n").expect("write bad recording");
    let output = doneyet()
        .args(["replay", &path.to_string_lossy(), "--no-color"])
        .output()
        .expect("run replay");
    std::fs::remove_file(&path).ok();
    assert_eq!(output.status.code(), Some(4), "{output:?}");
}

#[tokio::test(flavor = "multi_thread")]
async fn bad_token_reports_auth_error_with_exit_four() {
    let server = MockServer::start().await;
    Mock::given(method("GET"))
        .and(path("/repos/acme/api/actions/runs"))
        .respond_with(
            ResponseTemplate::new(401).set_body_string(r#"{"message": "Bad credentials"}"#),
        )
        .expect(1..)
        .mount(&server)
        .await;
    let output = doneyet()
        .env("DONEYET_TOKEN", "definitely-broken")
        .args(["runs", "acme/api", "--api-base", &server.uri()])
        .output()
        .expect("run binary");
    assert_eq!(output.status.code(), Some(4), "{output:?}");
}

const FAILED_RUN_JOBS: &str = r#"{"total_count":1,"jobs":[{"id":399444496,"run_id":2841,"status":"completed","conclusion":"failure","name":"test (macos-latest)","started_at":"2026-09-21T10:00:02Z","completed_at":"2026-09-21T10:01:04Z","runner_name":null,"labels":["macos-latest"],"steps":[{"name":"Run cargo test","number":2,"status":"completed","conclusion":"failure","started_at":"2026-09-21T10:00:06Z","completed_at":"2026-09-21T10:00:20Z"}]}]}"#;

#[tokio::test(flavor = "multi_thread")]
async fn run_shows_annotations_and_log_tail_for_failures() {
    let server = MockServer::start().await;
    let failed_run = doneyet_contract::fixtures::RUN.replace("success", "failure");
    Mock::given(method("GET"))
        .and(path("/repos/acme/api/actions/runs/2841"))
        .respond_with(ResponseTemplate::new(200).set_body_string(failed_run))
        .expect(1..)
        .mount(&server)
        .await;
    Mock::given(method("GET"))
        .and(path("/repos/acme/api/actions/runs/2841/jobs"))
        .respond_with(ResponseTemplate::new(200).set_body_string(FAILED_RUN_JOBS))
        .expect(1..)
        .mount(&server)
        .await;
    Mock::given(method("GET"))
        .and(path("/repos/acme/api/check-runs/399444496/annotations"))
        .respond_with(
            ResponseTemplate::new(200).set_body_string(doneyet_contract::fixtures::ANNOTATIONS),
        )
        .expect(1)
        .mount(&server)
        .await;
    let log_body = "2026-09-21T10:00:06Z cargo test\n2026-09-21T10:00:19Z thread panicked\n2026-09-21T10:00:20Z error: test failed\n";
    Mock::given(method("GET"))
        .and(path("/repos/acme/api/actions/jobs/399444496/logs"))
        .respond_with(ResponseTemplate::new(200).set_body_string(log_body))
        .expect(1)
        .mount(&server)
        .await;

    let output = doneyet()
        .args([
            "run",
            "2841",
            "--repo",
            "acme/api",
            "--logs-failed",
            "2",
            "--api-base",
            &server.uri(),
        ])
        .output()
        .expect("run binary");
    assert_eq!(output.status.code(), Some(1), "{output:?}");
    let stdout = String::from_utf8_lossy(&output.stdout);
    assert!(
        stdout.contains("src/lib.rs:42"),
        "annotation inline: {stdout}"
    );
    assert!(
        stdout.contains("unused variable"),
        "annotation message: {stdout}"
    );
    assert!(
        stdout.contains("logs: test (macos-latest)"),
        "log header: {stdout}"
    );
    assert!(
        stdout.contains("error: test failed"),
        "log tail shown: {stdout}"
    );
    assert!(
        !stdout.contains("cargo test\n2026"),
        "only the requested tail is printed: {stdout}"
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn run_without_logs_flag_shows_annotations_but_no_logs() {
    let server = MockServer::start().await;
    let failed_run = doneyet_contract::fixtures::RUN.replace("success", "failure");
    Mock::given(method("GET"))
        .and(path("/repos/acme/api/actions/runs/2841"))
        .respond_with(ResponseTemplate::new(200).set_body_string(failed_run))
        .expect(1)
        .mount(&server)
        .await;
    Mock::given(method("GET"))
        .and(path("/repos/acme/api/actions/runs/2841/jobs"))
        .respond_with(ResponseTemplate::new(200).set_body_string(FAILED_RUN_JOBS))
        .expect(1)
        .mount(&server)
        .await;
    Mock::given(method("GET"))
        .and(path("/repos/acme/api/check-runs/399444496/annotations"))
        .respond_with(
            ResponseTemplate::new(200).set_body_string(doneyet_contract::fixtures::ANNOTATIONS),
        )
        .expect(1)
        .mount(&server)
        .await;
    let output = doneyet()
        .args([
            "run",
            "2841",
            "--repo",
            "acme/api",
            "--api-base",
            &server.uri(),
        ])
        .output()
        .expect("run binary");
    assert_eq!(output.status.code(), Some(1), "{output:?}");
    let stdout = String::from_utf8_lossy(&output.stdout);
    assert!(stdout.contains("src/lib.rs:42"), "{stdout}");
    assert!(
        !stdout.contains("── logs:"),
        "no log section without the flag: {stdout}"
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn watch_notify_fires_desktop_notification_on_completion() {
    use std::os::unix::fs::PermissionsExt;

    let dir = std::env::temp_dir().join(format!("doneyet-notify-{}", std::process::id()));
    std::fs::create_dir_all(&dir).expect("create fake bin dir");
    let marker = dir.join("marker");
    let script = dir.join("notify-send");
    std::fs::write(
        &script,
        format!("#!/bin/sh\necho \"$@\" >> {}\n", marker.display()),
    )
    .expect("write fake notify-send");
    std::fs::set_permissions(&script, std::fs::Permissions::from_mode(0o755))
        .expect("make fake executable");

    let server = MockServer::start().await;
    Mock::given(method("GET"))
        .and(path("/repos/acme/api/actions/runs"))
        .respond_with(ResponseTemplate::new(200).set_body_string(COMPLETED_RUN_PAGE))
        .expect(1..)
        .mount(&server)
        .await;
    Mock::given(method("GET"))
        .and(path("/repos/acme/api/actions/runs/2841/jobs"))
        .respond_with(ResponseTemplate::new(200).set_body_string(EMPTY_JOBS))
        .expect(1..)
        .mount(&server)
        .await;
    let path = std::env::var("PATH").unwrap_or_default();
    let output = doneyet()
        .args(["watch", "acme/api", "--notify", "--api-base", &server.uri()])
        .env("PATH", format!("{}:{path}", dir.display()))
        .timeout(Duration::from_secs(30))
        .output()
        .expect("run binary");
    assert_eq!(output.status.code(), Some(0), "{output:?}");
    let called = std::fs::read_to_string(&marker).expect("notify-send was invoked");
    assert!(called.contains("doneyet"), "{called}");
    assert!(called.contains("succeeded"), "{called}");
    let _ = std::fs::remove_dir_all(&dir);
}

#[tokio::test(flavor = "multi_thread")]
async fn watch_run_id_follows_that_specific_run() {
    let server = MockServer::start().await;
    Mock::given(method("GET"))
        .and(path("/repos/acme/api/actions/runs/2841"))
        .respond_with(ResponseTemplate::new(200).set_body_string(doneyet_contract::fixtures::RUN))
        .expect(1)
        .mount(&server)
        .await;
    Mock::given(method("GET"))
        .and(path("/repos/acme/api/actions/runs/2841/jobs"))
        .respond_with(ResponseTemplate::new(200).set_body_string(EMPTY_JOBS))
        .expect(1..)
        .mount(&server)
        .await;
    let output = doneyet()
        .args([
            "watch",
            "acme/api",
            "--run-id",
            "2841",
            "--api-base",
            &server.uri(),
        ])
        .timeout(Duration::from_secs(30))
        .output()
        .expect("run binary");
    assert_eq!(output.status.code(), Some(0), "{output:?}");
    let stdout = String::from_utf8_lossy(&output.stdout);
    assert!(stdout.contains("#2841"), "{stdout}");
}

fn run_json(id: u64, status: &str, conclusion: Option<&str>) -> String {
    format!(
        r#"{{"id":{id},"run_number":{id},"name":"wf{id}.yml","display_title":"build & test","head_branch":"main","head_sha":"deadbeef","event":"push","status":"{status}","conclusion":{},"actor":{{"login":"jonas"}},"html_url":"https://github.com/acme/api/actions/runs/{id}","created_at":"2026-09-21T10:00:00Z","run_started_at":"2026-09-21T10:00:01Z","updated_at":"2026-09-21T10:03:00Z"}}"#,
        conclusion
            .map(|c| format!("\"{c}\""))
            .unwrap_or_else(|| "null".to_string())
    )
}

fn runs_page_json(runs: &[String]) -> String {
    format!(
        r#"{{"total_count":{},"workflow_runs":[{}]}}"#,
        runs.len(),
        runs.join(",")
    )
}

#[tokio::test(flavor = "multi_thread")]
async fn watch_commit_follows_all_workflows_and_exits_worst() {
    let active = runs_page_json(&[
        run_json(2841, "in_progress", None),
        run_json(2842, "in_progress", None),
    ]);
    let finished = runs_page_json(&[
        run_json(2841, "completed", Some("success")),
        run_json(2842, "completed", Some("failure")),
    ]);
    let server = MockServer::start().await;
    Mock::given(method("GET"))
        .and(path("/repos/acme/api/actions/runs"))
        .and(wiremock::matchers::query_param("head_sha", "deadbeef"))
        .respond_with(ResponseTemplate::new(200).set_body_string(active))
        .up_to_n_times(1)
        .expect(1)
        .mount(&server)
        .await;
    Mock::given(method("GET"))
        .and(path("/repos/acme/api/actions/runs"))
        .and(wiremock::matchers::query_param("head_sha", "deadbeef"))
        .respond_with(ResponseTemplate::new(200).set_body_string(finished))
        .expect(1..)
        .mount(&server)
        .await;
    let output = doneyet()
        .args([
            "watch",
            "acme/api",
            "--commit",
            "deadbeef",
            "--interval",
            "1",
            "--api-base",
            &server.uri(),
        ])
        .timeout(Duration::from_secs(30))
        .output()
        .expect("run binary");
    assert_eq!(output.status.code(), Some(1), "{output:?}");
    let stdout = String::from_utf8_lossy(&output.stdout);
    assert!(stdout.contains("#2841"), "{stdout}");
    assert!(stdout.contains("#2842"), "{stdout}");
    assert!(stdout.contains("failure"), "{stdout}");
}

fn hook_marker(name: &str) -> std::path::PathBuf {
    let path = std::env::temp_dir().join(format!("doneyet-hook-{name}-{}", std::process::id()));
    let _ = std::fs::remove_file(&path);
    path
}

#[tokio::test(flavor = "multi_thread")]
async fn watch_on_success_hook_runs_when_run_passes() {
    let server = MockServer::start().await;
    mount_flip_mocks(&server, COMPLETED_RUN_PAGE.to_string()).await;
    let marker = hook_marker("on-success");
    let hook = format!("echo ok >> {}", marker.display());
    let output = doneyet()
        .args([
            "watch",
            "acme/api",
            "--interval",
            "1",
            "--on-success",
            &hook,
            "--api-base",
            &server.uri(),
        ])
        .timeout(Duration::from_secs(30))
        .output()
        .expect("run binary");
    assert_eq!(output.status.code(), Some(0), "{output:?}");
    let contents = std::fs::read_to_string(&marker).expect("success hook must write the marker");
    assert_eq!(contents.trim(), "ok", "{contents}");
    let _ = std::fs::remove_file(&marker);
}

#[tokio::test(flavor = "multi_thread")]
async fn watch_on_failure_hook_runs_when_run_fails_and_not_success() {
    let server = MockServer::start().await;
    mount_flip_mocks(&server, COMPLETED_RUN_PAGE.replace("success", "failure")).await;
    let marker_ok = hook_marker("both-success");
    let marker_fail = hook_marker("both-failure");
    let hook_ok = format!("echo yes >> {}", marker_ok.display());
    let hook_fail = format!("echo no >> {}", marker_fail.display());
    let output = doneyet()
        .args([
            "watch",
            "acme/api",
            "--interval",
            "1",
            "--on-success",
            &hook_ok,
            "--on-failure",
            &hook_fail,
            "--api-base",
            &server.uri(),
        ])
        .timeout(Duration::from_secs(30))
        .output()
        .expect("run binary");
    assert_eq!(output.status.code(), Some(1), "{output:?}");
    let contents = std::fs::read_to_string(&marker_fail).expect("failure hook must write markerB");
    assert_eq!(contents.trim(), "no", "{contents}");
    assert!(
        !marker_ok.exists(),
        "success hook must not run on a failed run"
    );
    let _ = std::fs::remove_file(&marker_fail);
}

#[tokio::test(flavor = "multi_thread")]
async fn watch_hook_failure_does_not_change_exit_code() {
    let server = MockServer::start().await;
    mount_flip_mocks(&server, COMPLETED_RUN_PAGE.to_string()).await;
    let output = doneyet()
        .args([
            "watch",
            "acme/api",
            "--interval",
            "1",
            "--on-success",
            "false",
            "--api-base",
            &server.uri(),
        ])
        .timeout(Duration::from_secs(30))
        .output()
        .expect("run binary");
    assert_eq!(output.status.code(), Some(0), "{output:?}");
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(stderr.contains("hook failed"), "{stderr}");
}

#[tokio::test(flavor = "multi_thread")]
async fn watch_hooks_do_not_run_on_timeout() {
    let server = MockServer::start().await;
    Mock::given(method("GET"))
        .and(path("/repos/acme/api/actions/runs"))
        .respond_with(ResponseTemplate::new(200).set_body_string(ACTIVE_RUN_PAGE))
        .expect(1..)
        .mount(&server)
        .await;
    Mock::given(method("GET"))
        .and(path("/repos/acme/api/actions/runs/2841/jobs"))
        .respond_with(ResponseTemplate::new(200).set_body_string(EMPTY_JOBS))
        .expect(1..)
        .mount(&server)
        .await;
    let marker = hook_marker("timeout");
    let hook = format!("touch {}", marker.display());
    let output = doneyet()
        .args([
            "watch",
            "acme/api",
            "--timeout",
            "1",
            "--interval",
            "1",
            "--on-success",
            &hook,
            "--api-base",
            &server.uri(),
        ])
        .timeout(Duration::from_secs(30))
        .output()
        .expect("run binary");
    assert_eq!(output.status.code(), Some(2), "{output:?}");
    assert!(!marker.exists(), "hooks must not run on --timeout");
}

#[tokio::test(flavor = "multi_thread")]
async fn rerun_requests_rerun_and_exits_zero() {
    let server = MockServer::start().await;
    Mock::given(method("POST"))
        .and(path("/repos/acme/api/actions/runs/2841/rerun"))
        .respond_with(ResponseTemplate::new(201))
        .expect(1)
        .mount(&server)
        .await;
    let output = doneyet()
        .args([
            "rerun",
            "2841",
            "--repo",
            "acme/api",
            "--api-base",
            &server.uri(),
        ])
        .output()
        .expect("run binary");
    assert_eq!(output.status.code(), Some(0), "{output:?}");
    let stdout = String::from_utf8_lossy(&output.stdout);
    assert!(
        stdout.contains("doneyet: rerun queued for run 2841"),
        "{stdout}"
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn rerun_failed_only_hits_failed_jobs_endpoint() {
    let server = MockServer::start().await;
    Mock::given(method("POST"))
        .and(path("/repos/acme/api/actions/runs/2841/rerun-failed-jobs"))
        .respond_with(ResponseTemplate::new(201))
        .expect(1)
        .mount(&server)
        .await;
    let output = doneyet()
        .args([
            "rerun",
            "2841",
            "--failed-only",
            "--repo",
            "acme/api",
            "--api-base",
            &server.uri(),
        ])
        .output()
        .expect("run binary");
    assert_eq!(output.status.code(), Some(0), "{output:?}");
    let stdout = String::from_utf8_lossy(&output.stdout);
    assert!(
        stdout.contains("doneyet: rerun queued for run 2841"),
        "{stdout}"
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn cancel_requests_cancel_and_exits_zero() {
    let server = MockServer::start().await;
    Mock::given(method("POST"))
        .and(path("/repos/acme/api/actions/runs/2841/cancel"))
        .respond_with(ResponseTemplate::new(202))
        .expect(1)
        .mount(&server)
        .await;
    let output = doneyet()
        .args([
            "cancel",
            "2841",
            "--repo",
            "acme/api",
            "--api-base",
            &server.uri(),
        ])
        .output()
        .expect("run binary");
    assert_eq!(output.status.code(), Some(0), "{output:?}");
    let stdout = String::from_utf8_lossy(&output.stdout);
    assert!(
        stdout.contains("doneyet: cancel requested for run 2841"),
        "{stdout}"
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn rerun_api_error_exits_four() {
    let server = MockServer::start().await;
    Mock::given(method("POST"))
        .and(path("/repos/acme/api/actions/runs/2841/rerun"))
        .respond_with(ResponseTemplate::new(404))
        .expect(1)
        .mount(&server)
        .await;
    let output = doneyet()
        .args([
            "rerun",
            "2841",
            "--repo",
            "acme/api",
            "--api-base",
            &server.uri(),
        ])
        .output()
        .expect("run binary");
    assert_eq!(output.status.code(), Some(4), "{output:?}");
}

#[tokio::test(flavor = "multi_thread")]
async fn watch_pr_resolves_head_sha_and_follows_runs() {
    let finished = runs_page_json(&[run_json(2841, "completed", Some("success"))]);
    let server = MockServer::start().await;
    Mock::given(method("GET"))
        .and(path("/repos/acme/api/pulls/7"))
        .respond_with(
            ResponseTemplate::new(200).set_body_string(r#"{"number":7,"head":{"sha":"deadbeef"}}"#),
        )
        .expect(1)
        .mount(&server)
        .await;
    Mock::given(method("GET"))
        .and(path("/repos/acme/api/actions/runs"))
        .and(wiremock::matchers::query_param("head_sha", "deadbeef"))
        .respond_with(ResponseTemplate::new(200).set_body_string(finished))
        .expect(1..)
        .mount(&server)
        .await;
    let output = doneyet()
        .args([
            "watch",
            "acme/api",
            "--pr",
            "7",
            "--interval",
            "1",
            "--api-base",
            &server.uri(),
        ])
        .timeout(Duration::from_secs(30))
        .output()
        .expect("run binary");
    assert_eq!(output.status.code(), Some(0), "{output:?}");
    let stdout = String::from_utf8_lossy(&output.stdout);
    assert!(stdout.contains("#2841"), "{stdout}");
    assert!(
        stdout.contains("all runs for deadbeef finished"),
        "{stdout}"
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn runs_in_a_github_checkout_uses_its_repo_and_branch() {
    let dir = std::env::temp_dir().join(format!("doneyet-cli-checkout-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).expect("scratch");
    for args in [
        vec!["init", "-q", "-b", "feat/x"],
        vec!["remote", "add", "origin", "git@github.com:acme/api.git"],
        vec![
            "-c",
            "user.name=t",
            "-c",
            "user.email=t@t",
            "commit",
            "-q",
            "--allow-empty",
            "-m",
            "start",
        ],
    ] {
        let status = std::process::Command::new("git")
            .args(&args)
            .current_dir(&dir)
            .status()
            .expect("git");
        assert!(status.success(), "git {args:?}");
    }
    let server = MockServer::start().await;
    Mock::given(method("GET"))
        .and(path("/repos/acme/api/actions/runs"))
        .and(wiremock::matchers::query_param("branch", "feat/x"))
        .respond_with(
            ResponseTemplate::new(200).set_body_string(doneyet_contract::fixtures::RUNS_PAGE),
        )
        .expect(1..)
        .mount(&server)
        .await;
    let output = doneyet()
        .current_dir(&dir)
        .args(["runs", "--provider", "github", "--api-base", &server.uri()])
        .output()
        .expect("run binary");
    assert!(output.status.success(), "{output:?}");
}

async fn record_a_watch(name: &str) -> std::path::PathBuf {
    let server = MockServer::start().await;
    mount_flip_mocks(&server, COMPLETED_RUN_PAGE.to_string()).await;
    let record_path =
        std::env::temp_dir().join(format!("doneyet-{name}-{}.jsonl", std::process::id()));
    let watch = doneyet()
        .args(["watch", "acme/api", "--interval", "1", "--record"])
        .arg(&record_path)
        .args(["--api-base", &server.uri()])
        .output()
        .expect("record a watch");
    assert_eq!(watch.status.code(), Some(0), "{watch:?}");
    record_path
}

#[tokio::test(flavor = "multi_thread")]
async fn replay_realtime_keeps_the_exit_code() {
    let record_path = record_a_watch("replay-realtime").await;
    let replay = doneyet()
        .args(["replay", "--realtime", "--no-color"])
        .arg(&record_path)
        .timeout(Duration::from_secs(30))
        .output()
        .expect("replay in realtime");
    std::fs::remove_file(&record_path).ok();
    assert_eq!(replay.status.code(), Some(0), "{replay:?}");
    let stdout = String::from_utf8_lossy(&replay.stdout);
    assert!(stdout.contains("in_progress"), "{stdout}");
    assert!(stdout.contains("success"), "{stdout}");
}

#[tokio::test(flavor = "multi_thread")]
async fn replay_of_a_cut_off_recording_says_so_and_exits_zero() {
    let record_path = record_a_watch("replay-cut").await;
    let recorded = std::fs::read_to_string(&record_path).expect("recording");
    let cut: String = recorded
        .lines()
        .filter(|line| !line.contains("\"kind\":\"finish\""))
        .map(|line| format!("{line}\n"))
        .collect();
    std::fs::write(&record_path, cut).expect("cut the recording");
    let replay = doneyet()
        .args(["replay", "--no-color"])
        .arg(&record_path)
        .output()
        .expect("replay");
    std::fs::remove_file(&record_path).ok();
    assert_eq!(replay.status.code(), Some(0), "{replay:?}");
    let stderr = String::from_utf8_lossy(&replay.stderr);
    assert!(stderr.contains("no finish record"), "{stderr}");
    assert!(String::from_utf8_lossy(&replay.stdout).contains("in_progress"));
}

#[test]
fn replay_of_an_empty_file_errors_with_exit_four() {
    let path =
        std::env::temp_dir().join(format!("doneyet-replay-empty-{}.jsonl", std::process::id()));
    std::fs::write(&path, "").expect("write empty recording");
    let output = doneyet()
        .args(["replay", "--no-color"])
        .arg(&path)
        .output()
        .expect("run replay");
    std::fs::remove_file(&path).ok();
    assert_eq!(output.status.code(), Some(4), "{output:?}");
    assert!(
        String::from_utf8_lossy(&output.stderr).contains("no records"),
        "{output:?}"
    );
}

#[test]
fn watch_format_json_cannot_be_recorded() {
    let output = doneyet()
        .args([
            "watch",
            "acme/api",
            "--format",
            "json",
            "--record",
            "run.jsonl",
            "--api-base",
            "http://127.0.0.1:9",
        ])
        .output()
        .expect("run binary");
    assert_eq!(output.status.code(), Some(4), "{output:?}");
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(stderr.contains("--record"), "{stderr}");
}

#[tokio::test(flavor = "multi_thread")]
async fn watch_record_into_a_missing_directory_errors_with_exit_four() {
    let server = MockServer::start().await;
    Mock::given(method("GET"))
        .and(path("/repos/acme/api/actions/runs"))
        .respond_with(ResponseTemplate::new(200).set_body_string(ACTIVE_RUN_PAGE))
        .mount(&server)
        .await;
    Mock::given(method("GET"))
        .and(path("/repos/acme/api/actions/runs/2841/jobs"))
        .respond_with(ResponseTemplate::new(200).set_body_string(EMPTY_JOBS))
        .mount(&server)
        .await;
    let record_path = std::env::temp_dir()
        .join(format!("doneyet-no-such-dir-{}", std::process::id()))
        .join("run.jsonl");
    let output = doneyet()
        .args(["watch", "acme/api", "--interval", "1", "--record"])
        .arg(&record_path)
        .args(["--api-base", &server.uri()])
        .output()
        .expect("run binary");
    assert_eq!(output.status.code(), Some(4), "{output:?}");
    assert!(!record_path.exists());
}

#[tokio::test(flavor = "multi_thread")]
async fn dash_branch_filters_by_branch() {
    let server = MockServer::start().await;
    Mock::given(method("GET"))
        .and(path("/repos/acme/api/actions/runs"))
        .and(wiremock::matchers::query_param("branch", "release"))
        .respond_with(ResponseTemplate::new(200).set_body_string(ACTIVE_RUN_PAGE))
        .expect(1..)
        .mount(&server)
        .await;
    let output = doneyet()
        .args([
            "dash",
            "acme/api",
            "--branch",
            "release",
            "--json",
            "--timeout",
            "1",
            "--interval",
            "1",
            "--api-base",
            &server.uri(),
        ])
        .timeout(Duration::from_secs(30))
        .output()
        .expect("run binary");
    assert_eq!(output.status.code(), Some(2), "{output:?}");
    assert!(String::from_utf8_lossy(&output.stdout).contains("\"kind\":\"page\""));
}

#[tokio::test(flavor = "multi_thread")]
async fn run_of_an_unfinished_run_exits_zero() {
    let server = MockServer::start().await;
    let active_run = doneyet_contract::fixtures::RUN
        .replace("\"completed\"", "\"in_progress\"")
        .replace("\"success\"", "null");
    Mock::given(method("GET"))
        .and(path("/repos/acme/api/actions/runs/2841"))
        .respond_with(ResponseTemplate::new(200).set_body_string(active_run))
        .expect(1)
        .mount(&server)
        .await;
    Mock::given(method("GET"))
        .and(path("/repos/acme/api/actions/runs/2841/jobs"))
        .respond_with(ResponseTemplate::new(200).set_body_string(EMPTY_JOBS))
        .expect(1)
        .mount(&server)
        .await;
    let output = doneyet()
        .args([
            "run",
            "2841",
            "--repo",
            "acme/api",
            "--no-color",
            "--api-base",
            &server.uri(),
        ])
        .output()
        .expect("run binary");
    assert_eq!(output.status.code(), Some(0), "{output:?}");
    assert!(String::from_utf8_lossy(&output.stdout).contains("in_progress"));
}

#[tokio::test(flavor = "multi_thread")]
async fn run_logs_failed_says_when_logs_are_unavailable() {
    let server = MockServer::start().await;
    let failed_run = doneyet_contract::fixtures::RUN.replace("success", "failure");
    Mock::given(method("GET"))
        .and(path("/repos/acme/api/actions/runs/2841"))
        .respond_with(ResponseTemplate::new(200).set_body_string(failed_run))
        .mount(&server)
        .await;
    Mock::given(method("GET"))
        .and(path("/repos/acme/api/actions/runs/2841/jobs"))
        .respond_with(ResponseTemplate::new(200).set_body_string(FAILED_RUN_JOBS))
        .mount(&server)
        .await;
    Mock::given(method("GET"))
        .and(path("/repos/acme/api/check-runs/399444496/annotations"))
        .respond_with(ResponseTemplate::new(200).set_body_string("[]"))
        .mount(&server)
        .await;
    Mock::given(method("GET"))
        .and(path("/repos/acme/api/actions/jobs/399444496/logs"))
        .respond_with(ResponseTemplate::new(410).set_body_string(r#"{"message":"Gone"}"#))
        .expect(1..)
        .mount(&server)
        .await;
    let output = doneyet()
        .args([
            "run",
            "2841",
            "--repo",
            "acme/api",
            "--logs-failed",
            "5",
            "--api-base",
            &server.uri(),
        ])
        .output()
        .expect("run binary");
    assert_eq!(output.status.code(), Some(1), "{output:?}");
    let stdout = String::from_utf8_lossy(&output.stdout);
    assert!(stdout.contains("logs: test (macos-latest)"), "{stdout}");
    assert!(stdout.contains("(logs unavailable"), "{stdout}");
}

#[cfg(unix)]
async fn interrupted_exit_code(server: &MockServer, args: &[&str]) -> Option<i32> {
    let mut child = std::process::Command::new(assert_cmd::cargo::cargo_bin("doneyet"))
        .args(args)
        .args(["--api-base", &server.uri()])
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .spawn()
        .expect("spawn doneyet");
    let deadline = std::time::Instant::now() + Duration::from_secs(20);
    while server.received_requests().await.unwrap_or_default().len() < 2 {
        assert!(std::time::Instant::now() < deadline, "doneyet never polled");
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    let sent = std::process::Command::new("kill")
        .args(["-INT", &child.id().to_string()])
        .status()
        .expect("kill");
    assert!(sent.success());
    let deadline = std::time::Instant::now() + Duration::from_secs(20);
    loop {
        if let Some(status) = child.try_wait().expect("wait") {
            return status.code();
        }
        if std::time::Instant::now() > deadline {
            let _ = child.kill();
            panic!("doneyet ignored ctrl-c");
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
}

#[cfg(unix)]
#[tokio::test(flavor = "multi_thread")]
async fn ctrl_c_interrupts_watch_with_exit_130() {
    let server = MockServer::start().await;
    Mock::given(method("GET"))
        .and(path("/repos/acme/api/actions/runs"))
        .respond_with(ResponseTemplate::new(200).set_body_string(ACTIVE_RUN_PAGE))
        .mount(&server)
        .await;
    Mock::given(method("GET"))
        .and(path("/repos/acme/api/actions/runs/2841/jobs"))
        .respond_with(ResponseTemplate::new(200).set_body_string(EMPTY_JOBS))
        .mount(&server)
        .await;
    let code = interrupted_exit_code(&server, &["watch", "acme/api", "--interval", "1"]).await;
    assert_eq!(code, Some(130));
}

#[cfg(unix)]
#[tokio::test(flavor = "multi_thread")]
async fn ctrl_c_interrupts_dash_with_exit_130() {
    let server = MockServer::start().await;
    Mock::given(method("GET"))
        .and(path("/repos/acme/api/actions/runs"))
        .respond_with(ResponseTemplate::new(200).set_body_string(ACTIVE_RUN_PAGE))
        .mount(&server)
        .await;
    let code = interrupted_exit_code(&server, &["dash", "acme/api", "--interval", "1"]).await;
    assert_eq!(code, Some(130));
}

#[tokio::test(flavor = "multi_thread")]
async fn hook_that_cannot_start_is_reported_and_keeps_the_exit_code() {
    let server = MockServer::start().await;
    mount_flip_mocks(&server, COMPLETED_RUN_PAGE.to_string()).await;
    let output = doneyet()
        .env("PATH", "")
        .args([
            "watch",
            "acme/api",
            "--interval",
            "1",
            "--on-success",
            "true",
            "--api-base",
            &server.uri(),
        ])
        .timeout(Duration::from_secs(30))
        .output()
        .expect("run binary");
    assert_eq!(output.status.code(), Some(0), "{output:?}");
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(stderr.contains("doneyet: hook failed (true:"), "{stderr}");
    assert!(
        !stderr.contains("exit status"),
        "sh never started: {stderr}"
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn run_with_an_unreadable_workflow_file_still_shows_jobs() {
    let server = MockServer::start().await;
    Mock::given(method("GET"))
        .and(path("/repos/acme/api/actions/runs/2841"))
        .respond_with(ResponseTemplate::new(200).set_body_string(doneyet_contract::fixtures::RUN))
        .mount(&server)
        .await;
    Mock::given(method("GET"))
        .and(path("/repos/acme/api/actions/runs/2841/jobs"))
        .respond_with(ResponseTemplate::new(200).set_body_string(doneyet_contract::fixtures::JOBS))
        .mount(&server)
        .await;
    Mock::given(method("GET"))
        .and(path("/repos/acme/api/contents/.github/workflows/ci.yml"))
        .respond_with(ResponseTemplate::new(200).set_body_string("jobs: [unclosed"))
        .expect(1)
        .mount(&server)
        .await;
    let output = doneyet()
        .args([
            "run",
            "2841",
            "--repo",
            "acme/api",
            "--api-base",
            &server.uri(),
        ])
        .output()
        .expect("run binary");
    assert_eq!(output.status.code(), Some(0), "{output:?}");
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(
        stderr.contains("job graph unavailable") && stderr.contains("ci.yml"),
        "{stderr}"
    );
    let stdout = String::from_utf8_lossy(&output.stdout);
    assert!(stdout.contains("#2841"), "{stdout}");
}

#[test]
fn runs_without_api_base_talks_to_the_public_github_api() {
    let home = std::env::temp_dir().join(format!("doneyet-home-default-{}", std::process::id()));
    let output = doneyet()
        .env("HOME", &home)
        .env("DONEYET_CONFIG", home.join("missing.toml"))
        .env("HTTPS_PROXY", "http://127.0.0.1:1")
        .env("https_proxy", "http://127.0.0.1:1")
        .env("ALL_PROXY", "http://127.0.0.1:1")
        .env_remove("NO_PROXY")
        .env_remove("no_proxy")
        .args(["runs", "acme/api", "--token", "t"])
        .timeout(Duration::from_secs(30))
        .output()
        .expect("run binary");
    assert_eq!(output.status.code(), Some(4), "{output:?}");
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(
        stderr.contains("https://api.github.com/repos/acme/api/actions/runs"),
        "{stderr}"
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn a_missing_theme_file_is_an_error_naming_it() {
    let server = MockServer::start().await;
    Mock::given(method("GET"))
        .and(path("/repos/acme/api/actions/runs"))
        .respond_with(ResponseTemplate::new(200).set_body_string(ACTIVE_RUN_PAGE))
        .mount(&server)
        .await;
    let output = doneyet()
        .args([
            "runs",
            "acme/api",
            "--theme",
            "/nonexistent/doneyet-theme.json",
            "--api-base",
            &server.uri(),
        ])
        .output()
        .expect("run binary");
    assert_eq!(output.status.code(), Some(4), "{output:?}");
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(
        stderr.contains("/nonexistent/doneyet-theme.json"),
        "{stderr}"
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn dash_fails_when_its_output_goes_away() {
    let server = MockServer::start().await;
    Mock::given(method("GET"))
        .and(path("/repos/acme/api/actions/runs"))
        .respond_with(ResponseTemplate::new(200).set_body_string(ACTIVE_RUN_PAGE))
        .mount(&server)
        .await;
    let mut child = std::process::Command::new(assert_cmd::cargo::cargo_bin("doneyet"))
        .args([
            "dash",
            "acme/api",
            "--interval",
            "600",
            "--no-color",
            "--api-base",
            &server.uri(),
        ])
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::piped())
        .spawn()
        .expect("spawn doneyet");
    drop(child.stdout.take());
    let deadline = std::time::Instant::now() + Duration::from_secs(20);
    let status = loop {
        if let Some(status) = child.try_wait().expect("wait") {
            break status;
        }
        if std::time::Instant::now() >= deadline {
            let _ = child.kill();
            panic!("dash kept running without anywhere to draw");
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    };
    assert_eq!(status.code(), Some(4), "renderer failure is fatal");
}

#[tokio::test(flavor = "multi_thread")]
async fn watch_logs_on_github_wait_for_a_running_job_to_finish() {
    let job = |status: &str, conclusion: &str| {
        format!(
            r#"{{"total_count":1,"jobs":[{{"id":7,"run_id":2841,"status":"{status}","conclusion":{conclusion},"name":"build","started_at":"2026-09-21T10:00:02Z","completed_at":null,"runner_name":null,"labels":[],"steps":[]}}]}}"#
        )
    };
    let server = MockServer::start().await;
    Mock::given(method("GET"))
        .and(path("/repos/acme/api/actions/runs/2841"))
        .respond_with(ResponseTemplate::new(200).set_body_string(run_json(
            2841,
            "in_progress",
            None,
        )))
        .up_to_n_times(1)
        .with_priority(1)
        .mount(&server)
        .await;
    Mock::given(method("GET"))
        .and(path("/repos/acme/api/actions/runs/2841"))
        .respond_with(ResponseTemplate::new(200).set_body_string(run_json(
            2841,
            "completed",
            Some("success"),
        )))
        .mount(&server)
        .await;
    Mock::given(method("GET"))
        .and(path("/repos/acme/api/actions/runs/2841/jobs"))
        .respond_with(ResponseTemplate::new(200).set_body_string(job("in_progress", "null")))
        .up_to_n_times(1)
        .with_priority(1)
        .mount(&server)
        .await;
    Mock::given(method("GET"))
        .and(path("/repos/acme/api/actions/runs/2841/jobs"))
        .respond_with(ResponseTemplate::new(200).set_body_string(job("completed", "\"success\"")))
        .mount(&server)
        .await;
    Mock::given(method("GET"))
        .and(path("/repos/acme/api/actions/jobs/7/logs"))
        .respond_with(ResponseTemplate::new(404))
        .expect(0)
        .mount(&server)
        .await;
    let output = doneyet()
        .args([
            "watch",
            "acme/api",
            "--run-id",
            "2841",
            "--logs",
            "--no-color",
            "--interval",
            "1",
            "--api-base",
            &server.uri(),
        ])
        .timeout(Duration::from_secs(30))
        .output()
        .expect("run binary");
    assert_eq!(output.status.code(), Some(0), "{output:?}");
    let stdout = String::from_utf8_lossy(&output.stdout);
    assert!(stdout.contains("logs when the job finishes"), "{stdout}");
}
