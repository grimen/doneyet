use std::time::Duration;

use doneyet_contract::suite::{CONTRACT_TOKEN, ProviderFactory, run_suite};
use doneyet_core::model::RepoRef;
use doneyet_core::ports::PipelineProvider;
use doneyet_github::{GithubConfig, GithubProvider};

struct GithubFactory {
    repo: RepoRef,
    token: String,
    retry: doneyet_github::RetryPolicy,
}

impl GithubFactory {
    fn new() -> Self {
        Self {
            repo: RepoRef {
                owner: "acme".to_string(),
                name: "api".to_string(),
            },
            token: CONTRACT_TOKEN.to_string(),
            retry: doneyet_github::RetryPolicy {
                max_retries: 2,
                base_delay: Duration::from_millis(1),
                max_delay: Duration::from_millis(5),
            },
        }
    }
}

impl ProviderFactory for GithubFactory {
    async fn make(&self, base_url: String) -> Box<dyn PipelineProvider> {
        let config = GithubConfig {
            api_base: base_url,
            token: Some(self.token.clone()),
            retry: self.retry,
        };
        Box::new(GithubProvider::new(self.repo.clone(), config).expect("provider builds"))
    }
}

#[tokio::test]
async fn github_provider_passes_contract_suite() {
    run_suite(&GithubFactory::new()).await;
}

#[tokio::test]
async fn github_provider_passes_neutral_suite() {
    use doneyet_contract::fixtures;
    use doneyet_contract::neutral::{Subject, run_neutral_suite};
    use wiremock::matchers::{method, path};
    use wiremock::{Mock, MockServer, ResponseTemplate};

    let server = MockServer::start().await;
    let routes = [
        (
            "/repos/acme/api/actions/runs",
            fixtures::RUNS_PAGE.to_string(),
            200,
        ),
        (
            "/repos/acme/api/actions/runs/2841",
            fixtures::RUN.to_string(),
            200,
        ),
        (
            "/repos/acme/api/actions/runs/2841/jobs",
            fixtures::JOBS.to_string(),
            200,
        ),
        (
            "/repos/acme/api/actions/jobs/399444496/logs",
            "2026-09-21T10:00:06Z Run cargo test\n2026-09-21T10:00:20Z ok\n".to_string(),
            200,
        ),
        (
            "/repos/acme/api/actions/jobs/399444497/logs",
            "{}".to_string(),
            404,
        ),
        (
            "/repos/acme/api/check-runs/399444496/annotations",
            fixtures::ANNOTATIONS.to_string(),
            200,
        ),
        (
            "/repos/acme/api/check-runs/399444497/annotations",
            "[]".to_string(),
            200,
        ),
        (
            "/repos/acme/api/contents/.github/workflows/ci.yml",
            fixtures::WORKFLOW.to_string(),
            200,
        ),
        (
            "/repos/acme/api/actions/runs/1",
            r#"{"message":"Not Found"}"#.to_string(),
            404,
        ),
    ];
    for (route, body, status) in routes {
        Mock::given(method("GET"))
            .and(path(route))
            .respond_with(ResponseTemplate::new(status).set_body_string(body))
            .mount(&server)
            .await;
    }
    let factory = GithubFactory::new();
    let provider = factory.make(server.uri()).await;
    run_neutral_suite(Subject {
        provider: provider.as_ref(),
        repo: factory.repo.clone(),
        run_id: 2841,
        missing_run_id: 1,
    })
    .await;
    let run = provider.get_run(2841).await.expect("run");
    let graph = provider
        .job_graph(&run)
        .await
        .expect("graph read")
        .expect("the fixture run has a workflow file");
    let keys: Vec<&str> = graph.nodes.iter().map(|node| node.key.as_str()).collect();
    assert_eq!(keys, ["build", "test", "deploy"]);
}
