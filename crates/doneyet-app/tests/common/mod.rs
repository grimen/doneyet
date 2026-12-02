#![allow(dead_code)]

use doneyet_core::event::DomainEvent;
use doneyet_core::model::{Annotation, Outcome};
use doneyet_core::model::{
    Conclusion, Job, Phase, RepoRef, RunsPage, RunsQuery, WorkflowRun, World,
};
use doneyet_core::ports::{
    AnnotationSource, LogChunk, LogSource, ProviderError, RefreshHint, RenderError, RunSource,
};
use jiff::Timestamp;
use std::collections::{HashMap, VecDeque};
use std::sync::Arc;
use std::sync::Mutex;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::Duration;
use tokio_util::sync::CancellationToken;

pub fn ts(s: &str) -> Timestamp {
    s.parse().expect("valid RFC3339 timestamp")
}

pub fn repo() -> RepoRef {
    RepoRef {
        owner: "acme".to_string(),
        name: "api".to_string(),
    }
}

pub fn run(phase: Phase) -> WorkflowRun {
    run_with(2841, phase)
}

pub fn run_with(id: u64, phase: Phase) -> WorkflowRun {
    WorkflowRun {
        id,
        run_number: id,
        name: "ci.yml".to_string(),
        display_title: "build & test".to_string(),
        head_branch: Some("main".to_string()),
        head_sha: "abc123".to_string(),
        event: "push".to_string(),
        phase,
        actor: "jonas".to_string(),
        html_url: format!("https://github.com/acme/api/actions/runs/{id}"),
        created_at: ts("2026-09-21T10:00:00Z"),
        run_started_at: Some(ts("2026-09-21T10:00:01Z")),
        updated_at: ts("2026-09-21T10:03:00Z"),
    }
}

pub fn failed_world() -> World {
    world(
        Phase::Done(Conclusion::Failure),
        vec![job(2, "test", Phase::Done(Conclusion::Failure))],
    )
}

pub fn world(phase: Phase, jobs: Vec<Job>) -> World {
    World {
        repo: repo(),
        run: run(phase),
        jobs,
        annotations: Vec::new(),
        stats: None,
        job_logs: Vec::new(),
        graph: None,
    }
}

pub fn job(id: u64, name: &str, phase: Phase) -> Job {
    Job {
        id,
        run_id: 2841,
        name: name.to_string(),
        phase,
        started_at: None,
        completed_at: None,
        runner_name: None,
        labels: Vec::new(),
        steps: Vec::new(),
    }
}

#[derive(Clone)]
#[allow(clippy::large_enum_variant)]
pub enum Step0 {
    NoRun,
    Fail(String),
    Transport(String),
    World(World),
    Page(RunsPage),
    RateLimited(Duration),
}

type AnnotationScript = Mutex<HashMap<u64, VecDeque<Result<Vec<Annotation>, ProviderError>>>>;
type JobsScript = Mutex<HashMap<u64, VecDeque<Result<Vec<Job>, ProviderError>>>>;

pub struct FakeProvider {
    state: Arc<FakeState>,
}

pub struct FakeState {
    steps: Vec<Step0>,
    cursor: AtomicUsize,
    locate_calls: Mutex<Vec<tokio::time::Instant>>,
    history: Mutex<RunsPage>,
    log_script: Mutex<HashMap<u64, VecDeque<Result<LogChunk, String>>>>,
    log_calls: Mutex<Vec<(u64, u64)>>,
    annotation_script: AnnotationScript,
    past_jobs: Mutex<HashMap<u64, Vec<Job>>>,
    past_job_calls: Mutex<Vec<u64>>,
    jobs_script: JobsScript,
    history_down: std::sync::atomic::AtomicBool,
    graph_script: Mutex<VecDeque<Result<Option<doneyet_core::graph::JobGraph>, ProviderError>>>,
    graph_calls: Mutex<Vec<u64>>,
    logs_when_done: std::sync::atomic::AtomicBool,
}

impl FakeProvider {
    pub fn new(steps: Vec<Step0>) -> Self {
        Self {
            state: Arc::new(FakeState {
                steps,
                cursor: AtomicUsize::new(0),
                locate_calls: Mutex::new(Vec::new()),
                history: Mutex::new(RunsPage {
                    total_count: 0,
                    runs: Vec::new(),
                }),
                log_script: Mutex::new(HashMap::new()),
                log_calls: Mutex::new(Vec::new()),
                annotation_script: Mutex::new(HashMap::new()),
                past_jobs: Mutex::new(HashMap::new()),
                past_job_calls: Mutex::new(Vec::new()),
                jobs_script: Mutex::new(HashMap::new()),
                history_down: std::sync::atomic::AtomicBool::new(false),
                graph_script: Mutex::new(VecDeque::new()),
                graph_calls: Mutex::new(Vec::new()),
                logs_when_done: std::sync::atomic::AtomicBool::new(false),
            }),
        }
    }

    pub fn script_graph(
        &self,
        reply: Result<Option<doneyet_core::graph::JobGraph>, ProviderError>,
    ) {
        self.state
            .graph_script
            .lock()
            .expect("graph script poisoned")
            .push_back(reply);
    }

    pub fn script_log(&self, job_id: u64, reply: Result<LogChunk, String>) {
        self.state
            .log_script
            .lock()
            .expect("log script poisoned")
            .entry(job_id)
            .or_default()
            .push_back(reply);
    }

    pub fn script_annotations(&self, job_id: u64, reply: Result<Vec<Annotation>, String>) {
        self.script_annotations_result(job_id, reply.map_err(ProviderError::Other));
    }

    pub fn script_annotations_result(
        &self,
        job_id: u64,
        reply: Result<Vec<Annotation>, ProviderError>,
    ) {
        self.state
            .annotation_script
            .lock()
            .expect("annotation script poisoned")
            .entry(job_id)
            .or_default()
            .push_back(reply);
    }

    pub fn script_jobs(&self, run_id: u64, reply: Result<Vec<Job>, ProviderError>) {
        self.state
            .jobs_script
            .lock()
            .expect("jobs script poisoned")
            .entry(run_id)
            .or_default()
            .push_back(reply);
    }

    pub fn with_history(steps: Vec<Step0>, history: Vec<WorkflowRun>) -> Self {
        let provider = Self::new(steps);
        *provider.state.history.lock().expect("history poisoned") = RunsPage {
            total_count: history.len() as u64,
            runs: history,
        };
        provider
    }

    pub fn with_logs_only_when_done(self) -> Self {
        self.state
            .logs_when_done
            .store(true, std::sync::atomic::Ordering::SeqCst);
        self
    }

    pub fn without_history(self) -> Self {
        self.state.history_down.store(true, Ordering::SeqCst);
        self
    }

    pub fn with_past_jobs(self, run_id: u64, jobs: Vec<Job>) -> Self {
        self.state
            .past_jobs
            .lock()
            .expect("past jobs poisoned")
            .insert(run_id, jobs);
        self
    }

    pub fn handle(&self) -> Arc<FakeState> {
        self.state.clone()
    }
}

impl FakeState {
    pub fn fetches(&self) -> usize {
        self.locate_calls.lock().expect("log poisoned").len()
    }

    pub fn locate_calls(&self) -> Vec<tokio::time::Instant> {
        self.locate_calls.lock().expect("log poisoned").clone()
    }

    pub fn log_calls(&self) -> Vec<(u64, u64)> {
        self.log_calls.lock().expect("log calls poisoned").clone()
    }

    fn advance(&self) -> Step0 {
        let idx = self.cursor.fetch_add(1, Ordering::SeqCst);
        self.steps[idx.min(self.steps.len() - 1)].clone()
    }

    fn current(&self) -> Step0 {
        let idx = self.cursor.load(Ordering::SeqCst);
        let idx = idx.saturating_sub(1).min(self.steps.len() - 1);
        self.steps[idx].clone()
    }
}

impl FakeState {
    pub fn graph_calls(&self) -> Vec<u64> {
        self.graph_calls
            .lock()
            .expect("graph calls poisoned")
            .clone()
    }

    pub fn past_job_calls(&self) -> Vec<u64> {
        self.past_job_calls
            .lock()
            .expect("past job calls poisoned")
            .clone()
    }
}

#[async_trait::async_trait]
impl RunSource for FakeProvider {
    async fn list_runs(&self, query: &RunsQuery) -> Result<RunsPage, ProviderError> {
        if query.limit >= 20 && query.head_sha.is_none() {
            if self.state.history_down.load(Ordering::SeqCst) {
                return Err(ProviderError::Transport("history unavailable".to_string()));
            }
            return Ok(self.state.history.lock().expect("history poisoned").clone());
        }
        self.state
            .locate_calls
            .lock()
            .expect("log poisoned")
            .push(tokio::time::Instant::now());
        match self.state.advance() {
            Step0::NoRun => Ok(RunsPage {
                total_count: 0,
                runs: Vec::new(),
            }),
            Step0::Fail(message) => Err(ProviderError::Other(message)),
            Step0::Transport(message) => Err(ProviderError::Transport(message)),
            Step0::World(world) => Ok(RunsPage {
                total_count: 1,
                runs: vec![world.run],
            }),
            Step0::Page(page) => Ok(page),
            Step0::RateLimited(duration) => Err(ProviderError::RateLimited {
                retry_after: duration,
            }),
        }
    }

    async fn get_run(&self, _run_id: u64) -> Result<WorkflowRun, ProviderError> {
        self.state
            .locate_calls
            .lock()
            .expect("log poisoned")
            .push(tokio::time::Instant::now());
        match self.state.advance() {
            Step0::NoRun => Err(ProviderError::NotFound("no run".to_string())),
            Step0::Fail(message) => Err(ProviderError::Other(message)),
            Step0::Transport(message) => Err(ProviderError::Transport(message)),
            Step0::World(world) => Ok(world.run),
            Step0::Page(page) => Ok(page
                .runs
                .into_iter()
                .next()
                .expect("page step needs at least one run")),
            Step0::RateLimited(duration) => Err(ProviderError::RateLimited {
                retry_after: duration,
            }),
        }
    }

    async fn list_jobs(&self, run_id: u64) -> Result<Vec<Job>, ProviderError> {
        if let Some(reply) = self
            .state
            .jobs_script
            .lock()
            .expect("jobs script poisoned")
            .get_mut(&run_id)
            .and_then(|queue| queue.pop_front())
        {
            return reply;
        }
        if let Some(jobs) = self
            .state
            .past_jobs
            .lock()
            .expect("past jobs poisoned")
            .get(&run_id)
            .cloned()
        {
            self.state
                .past_job_calls
                .lock()
                .expect("past job calls poisoned")
                .push(run_id);
            return Ok(jobs);
        }
        match self.state.current() {
            Step0::World(world) => Ok(world.jobs),
            Step0::Transport(message) => Err(ProviderError::Transport(message.clone())),
            Step0::RateLimited(duration) => Err(ProviderError::RateLimited {
                retry_after: duration,
            }),
            _ => Ok(Vec::new()),
        }
    }
}

#[async_trait::async_trait]
impl doneyet_core::ports::GraphSource for FakeProvider {
    async fn job_graph(
        &self,
        run: &WorkflowRun,
    ) -> Result<Option<doneyet_core::graph::JobGraph>, ProviderError> {
        self.state
            .graph_calls
            .lock()
            .expect("graph calls poisoned")
            .push(run.id);
        self.state
            .graph_script
            .lock()
            .expect("graph script poisoned")
            .pop_front()
            .unwrap_or(Ok(None))
    }
}

#[async_trait::async_trait]
impl doneyet_core::ports::PullRequestSource for FakeProvider {
    async fn pr_head_sha(&self, _number: u64) -> Result<String, ProviderError> {
        Ok("abc123".to_string())
    }
}

#[async_trait::async_trait]
impl AnnotationSource for FakeProvider {
    async fn list_annotations(&self, job_id: u64) -> Result<Vec<Annotation>, ProviderError> {
        let reply = self
            .state
            .annotation_script
            .lock()
            .expect("annotation script poisoned")
            .get_mut(&job_id)
            .and_then(|queue| queue.pop_front());
        match reply {
            Some(reply) => reply,
            None => Ok(Vec::new()),
        }
    }
}

#[async_trait::async_trait]
impl LogSource for FakeProvider {
    fn logs_while_running(&self) -> bool {
        !self
            .state
            .logs_when_done
            .load(std::sync::atomic::Ordering::SeqCst)
    }

    async fn job_logs(&self, _job_id: u64) -> Result<Vec<u8>, ProviderError> {
        Ok(Vec::new())
    }

    async fn job_logs_from(&self, job_id: u64, offset: u64) -> Result<LogChunk, ProviderError> {
        self.state
            .log_calls
            .lock()
            .expect("log calls poisoned")
            .push((job_id, offset));
        let reply = self
            .state
            .log_script
            .lock()
            .expect("log script poisoned")
            .get_mut(&job_id)
            .and_then(|queue| queue.pop_front());
        match reply {
            Some(Ok(chunk)) => Ok(chunk),
            Some(Err(message)) => Err(ProviderError::Other(message)),
            None => Ok(LogChunk {
                bytes: Vec::new(),
                next_offset: offset,
            }),
        }
    }
}

pub struct RunsOnlyProvider {
    page: RunsPage,
}

impl RunsOnlyProvider {
    pub fn new(page: RunsPage) -> Self {
        Self { page }
    }
}

#[async_trait::async_trait]
impl RunSource for RunsOnlyProvider {
    async fn list_runs(&self, _query: &RunsQuery) -> Result<RunsPage, ProviderError> {
        Ok(self.page.clone())
    }

    async fn get_run(&self, _run_id: u64) -> Result<WorkflowRun, ProviderError> {
        self.page
            .runs
            .first()
            .cloned()
            .ok_or_else(|| ProviderError::NotFound("runs-only provider has no runs".to_string()))
    }

    async fn list_jobs(&self, _run_id: u64) -> Result<Vec<Job>, ProviderError> {
        Ok(Vec::new())
    }
}

#[derive(Clone, Default)]
pub struct RecordingRenderer {
    inner: Arc<RecorderInner>,
}

#[derive(Default)]
pub struct RecorderInner {
    frames: Mutex<Vec<(World, Vec<DomainEvent>)>>,
    finishes: Mutex<Vec<Outcome>>,
}

impl RecordingRenderer {
    pub fn frames(&self) -> Vec<(World, Vec<DomainEvent>)> {
        self.inner.frames.lock().expect("frames poisoned").clone()
    }

    pub fn finishes(&self) -> Vec<Outcome> {
        self.inner
            .finishes
            .lock()
            .expect("finishes poisoned")
            .clone()
    }
}

impl doneyet_core::ports::Renderer for RecordingRenderer {
    fn render(
        &mut self,
        world: &World,
        events: &[DomainEvent],
    ) -> Result<(), doneyet_core::ports::RenderError> {
        self.inner
            .frames
            .lock()
            .expect("frames poisoned")
            .push((world.clone(), events.to_vec()));
        Ok(())
    }

    fn finish(&mut self, outcome: &Outcome) -> Result<(), doneyet_core::ports::RenderError> {
        self.inner
            .finishes
            .lock()
            .expect("finishes poisoned")
            .push(outcome.clone());
        Ok(())
    }
}

pub struct ImmediatePush {
    hints: Mutex<VecDeque<RefreshHint>>,
}

impl ImmediatePush {
    pub fn with_hints(hints: Vec<RefreshHint>) -> Self {
        Self {
            hints: Mutex::new(hints.into_iter().collect()),
        }
    }
}

#[async_trait::async_trait]
impl doneyet_core::ports::PushSource for ImmediatePush {
    async fn wait(&mut self) -> Result<RefreshHint, ProviderError> {
        if let Some(hint) = self.hints.lock().expect("hints poisoned").pop_front() {
            return Ok(hint);
        }
        std::future::pending().await
    }
}

pub struct DyingPush;

#[async_trait::async_trait]
impl doneyet_core::ports::PushSource for DyingPush {
    async fn wait(&mut self) -> Result<RefreshHint, ProviderError> {
        Err(ProviderError::Other("push source died".to_string()))
    }
}

pub fn hint() -> RefreshHint {
    RefreshHint {
        repo: repo(),
        run_id: Some(2841),
    }
}

pub struct PageSink {
    pub pages: std::sync::Arc<std::sync::Mutex<Vec<RunsPage>>>,
    pub cancel: CancellationToken,
    pub stop_after: usize,
}

impl doneyet_app::BoardSink for PageSink {
    fn render_page(&mut self, page: &RunsPage) -> Result<(), RenderError> {
        let mut pages = self.pages.lock().expect("pages poisoned");
        pages.push(page.clone());
        if pages.len() >= self.stop_after {
            self.cancel.cancel();
        }
        Ok(())
    }
}

pub fn success_outcome() -> Outcome {
    Outcome {
        run: doneyet_core::model::RunRef {
            id: 2841,
            name: "ci.yml".to_string(),
        },
        conclusion: Conclusion::Success,
    }
}
