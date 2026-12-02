use std::time::Duration;

use doneyet_core::graph::{GraphNode, JobGraph};
use doneyet_core::model::{RepoRef, WorkflowRun};
use doneyet_core::ports::{GraphSource, ProviderError, RunSource};
use doneyet_github::{GithubConfig, GithubProvider, RetryPolicy};
use serde_json::{Value, json};
use wiremock::matchers::{header, method, path, path_regex, query_param};
use wiremock::{Mock, MockServer, ResponseTemplate};

const SHA: &str = "abc1230000000000000000000000000000000000";
const RAW: &str = "application/vnd.github.raw+json";
const WORKFLOW: &str = "name: ci
on: push
jobs:
  build:
    runs-on: ubuntu-latest
    steps: [{run: make}]
  test:
    name: Test
    needs: build
    runs-on: ubuntu-latest
    steps: [{run: make test}]
";

fn provider(server: &MockServer) -> GithubProvider {
    GithubProvider::new(
        RepoRef {
            owner: "acme".to_string(),
            name: "api".to_string(),
        },
        GithubConfig {
            api_base: server.uri(),
            token: Some("t0ken".to_string()),
            retry: RetryPolicy {
                max_retries: 2,
                base_delay: Duration::from_millis(1),
                max_delay: Duration::from_millis(5),
            },
        },
    )
    .expect("provider builds")
}

fn run_json(workflow_path: Option<&str>) -> Value {
    let mut run = json!({
        "id": 2841,
        "run_number": 7,
        "name": "ci",
        "head_branch": "main",
        "head_sha": SHA,
        "event": "push",
        "status": "in_progress",
        "conclusion": null,
        "created_at": "2026-09-21T10:00:00Z",
        "updated_at": "2026-09-21T10:01:00Z",
    });
    if let Some(workflow_path) = workflow_path {
        run["path"] = json!(workflow_path);
    }
    run
}

async fn serve_run(server: &MockServer, workflow_path: Option<&str>) -> WorkflowRun {
    Mock::given(method("GET"))
        .and(path("/repos/acme/api/actions/runs/2841"))
        .respond_with(ResponseTemplate::new(200).set_body_json(run_json(workflow_path)))
        .mount(server)
        .await;
    provider(server).get_run(2841).await.expect("run parses")
}

fn contents() -> wiremock::MockBuilder {
    Mock::given(method("GET"))
        .and(path("/repos/acme/api/contents/.github/workflows/ci.yml"))
        .and(query_param("ref", SHA))
}

fn expected() -> JobGraph {
    JobGraph {
        nodes: vec![
            GraphNode {
                key: "build".to_string(),
                name: "build".to_string(),
                needs: vec![],
            },
            GraphNode {
                key: "test".to_string(),
                name: "Test".to_string(),
                needs: vec!["build".to_string()],
            },
        ],
    }
}

#[tokio::test]
async fn reads_the_graph_from_the_workflow_file_at_the_run_commit() {
    let server = MockServer::start().await;
    let run = serve_run(&server, Some(".github/workflows/ci.yml")).await;
    contents()
        .and(header("accept", RAW))
        .and(header("authorization", "Bearer t0ken"))
        .respond_with(ResponseTemplate::new(200).set_body_string(WORKFLOW))
        .expect(1)
        .mount(&server)
        .await;
    let graph = provider(&server).job_graph(&run).await.expect("graph");
    assert_eq!(graph, Some(expected()));
}

#[tokio::test]
async fn an_unchanged_workflow_file_is_served_from_the_etag_cache() {
    let server = MockServer::start().await;
    let run = serve_run(&server, Some(".github/workflows/ci.yml")).await;
    contents()
        .and(header("if-none-match", "\"wf1\""))
        .respond_with(ResponseTemplate::new(304))
        .expect(1)
        .mount(&server)
        .await;
    contents()
        .respond_with(
            ResponseTemplate::new(200)
                .insert_header("etag", "\"wf1\"")
                .set_body_string(WORKFLOW),
        )
        .expect(1)
        .mount(&server)
        .await;
    let provider = provider(&server);
    let first = provider.job_graph(&run).await.expect("first");
    let second = provider.job_graph(&run).await.expect("second");
    assert_eq!(first, Some(expected()));
    assert_eq!(second, first);
}

#[tokio::test]
async fn a_run_without_a_workflow_path_has_no_graph() {
    let server = MockServer::start().await;
    let run = serve_run(&server, None).await;
    Mock::given(method("GET"))
        .and(path_regex(r"^/repos/acme/api/contents/"))
        .respond_with(ResponseTemplate::new(200).set_body_string(WORKFLOW))
        .expect(0)
        .mount(&server)
        .await;
    assert_eq!(provider(&server).job_graph(&run).await.expect("ok"), None);
}

#[tokio::test]
async fn a_dynamic_workflow_has_no_file_and_no_graph() {
    let server = MockServer::start().await;
    let run = serve_run(&server, Some("dynamic/github-code-scanning/codeql")).await;
    Mock::given(method("GET"))
        .and(path_regex(r"^/repos/acme/api/contents/"))
        .respond_with(ResponseTemplate::new(404).set_body_string(r#"{"message":"Not Found"}"#))
        .mount(&server)
        .await;
    assert_eq!(provider(&server).job_graph(&run).await.expect("ok"), None);
}

#[tokio::test]
async fn a_missing_workflow_file_has_no_graph() {
    let server = MockServer::start().await;
    let run = serve_run(&server, Some(".github/workflows/ci.yml")).await;
    contents()
        .respond_with(ResponseTemplate::new(404).set_body_string(r#"{"message":"Not Found"}"#))
        .expect(1)
        .mount(&server)
        .await;
    assert_eq!(provider(&server).job_graph(&run).await.expect("ok"), None);
}

#[tokio::test]
async fn a_workflow_file_that_does_not_parse_is_a_parse_error() {
    let server = MockServer::start().await;
    let run = serve_run(&server, Some(".github/workflows/ci.yml")).await;
    contents()
        .respond_with(ResponseTemplate::new(200).set_body_string("jobs: [oops\n"))
        .mount(&server)
        .await;
    let error = provider(&server)
        .job_graph(&run)
        .await
        .expect_err("bad YAML");
    assert!(matches!(error, ProviderError::Parse(_)), "{error:?}");
    assert!(error.to_string().contains("ci.yml"), "{error}");
}

#[tokio::test]
async fn transient_server_errors_on_the_file_are_retried() {
    let server = MockServer::start().await;
    let run = serve_run(&server, Some(".github/workflows/ci.yml")).await;
    contents()
        .respond_with(ResponseTemplate::new(502))
        .up_to_n_times(1)
        .expect(1)
        .mount(&server)
        .await;
    contents()
        .respond_with(ResponseTemplate::new(200).set_body_string(WORKFLOW))
        .expect(1)
        .mount(&server)
        .await;
    let graph = provider(&server).job_graph(&run).await.expect("graph");
    assert_eq!(graph, Some(expected()));
}

#[tokio::test]
async fn rate_limits_on_the_file_are_reported_for_a_later_retry() {
    let server = MockServer::start().await;
    let run = serve_run(&server, Some(".github/workflows/ci.yml")).await;
    contents()
        .respond_with(ResponseTemplate::new(429).insert_header("retry-after", "7"))
        .mount(&server)
        .await;
    let error = provider(&server)
        .job_graph(&run)
        .await
        .expect_err("rate limited");
    assert!(
        matches!(error, ProviderError::RateLimited { .. }),
        "{error:?}"
    );
}

#[tokio::test]
async fn path_segments_are_escaped() {
    let server = MockServer::start().await;
    let run = serve_run(&server, Some(".github/workflows/build & test.yml")).await;
    Mock::given(method("GET"))
        .and(path(
            "/repos/acme/api/contents/.github/workflows/build%20&%20test.yml",
        ))
        .and(query_param("ref", SHA))
        .respond_with(ResponseTemplate::new(200).set_body_string(WORKFLOW))
        .expect(1)
        .mount(&server)
        .await;
    let graph = provider(&server).job_graph(&run).await.expect("graph");
    assert_eq!(graph, Some(expected()));
}

#[tokio::test]
async fn the_workflow_path_of_a_run_already_read_is_not_fetched_again() {
    let server = MockServer::start().await;
    Mock::given(method("GET"))
        .and(path("/repos/acme/api/actions/runs/2841"))
        .respond_with(
            ResponseTemplate::new(200).set_body_json(run_json(Some(".github/workflows/ci.yml"))),
        )
        .expect(1)
        .mount(&server)
        .await;
    contents()
        .respond_with(ResponseTemplate::new(200).set_body_string(WORKFLOW))
        .expect(1)
        .mount(&server)
        .await;
    let provider = provider(&server);
    let run = provider.get_run(2841).await.expect("run parses");
    let graph = provider.job_graph(&run).await.expect("graph");
    assert_eq!(graph, Some(expected()));
}

#[tokio::test]
async fn listed_runs_remember_their_workflow_path_too() {
    let server = MockServer::start().await;
    Mock::given(method("GET"))
        .and(path("/repos/acme/api/actions/runs"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "total_count": 2,
            "workflow_runs": [run_json(Some(".github/workflows/ci.yml")), {
                "id": 2840,
                "path": "dynamic/github-code-scanning/codeql",
            }],
        })))
        .mount(&server)
        .await;
    Mock::given(method("GET"))
        .and(path_regex(r"^/repos/acme/api/actions/runs/\d+$"))
        .respond_with(ResponseTemplate::new(500))
        .expect(0)
        .mount(&server)
        .await;
    contents()
        .respond_with(ResponseTemplate::new(200).set_body_string(WORKFLOW))
        .expect(1)
        .mount(&server)
        .await;
    let provider = provider(&server);
    let page = provider
        .list_runs(&doneyet_core::model::RunsQuery {
            repo: RepoRef {
                owner: "acme".to_string(),
                name: "api".to_string(),
            },
            branch: None,
            head_sha: None,
            event: None,
            limit: 10,
        })
        .await
        .expect("runs parse");
    let graph = provider.job_graph(&page.runs[0]).await.expect("graph");
    assert_eq!(graph, Some(expected()));
    assert_eq!(
        provider.job_graph(&page.runs[1]).await.expect("no graph"),
        None
    );
}
