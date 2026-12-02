use crate::event::DomainEvent;
use crate::graph::JobGraph;
use crate::model::{Annotation, Job, Outcome, RepoRef, RunsPage, RunsQuery, WorkflowRun, World};
use std::time::Duration;

/// Why a provider call failed. The variant decides what the engine does next,
/// so pick it by meaning, not by convenience.
#[derive(Debug, thiserror::Error)]
pub enum ProviderError {
    /// Credentials are missing or rejected. Aborts the watch (exit 4).
    #[error("unauthorized: token is missing, invalid, or expired")]
    Auth,
    /// The run, job or repository does not exist. Aborts (exit 4).
    #[error("not found: {0}")]
    NotFound(String),
    /// The service asked to slow down. The engine waits `retry_after` (at least
    /// one poll interval, at most 60s, not cut short by push hints) and retries.
    #[error("rate limited: retry after {retry_after:?}")]
    RateLimited { retry_after: Duration },
    /// A temporary network or service failure. Logged and retried on the next poll.
    #[error("transport error: {0}")]
    Transport(String),
    /// The service answered with something the provider can't read. Aborts (exit 4).
    #[error("malformed provider response: {0}")]
    Parse(String),
    /// Anything else, including "not supported by this provider". Aborts (exit 4).
    #[error("provider error: {0}")]
    Other(String),
}

/// Resolves pull/merge requests to commits, for `watch --pr`.
#[async_trait::async_trait]
pub trait PullRequestSource: Send + Sync {
    /// The head commit SHA of pull request `number`. Providers without pull
    /// requests return [`ProviderError::Other`] saying so.
    async fn pr_head_sha(&self, number: u64) -> Result<String, ProviderError>;
}

/// Reads runs and their jobs. The one port every provider needs.
#[async_trait::async_trait]
pub trait RunSource: Send + Sync {
    /// Runs for `query.repo`, newest first, at most `query.limit`, honouring
    /// the `branch`, `head_sha` and `event` filters when set.
    async fn list_runs(&self, query: &RunsQuery) -> Result<RunsPage, ProviderError>;
    /// One run, or [`ProviderError::NotFound`].
    async fn get_run(&self, run_id: u64) -> Result<WorkflowRun, ProviderError>;
    /// Every job of the run, queued ones included, each with `run_id` set,
    /// unique ids, and steps ordered by number.
    async fn list_jobs(&self, run_id: u64) -> Result<Vec<Job>, ProviderError>;
}

/// A slice of a job log, from [`LogSource::job_logs_from`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LogChunk {
    /// The new bytes.
    pub bytes: Vec<u8>,
    /// The offset to ask for next time.
    pub next_offset: u64,
}

/// Changes runs. Optional: only providers whose service allows it implement it.
#[async_trait::async_trait]
pub trait RunWriteSource: Send + Sync {
    /// Starts the run again, or only its failed jobs when `failed_only`.
    async fn rerun(&self, run_id: u64, failed_only: bool) -> Result<(), ProviderError>;
    /// Asks the service to stop an in-progress run.
    async fn cancel(&self, run_id: u64) -> Result<(), ProviderError>;
}

/// Reads job logs, for `--logs` and `run --logs-failed`.
#[async_trait::async_trait]
pub trait LogSource: Send + Sync {
    /// Whether a running job's log can be read before the job finishes.
    /// GitHub doesn't stream them: a running job's log is missing (404) or a
    /// copy minutes old that doesn't grow. act streams them.
    /// When `false`, the engine doesn't ask for running jobs' logs and shows
    /// that they come later, then reads each log once its job is done.
    fn logs_while_running(&self) -> bool {
        true
    }

    /// The job's whole log so far, as raw bytes.
    async fn job_logs(&self, job_id: u64) -> Result<Vec<u8>, ProviderError>;

    /// The log from byte `offset` on. The default slices [`Self::job_logs`];
    /// override it when the service can serve ranges.
    async fn job_logs_from(&self, job_id: u64, offset: u64) -> Result<LogChunk, ProviderError> {
        let all = self.job_logs(job_id).await?;
        let start = usize::try_from(offset).unwrap_or(all.len()).min(all.len());
        Ok(LogChunk {
            bytes: all[start..].to_vec(),
            next_offset: all.len() as u64,
        })
    }
}

/// Reads file/line messages attached to jobs (errors, warnings).
#[async_trait::async_trait]
pub trait AnnotationSource: Send + Sync {
    /// The job's annotations, each with `job_id` set; empty when there are none.
    async fn list_annotations(&self, job_id: u64) -> Result<Vec<Annotation>, ProviderError>;
}

/// Which job of a run waits for which, so jobs can be shown in stages or as a
/// graph. Optional in practice: `impl GraphSource for MyProvider {}` keeps
/// the default, which reports no graph, and jobs are shown as a flat list.
#[async_trait::async_trait]
pub trait GraphSource: Send + Sync {
    /// The run's job graph, read once per run. `Ok(None)` when the provider
    /// can't tell; an error is logged and the run is shown without a graph.
    async fn job_graph(&self, _run: &WorkflowRun) -> Result<Option<JobGraph>, ProviderError> {
        Ok(None)
    }
}

/// Everything the engine reads a provider through. Implemented automatically
/// for any type with all five read ports; every provider must pass
/// `doneyet_contract::neutral::run_neutral_suite`.
pub trait PipelineProvider:
    RunSource + LogSource + AnnotationSource + PullRequestSource + GraphSource
{
}

impl<T> PipelineProvider for T where
    T: RunSource + LogSource + AnnotationSource + PullRequestSource + GraphSource
{
}

/// A renderer could not draw. Always fatal to the watch (exit 4).
#[derive(Debug, thiserror::Error)]
#[error("renderer error: {0}")]
pub struct RenderError(pub String);

pub type RenderResult<T> = Result<T, RenderError>;

/// Shows a watched run. The engine doesn't know what is behind it; combine
/// outputs by wrapping one renderer in another (see `TeeRenderer`).
pub trait Renderer: Send {
    /// Called after every poll with the whole current state and the events
    /// since the last call (often none). Each call is also an animation tick.
    fn render(&mut self, world: &World, events: &[DomainEvent]) -> RenderResult<()>;
    /// Called once, when the run ends or the watch stops.
    fn finish(&mut self, outcome: &Outcome) -> RenderResult<()>;
}

/// "Something changed, poll now", from a [`PushSource`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RefreshHint {
    pub repo: RepoRef,
    /// The run that changed, when the source knows it.
    pub run_id: Option<u64>,
}

/// Tells the engine to poll early instead of waiting for the interval
/// (webhooks, a followed file). Optional: polling works without it.
#[async_trait::async_trait]
pub trait PushSource: Send {
    /// Resolves at the next change. An `Err` marks the source dead and the
    /// engine falls back to polling; it never ends the watch.
    async fn wait(&mut self) -> Result<RefreshHint, ProviderError>;
}
