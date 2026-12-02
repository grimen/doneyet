use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use doneyet_core::graph::JobGraph;
use doneyet_core::model::{Annotation, Job, RunsPage, RunsQuery, WorkflowRun};
use doneyet_core::ports::{
    AnnotationSource, GraphSource, LogSource, ProviderError, PullRequestSource, RunSource,
};

use crate::run::{ActRun, RUN_ID};

#[derive(Clone)]
pub struct ActProvider {
    state: Arc<Mutex<ActRun>>,
    graph: Option<JobGraph>,
}

impl ActProvider {
    pub fn new(run: ActRun) -> Self {
        Self::shared(Arc::new(Mutex::new(run)))
    }

    pub(crate) fn shared(state: Arc<Mutex<ActRun>>) -> Self {
        Self { state, graph: None }
    }

    pub fn with_graph(mut self, graph: JobGraph) -> Self {
        self.graph = Some(graph);
        self
    }

    pub fn repo(&self) -> doneyet_core::model::RepoRef {
        self.state().repo().clone()
    }

    pub(crate) fn with_state<T>(&self, f: impl FnOnce(&mut ActRun) -> T) -> T {
        f(&mut self.state())
    }

    fn state(&self) -> MutexGuard<'_, ActRun> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

fn missing_run(run_id: u64) -> ProviderError {
    ProviderError::NotFound(format!(
        "run {run_id} (a local act session has run {RUN_ID})"
    ))
}

fn missing_job(job_id: u64) -> ProviderError {
    ProviderError::NotFound(format!("job {job_id} in the local act run"))
}

#[async_trait::async_trait]
impl RunSource for ActProvider {
    async fn list_runs(&self, _query: &RunsQuery) -> Result<RunsPage, ProviderError> {
        let run = self.state().run()?;
        Ok(RunsPage {
            total_count: 1,
            runs: vec![run],
        })
    }

    async fn get_run(&self, run_id: u64) -> Result<WorkflowRun, ProviderError> {
        if run_id != RUN_ID {
            return Err(missing_run(run_id));
        }
        self.state().run()
    }

    async fn list_jobs(&self, run_id: u64) -> Result<Vec<Job>, ProviderError> {
        if run_id != RUN_ID {
            return Err(missing_run(run_id));
        }
        Ok(self.state().jobs())
    }
}

#[async_trait::async_trait]
impl LogSource for ActProvider {
    fn logs_while_running(&self) -> bool {
        true
    }

    async fn job_logs(&self, job_id: u64) -> Result<Vec<u8>, ProviderError> {
        self.state()
            .log(job_id)
            .map(<[u8]>::to_vec)
            .ok_or_else(|| missing_job(job_id))
    }
}

#[async_trait::async_trait]
impl AnnotationSource for ActProvider {
    async fn list_annotations(&self, job_id: u64) -> Result<Vec<Annotation>, ProviderError> {
        let state = self.state();
        if !state.has_job(job_id) {
            return Err(missing_job(job_id));
        }
        Ok(state.annotations(job_id))
    }
}

#[async_trait::async_trait]
impl GraphSource for ActProvider {
    async fn job_graph(&self, _run: &WorkflowRun) -> Result<Option<JobGraph>, ProviderError> {
        Ok(self.graph.clone())
    }
}

#[async_trait::async_trait]
impl PullRequestSource for ActProvider {
    async fn pr_head_sha(&self, _number: u64) -> Result<String, ProviderError> {
        Err(ProviderError::Other(
            "pull requests are not available for local act runs".to_string(),
        ))
    }
}
