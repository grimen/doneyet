use doneyet_contract::neutral::{Subject, run_neutral_suite};
use doneyet_core::graph::{GraphNode, JobGraph};
use doneyet_core::model::{
    Annotation, Conclusion, Job, Phase, RepoRef, RunsPage, RunsQuery, Step, WorkflowRun,
};
use doneyet_core::ports::{
    AnnotationSource, GraphSource, LogSource, ProviderError, PullRequestSource, RunSource,
};
use jiff::Timestamp;

const RUN_ID: u64 = 7;
const BUILD: u64 = 70;
const TEST: u64 = 71;

#[derive(Default)]
struct Fake {
    graph: Option<JobGraph>,
    finds_every_run: bool,
    logs_fail: bool,
}

fn repo() -> RepoRef {
    RepoRef {
        owner: "acme".to_string(),
        name: "api".to_string(),
    }
}

fn run() -> WorkflowRun {
    let at = "2026-09-21T10:00:00Z".parse::<Timestamp>().unwrap();
    WorkflowRun {
        id: RUN_ID,
        run_number: 1,
        name: "ci.yml".to_string(),
        display_title: "build & test".to_string(),
        head_branch: Some("main".to_string()),
        head_sha: "abc123".to_string(),
        event: "push".to_string(),
        phase: Phase::Done(Conclusion::Success),
        actor: "jonas".to_string(),
        html_url: "https://example.test/runs/7".to_string(),
        created_at: at,
        run_started_at: Some(at),
        updated_at: at,
    }
}

fn job(id: u64, name: &str) -> Job {
    let step = |number: u64| Step {
        number,
        name: format!("step {number}"),
        phase: Phase::Done(Conclusion::Success),
        started_at: None,
        completed_at: None,
    };
    Job {
        id,
        run_id: RUN_ID,
        name: name.to_string(),
        phase: Phase::Done(Conclusion::Success),
        started_at: None,
        completed_at: None,
        runner_name: None,
        labels: Vec::new(),
        steps: vec![step(1), step(2)],
    }
}

fn graph() -> JobGraph {
    let node = |key: &str, needs: &[&str]| GraphNode {
        key: key.to_string(),
        name: key.to_string(),
        needs: needs.iter().map(|need| need.to_string()).collect(),
    };
    JobGraph {
        nodes: vec![node("build", &[]), node("test", &["build"])],
    }
}

#[async_trait::async_trait]
impl RunSource for Fake {
    async fn list_runs(&self, _query: &RunsQuery) -> Result<RunsPage, ProviderError> {
        Ok(RunsPage {
            total_count: 1,
            runs: vec![run()],
        })
    }

    async fn get_run(&self, run_id: u64) -> Result<WorkflowRun, ProviderError> {
        if run_id == RUN_ID || self.finds_every_run {
            Ok(WorkflowRun {
                id: run_id,
                ..run()
            })
        } else {
            Err(ProviderError::NotFound(format!("run {run_id}")))
        }
    }

    async fn list_jobs(&self, _run_id: u64) -> Result<Vec<Job>, ProviderError> {
        Ok(vec![job(BUILD, "build"), job(TEST, "test")])
    }
}

#[async_trait::async_trait]
impl LogSource for Fake {
    async fn job_logs(&self, job_id: u64) -> Result<Vec<u8>, ProviderError> {
        match job_id {
            _ if self.logs_fail => Err(ProviderError::Transport("connection reset".to_string())),
            BUILD => Ok(b"compiling\nfinished\n".to_vec()),
            _ => Err(ProviderError::NotFound(format!("logs of job {job_id}"))),
        }
    }
}

#[async_trait::async_trait]
impl AnnotationSource for Fake {
    async fn list_annotations(&self, job_id: u64) -> Result<Vec<Annotation>, ProviderError> {
        Ok(vec![Annotation {
            job_id,
            path: None,
            start_line: None,
            message: "note".to_string(),
        }])
    }
}

#[async_trait::async_trait]
impl PullRequestSource for Fake {
    async fn pr_head_sha(&self, _number: u64) -> Result<String, ProviderError> {
        Err(ProviderError::Other("no pull requests".to_string()))
    }
}

#[async_trait::async_trait]
impl GraphSource for Fake {
    async fn job_graph(&self, _run: &WorkflowRun) -> Result<Option<JobGraph>, ProviderError> {
        Ok(self.graph.clone())
    }
}

async fn check(provider: &Fake) {
    run_neutral_suite(Subject {
        provider,
        repo: repo(),
        run_id: RUN_ID,
        missing_run_id: RUN_ID + 1,
    })
    .await;
}

#[tokio::test]
async fn a_provider_with_a_graph_passes() {
    check(&Fake {
        graph: Some(graph()),
        ..Fake::default()
    })
    .await;
}

#[tokio::test]
async fn a_provider_without_a_graph_passes() {
    check(&Fake::default()).await;
}

#[tokio::test]
#[should_panic(expected = "get_run(missing) must be NotFound")]
async fn a_provider_that_finds_a_missing_run_fails() {
    check(&Fake {
        finds_every_run: true,
        ..Fake::default()
    })
    .await;
}

#[tokio::test]
#[should_panic(expected = "job_logs succeeds, or is NotFound")]
async fn a_provider_whose_logs_fail_fails() {
    check(&Fake {
        logs_fail: true,
        ..Fake::default()
    })
    .await;
}
