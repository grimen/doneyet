use std::time::Duration;

use doneyet_contract::fixtures;
use doneyet_core::model::{RepoRef, RunsQuery};
use doneyet_core::ports::{LogSource, ProviderError, RunSource, RunWriteSource};
use doneyet_github::{GithubConfig, GithubProvider, RetryPolicy};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpListener;
use wiremock::matchers::{header, method, path};
use wiremock::{Mock, MockServer, ResponseTemplate};

fn repo() -> RepoRef {
    RepoRef {
        owner: "acme".to_string(),
        name: "api".to_string(),
    }
}

fn provider_at(api_base: String, max_retries: u32) -> GithubProvider {
    GithubProvider::new(
        repo(),
        GithubConfig {
            api_base,
            token: None,
            retry: RetryPolicy {
                max_retries,
                base_delay: Duration::from_millis(1),
                max_delay: Duration::from_millis(5),
            },
        },
    )
    .expect("provider builds")
}

fn provider(server: &MockServer, max_retries: u32) -> GithubProvider {
    provider_at(server.uri(), max_retries)
}

fn query(limit: u32) -> RunsQuery {
    RunsQuery {
        repo: repo(),
        branch: None,
        head_sha: None,
        event: None,
        limit,
    }
}

async fn closed_port_base() -> String {
    let listener = TcpListener::bind("127.0.0.1:0").await.expect("bind");
    let addr = listener.local_addr().expect("addr");
    drop(listener);
    format!("http://{addr}")
}

async fn truncating_server(truncated_responses: usize, full_body: &'static str) -> String {
    let listener = TcpListener::bind("127.0.0.1:0").await.expect("bind");
    let addr = listener.local_addr().expect("addr");
    tokio::spawn(async move {
        let mut served = 0usize;
        loop {
            let Ok((mut socket, _)) = listener.accept().await else {
                return;
            };
            let mut buf = [0u8; 4096];
            let _ = socket.read(&mut buf).await;
            let response = if served < truncated_responses {
                format!(
                    "HTTP/1.1 200 OK\r\ncontent-length: {}\r\nconnection: close\r\n\r\n{{\"id\"",
                    full_body.len() + 64
                )
            } else {
                format!(
                    "HTTP/1.1 200 OK\r\ncontent-length: {}\r\nconnection: close\r\n\r\n{full_body}",
                    full_body.len()
                )
            };
            served += 1;
            let _ = socket.write_all(response.as_bytes()).await;
            let _ = socket.shutdown().await;
        }
    });
    format!("http://{addr}")
}

async fn mount(server: &MockServer, verb: &str, route: &str, response: ResponseTemplate) {
    Mock::given(method(verb))
        .and(path(route))
        .respond_with(response)
        .mount(server)
        .await;
}

const RUN_PATH: &str = "/repos/acme/api/actions/runs/2841";
const LOGS_PATH: &str = "/repos/acme/api/actions/jobs/1/logs";
const CANCEL_PATH: &str = "/repos/acme/api/actions/runs/2841/cancel";
const RUNS_PATH: &str = "/repos/acme/api/actions/runs";
const JOBS_PATH: &str = "/repos/acme/api/actions/runs/2841/jobs";

#[tokio::test]
async fn get_run_transport_failure_retries_then_surfaces_transport() {
    let provider = provider_at(closed_port_base().await, 1);
    let err = provider.get_run(2841).await.expect_err("nothing listens");
    assert!(matches!(err, ProviderError::Transport(_)), "{err}");
}

#[tokio::test]
async fn job_logs_transport_failure_retries_then_surfaces_transport() {
    let provider = provider_at(closed_port_base().await, 1);
    let err = provider.job_logs(1).await.expect_err("nothing listens");
    assert!(matches!(err, ProviderError::Transport(_)), "{err}");
}

#[tokio::test]
async fn cancel_transport_failure_retries_then_surfaces_transport() {
    let provider = provider_at(closed_port_base().await, 1);
    let err = provider.cancel(2841).await.expect_err("nothing listens");
    assert!(matches!(err, ProviderError::Transport(_)), "{err}");
}

#[tokio::test]
async fn get_run_retries_a_truncated_body_then_succeeds() {
    let base = truncating_server(1, fixtures::RUN).await;
    let provider = provider_at(base, 1);
    let run = provider
        .get_run(2841)
        .await
        .expect("a cut-off body is transient and retried");
    assert_eq!(run.id, 2841);
}

#[tokio::test]
async fn get_run_truncated_body_without_retries_is_transport() {
    let base = truncating_server(usize::MAX, fixtures::RUN).await;
    let provider = provider_at(base, 0);
    let err = provider
        .get_run(2841)
        .await
        .expect_err("body never arrives");
    assert!(matches!(err, ProviderError::Transport(_)), "{err}");
}

#[tokio::test]
async fn job_logs_retries_a_truncated_body_then_succeeds() {
    let logs = "2026-09-21T10:00:06Z Run cargo test\n";
    let base = truncating_server(1, logs).await;
    let provider = provider_at(base, 1);
    let bytes = provider
        .job_logs(1)
        .await
        .expect("a cut-off log download is transient and retried");
    assert_eq!(bytes, logs.as_bytes());
}

#[tokio::test]
async fn job_logs_truncated_body_without_retries_is_transport() {
    let base = truncating_server(usize::MAX, "log line\n").await;
    let provider = provider_at(base, 0);
    let err = provider.job_logs(1).await.expect_err("body never arrives");
    assert!(matches!(err, ProviderError::Transport(_)), "{err}");
}

#[tokio::test]
async fn not_modified_without_a_cached_body_is_a_parse_error() {
    let server = MockServer::start().await;
    mount(&server, "GET", RUN_PATH, ResponseTemplate::new(304)).await;
    let err = provider(&server, 0)
        .get_run(2841)
        .await
        .expect_err("a 304 we never asked for has no body to reuse");
    assert!(matches!(err, ProviderError::Parse(_)), "{err}");
}

#[tokio::test]
async fn get_run_too_many_requests_honours_retry_after() {
    let server = MockServer::start().await;
    mount(
        &server,
        "GET",
        RUN_PATH,
        ResponseTemplate::new(429).append_header("retry-after", "30"),
    )
    .await;
    let err = provider(&server, 2)
        .get_run(2841)
        .await
        .expect_err("rate limited");
    assert!(
        matches!(err, ProviderError::RateLimited { retry_after } if retry_after == Duration::from_secs(30)),
        "{err}"
    );
}

#[tokio::test]
async fn get_run_unexpected_status_is_other_naming_the_status() {
    let server = MockServer::start().await;
    mount(&server, "GET", RUN_PATH, ResponseTemplate::new(410)).await;
    let err = provider(&server, 2)
        .get_run(2841)
        .await
        .expect_err("410 is not a success");
    assert!(
        matches!(&err, ProviderError::Other(message) if message.contains("410")),
        "{err}"
    );
}

#[tokio::test]
async fn get_run_secondary_rate_limit_forbidden_is_rate_limited() {
    let server = MockServer::start().await;
    mount(
        &server,
        "GET",
        RUN_PATH,
        ResponseTemplate::new(403)
            .append_header("retry-after", "45")
            .append_header("x-ratelimit-remaining", "4999")
            .set_body_string(
                r#"{"message":"You have exceeded a secondary rate limit. Please wait a few minutes before you try again."}"#,
            ),
    )
    .await;
    let err = provider(&server, 2)
        .get_run(2841)
        .await
        .expect_err("secondary rate limit");
    assert!(
        matches!(err, ProviderError::RateLimited { retry_after } if retry_after == Duration::from_secs(45)),
        "{err}"
    );
}

#[tokio::test]
async fn job_logs_unauthorized_is_auth() {
    let server = MockServer::start().await;
    mount(&server, "GET", LOGS_PATH, ResponseTemplate::new(401)).await;
    let err = provider(&server, 2)
        .job_logs(1)
        .await
        .expect_err("bad credentials");
    assert!(matches!(err, ProviderError::Auth), "{err}");
}

#[tokio::test]
async fn job_logs_forbidden_with_exhausted_quota_is_rate_limited() {
    let server = MockServer::start().await;
    mount(
        &server,
        "GET",
        LOGS_PATH,
        ResponseTemplate::new(403)
            .append_header("x-ratelimit-remaining", "0")
            .append_header("x-ratelimit-reset", "0")
            .set_body_string(r#"{"message":"API rate limit exceeded"}"#),
    )
    .await;
    let err = provider(&server, 2)
        .job_logs(1)
        .await
        .expect_err("primary rate limit");
    assert!(matches!(err, ProviderError::RateLimited { .. }), "{err}");
}

#[tokio::test]
async fn job_logs_forbidden_without_quota_headers_carries_github_message() {
    let server = MockServer::start().await;
    mount(
        &server,
        "GET",
        LOGS_PATH,
        ResponseTemplate::new(403)
            .set_body_string(r#"{"message":"Resource not accessible by integration"}"#),
    )
    .await;
    let err = provider(&server, 2)
        .job_logs(1)
        .await
        .expect_err("permission denied");
    assert!(
        matches!(&err, ProviderError::Other(message) if message == "Resource not accessible by integration"),
        "{err}"
    );
}

#[tokio::test]
async fn job_logs_gives_up_after_max_retries_on_5xx() {
    let server = MockServer::start().await;
    Mock::given(method("GET"))
        .and(path(LOGS_PATH))
        .respond_with(ResponseTemplate::new(502))
        .expect(2)
        .mount(&server)
        .await;
    let err = provider(&server, 1)
        .job_logs(1)
        .await
        .expect_err("must give up");
    assert!(
        matches!(&err, ProviderError::Other(message) if message.contains("502")),
        "{err}"
    );
}

#[tokio::test]
async fn job_logs_unexpected_status_is_other_naming_the_status() {
    let server = MockServer::start().await;
    mount(&server, "GET", LOGS_PATH, ResponseTemplate::new(410)).await;
    let err = provider(&server, 2)
        .job_logs(1)
        .await
        .expect_err("410 is not a success");
    assert!(
        matches!(&err, ProviderError::Other(message) if message.contains("410")),
        "{err}"
    );
}

#[tokio::test]
async fn cancel_unauthorized_is_auth() {
    let server = MockServer::start().await;
    mount(&server, "POST", CANCEL_PATH, ResponseTemplate::new(401)).await;
    let err = provider(&server, 2)
        .cancel(2841)
        .await
        .expect_err("bad credentials");
    assert!(matches!(err, ProviderError::Auth), "{err}");
}

#[tokio::test]
async fn cancel_too_many_requests_is_rate_limited() {
    let server = MockServer::start().await;
    mount(
        &server,
        "POST",
        CANCEL_PATH,
        ResponseTemplate::new(429).append_header("retry-after", "12"),
    )
    .await;
    let err = provider(&server, 2)
        .cancel(2841)
        .await
        .expect_err("rate limited");
    assert!(
        matches!(err, ProviderError::RateLimited { retry_after } if retry_after == Duration::from_secs(12)),
        "{err}"
    );
}

#[tokio::test]
async fn cancel_forbidden_carries_github_message() {
    let server = MockServer::start().await;
    mount(
        &server,
        "POST",
        CANCEL_PATH,
        ResponseTemplate::new(403).set_body_string(r#"{"message":"Must have admin rights"}"#),
    )
    .await;
    let err = provider(&server, 2)
        .cancel(2841)
        .await
        .expect_err("permission denied");
    assert!(
        matches!(&err, ProviderError::Other(message) if message == "Must have admin rights"),
        "{err}"
    );
}

#[tokio::test]
async fn cancel_gives_up_after_max_retries_on_5xx() {
    let server = MockServer::start().await;
    Mock::given(method("POST"))
        .and(path(CANCEL_PATH))
        .respond_with(ResponseTemplate::new(500))
        .expect(2)
        .mount(&server)
        .await;
    let err = provider(&server, 1)
        .cancel(2841)
        .await
        .expect_err("must give up");
    assert!(
        matches!(&err, ProviderError::Other(message) if message.contains("500")),
        "{err}"
    );
}

#[tokio::test]
async fn cancel_of_a_finished_run_conflict_is_other() {
    let server = MockServer::start().await;
    mount(
        &server,
        "POST",
        CANCEL_PATH,
        ResponseTemplate::new(409)
            .set_body_string(r#"{"message":"Cannot cancel a workflow run that is completed."}"#),
    )
    .await;
    let err = provider(&server, 2)
        .cancel(2841)
        .await
        .expect_err("409 Conflict");
    assert!(
        matches!(&err, ProviderError::Other(message) if message.contains("409")),
        "{err}"
    );
}

#[tokio::test]
async fn list_runs_malformed_body_is_parse_error() {
    let server = MockServer::start().await;
    mount(
        &server,
        "GET",
        RUNS_PATH,
        ResponseTemplate::new(200).set_body_string("<html>oops</html>"),
    )
    .await;
    let err = provider(&server, 0)
        .list_runs(&query(5))
        .await
        .expect_err("not json");
    assert!(matches!(err, ProviderError::Parse(_)), "{err}");
}

#[tokio::test]
async fn list_jobs_malformed_body_is_parse_error() {
    let server = MockServer::start().await;
    mount(
        &server,
        "GET",
        JOBS_PATH,
        ResponseTemplate::new(200).set_body_string(r#"{"jobs":"nope"}"#),
    )
    .await;
    let err = provider(&server, 0)
        .list_jobs(2841)
        .await
        .expect_err("jobs must be an array");
    assert!(matches!(err, ProviderError::Parse(_)), "{err}");
}

#[tokio::test]
async fn list_jobs_stops_when_link_has_no_next() {
    let server = MockServer::start().await;
    let last = format!("{}{JOBS_PATH}?per_page=100&page=1", server.uri());
    mount(
        &server,
        "GET",
        JOBS_PATH,
        ResponseTemplate::new(200)
            .set_body_string(fixtures::JOBS)
            .append_header("link", format!("<{last}>; rel=\"last\"").as_str()),
    )
    .await;
    let jobs = provider(&server, 0)
        .list_jobs(2841)
        .await
        .expect("single page");
    assert_eq!(jobs.len(), 2);
    let requests = server.received_requests().await.expect("recording on");
    assert_eq!(requests.len(), 1);
}

#[tokio::test]
async fn list_jobs_ignores_a_next_link_without_a_target() {
    let server = MockServer::start().await;
    mount(
        &server,
        "GET",
        JOBS_PATH,
        ResponseTemplate::new(200)
            .set_body_string(fixtures::JOBS)
            .append_header("link", "<>; rel=\"next\""),
    )
    .await;
    let jobs = provider(&server, 0)
        .list_jobs(2841)
        .await
        .expect("single page");
    assert_eq!(jobs.len(), 2);
    let requests = server.received_requests().await.expect("recording on");
    assert_eq!(requests.len(), 1);
}

#[tokio::test]
async fn list_runs_keeps_paginating_when_first_page_is_not_modified() {
    let server = MockServer::start().await;
    let etag = "\"p1\"";
    let page2_url = format!("{}/repos/acme/api/actions/runs/page2", server.uri());
    let link = format!("<{page2_url}>; rel=\"next\"");
    Mock::given(method("GET"))
        .and(path(RUNS_PATH))
        .and(header("if-none-match", etag))
        .respond_with(ResponseTemplate::new(304))
        .mount(&server)
        .await;
    Mock::given(method("GET"))
        .and(path(RUNS_PATH))
        .respond_with(
            ResponseTemplate::new(200)
                .set_body_string(fixtures::RUNS_LINK_PAGE1)
                .append_header("etag", etag)
                .append_header("link", link.as_str()),
        )
        .up_to_n_times(1)
        .mount(&server)
        .await;
    mount(
        &server,
        "GET",
        "/repos/acme/api/actions/runs/page2",
        ResponseTemplate::new(200).set_body_string(fixtures::RUNS_PAGE2),
    )
    .await;
    let provider = provider(&server, 0);
    let first = provider.list_runs(&query(2)).await.expect("first poll");
    let second = provider.list_runs(&query(2)).await.expect("second poll");
    let ids =
        |page: &doneyet_core::model::RunsPage| page.runs.iter().map(|r| r.id).collect::<Vec<_>>();
    assert_eq!(ids(&first), vec![2842, 2840]);
    assert_eq!(ids(&second), vec![2842, 2840]);
}

#[test]
fn default_config_targets_public_github_anonymously() {
    let config = GithubConfig::default();
    assert_eq!(config.api_base, "https://api.github.com");
    assert_eq!(config.token, None);
    assert_eq!(config.retry, RetryPolicy::default());
}

#[test]
fn token_that_cannot_be_a_header_is_an_auth_error() {
    let result = GithubProvider::new(
        repo(),
        GithubConfig {
            token: Some("ghp_bad\ntoken".to_string()),
            ..GithubConfig::default()
        },
    );
    assert!(matches!(result, Err(ProviderError::Auth)));
}

#[tokio::test]
async fn get_run_malformed_body_is_parse_error_naming_the_url() {
    let server = MockServer::start().await;
    mount(
        &server,
        "GET",
        RUN_PATH,
        ResponseTemplate::new(200).set_body_string("<html>oops</html>"),
    )
    .await;
    let err = provider(&server, 0)
        .get_run(2841)
        .await
        .expect_err("not json");
    assert!(
        matches!(&err, ProviderError::Parse(message) if message.contains(RUN_PATH)),
        "{err}"
    );
}

#[tokio::test]
async fn list_runs_with_an_api_base_that_is_not_a_url_is_parse_error() {
    let err = provider_at("not a url".to_string(), 0)
        .list_runs(&query(5))
        .await
        .expect_err("no url to call");
    assert!(matches!(err, ProviderError::Parse(_)), "{err}");
}

#[test]
fn github_serves_a_jobs_log_only_once_the_job_has_finished() {
    let provider = provider_at("http://127.0.0.1:1".to_string(), 0);
    assert!(!provider.logs_while_running());
}
