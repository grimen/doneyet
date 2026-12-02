mod common;

use common::{FAIL, feed, planned_fail_run};
use doneyet_act::{ActProvider, RUN_ID};
use doneyet_contract::neutral::{Subject, run_neutral_suite};
use doneyet_core::model::{Conclusion, Phase, RunsQuery};
use doneyet_core::ports::{
    AnnotationSource, LogSource, ProviderError, PullRequestSource, RunSource,
};

fn finished_provider() -> ActProvider {
    let mut run = planned_fail_run();
    feed(&mut run, FAIL);
    run.finish();
    let graph = doneyet_workflow::parse(include_str!("../fixtures/ci.yml")).expect("workflow");
    ActProvider::new(run).with_graph(graph)
}

#[tokio::test]
async fn act_provider_passes_the_neutral_suite() {
    let provider = finished_provider();
    run_neutral_suite(Subject {
        provider: &provider,
        repo: common::info().repo,
        run_id: RUN_ID,
        missing_run_id: RUN_ID + 1,
    })
    .await;
}

#[tokio::test]
async fn serves_the_run_jobs_logs_and_annotations() {
    let provider = finished_provider();
    let run = provider.get_run(RUN_ID).await.expect("run");
    assert_eq!(run.phase, Phase::Done(Conclusion::Failure));
    let page = provider
        .list_runs(&RunsQuery {
            repo: common::info().repo,
            branch: None,
            head_sha: None,
            event: None,
            limit: 1,
        })
        .await
        .expect("runs");
    assert_eq!(page.total_count, 1);
    let jobs = provider.list_jobs(RUN_ID).await.expect("jobs");
    let test = jobs.iter().find(|job| job.name == "test").expect("test");
    let log = provider.job_logs(test.id).await.expect("log");
    assert_eq!(log, b"PASS tests::one\n");
    let annotations = provider
        .list_annotations(test.id)
        .await
        .expect("annotations");
    assert_eq!(annotations.len(), 2);
}

#[test]
fn names_the_repo_the_run_belongs_to() {
    assert_eq!(finished_provider().repo(), common::info().repo);
}

#[tokio::test]
async fn unknown_jobs_and_runs_are_not_found() {
    let provider = finished_provider();
    assert!(matches!(
        provider.list_jobs(RUN_ID + 1).await,
        Err(ProviderError::NotFound(_))
    ));
    assert!(matches!(
        provider.job_logs(9_999).await,
        Err(ProviderError::NotFound(_))
    ));
}

#[tokio::test]
async fn pull_requests_are_not_a_local_concept() {
    let provider = finished_provider();
    let error = provider.pr_head_sha(7).await.expect_err("no PRs locally");
    assert!(error.to_string().contains("act"), "{error}");
}

#[test]
fn act_streams_logs_while_jobs_run() {
    assert!(finished_provider().logs_while_running());
}
