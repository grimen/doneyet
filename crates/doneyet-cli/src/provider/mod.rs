pub mod act;
pub mod github;

use std::path::{Path, PathBuf};
use std::str::FromStr;
use std::sync::Arc;
use std::time::Duration;

use doneyet_core::graph::JobGraph;
use doneyet_core::model::{Annotation, Job, RepoRef, RunsPage, RunsQuery, WorkflowRun};
use doneyet_core::ports::{
    AnnotationSource, GraphSource, LogChunk, LogSource, PipelineProvider, ProviderError,
    PullRequestSource, PushSource, RunSource, RunWriteSource,
};
use tokio_util::sync::CancellationToken;

use crate::CommonArgs;
use crate::config::Config;

/// What the user pointed doneyet at; adapters claim targets to be detected.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Target {
    /// A directory; also the default (the current directory).
    Local(PathBuf),
    /// `OWNER/NAME`.
    Slug(RepoRef),
    /// An `https://`, `http://`, `ssh://` or `git@` URL.
    Url(String),
    /// An existing file, e.g. a saved event stream.
    Stream(PathBuf),
    /// `-`.
    Stdin,
}

impl Target {
    pub fn parse(arg: Option<&str>) -> anyhow::Result<Target> {
        let Some(raw) = arg else {
            return Ok(Target::Local(std::env::current_dir()?));
        };
        if raw == "-" {
            return Ok(Target::Stdin);
        }
        if ["https://", "http://", "git@", "ssh://"]
            .iter()
            .any(|scheme| raw.starts_with(scheme))
        {
            return Ok(Target::Url(raw.to_string()));
        }
        let path = Path::new(raw);
        if path.is_dir() {
            return Ok(Target::Local(path.to_path_buf()));
        }
        if path.is_file() {
            return Ok(Target::Stream(path.to_path_buf()));
        }
        RepoRef::from_str(raw).map(Target::Slug).map_err(|_| {
            anyhow::anyhow!("{raw:?} is not OWNER/NAME, a repository URL, a directory, a file or -")
        })
    }

    pub fn describe(&self) -> String {
        match self {
            Target::Local(dir) => dir.display().to_string(),
            Target::Slug(repo) => repo.to_string(),
            Target::Url(url) => url.clone(),
            Target::Stream(path) => path.display().to_string(),
            Target::Stdin => "stdin".to_string(),
        }
    }

    pub fn local_dir(&self) -> Option<&Path> {
        match self {
            Target::Local(dir) => Some(dir),
            _ => None,
        }
    }
}

/// Capabilities that flags and commands depend on. An adapter that doesn't
/// support one gets the flag refused before it is opened.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Feature {
    BranchFilter,
    Commits,
    PullRequests,
    RunIds,
    Webhooks,
    Rerun,
    Cancel,
}

impl Feature {
    fn label(self) -> &'static str {
        match self {
            Feature::BranchFilter => "--branch",
            Feature::Commits => "--commit",
            Feature::PullRequests => "--pr",
            Feature::RunIds => "--run-id",
            Feature::Webhooks => "--webhook",
            Feature::Rerun => "rerun",
            Feature::Cancel => "cancel",
        }
    }
}

/// Lets a provider wait for a run to appear, until Ctrl-C or `--timeout`.
pub struct Wait {
    pub shutdown: CancellationToken,
    pub deadline: Option<tokio::time::Instant>,
}

/// Everything an adapter gets to build its provider.
pub struct OpenRequest<'a> {
    pub target: &'a Target,
    pub common: &'a CommonArgs,
    pub config: &'a Config,
    /// Set only by `watch`; other commands want an answer now.
    pub wait: Option<Wait>,
    /// `--webhook` address and secret, when given.
    pub webhook: Option<(String, String)>,
}

/// A ready provider, as commands use it.
pub struct Opened {
    /// Shown in headers and passed in queries.
    pub repo: RepoRef,
    pub provider: Shared,
    /// `Some` when the provider can rerun and cancel.
    pub writer: Option<Arc<dyn RunWriteSource>>,
    pub push: Option<Box<dyn PushSource>>,
    /// Set when the target is a single run, so `watch` follows it.
    pub pinned_run: Option<u64>,
    /// Overrides the poll interval.
    pub poll: Option<Duration>,
}

/// Connects a provider to the CLI: how it is named, detected and opened.
/// See `docs/extending.md`.
#[async_trait::async_trait]
pub trait ProviderAdapter: Send + Sync {
    /// The `--provider` value.
    fn name(&self) -> &'static str;
    /// One line for `doneyet providers`.
    fn about(&self) -> &'static str;
    fn supports(&self, feature: Feature) -> bool;
    /// Whether this provider recognises the target. Runs on a blocking
    /// thread; may shell out, must not change anything.
    fn claims(&self, target: &Target) -> bool;
    /// Builds the provider. `Ok(None)` means a wait was cut short.
    async fn open(&self, request: OpenRequest<'_>) -> anyhow::Result<Option<Opened>>;
}

/// Every adapter, in detection order: more specific first.
pub static ALL: &[&dyn ProviderAdapter] = &[&act::Act, &github::Github];

pub fn names() -> Vec<&'static str> {
    ALL.iter().map(|adapter| adapter.name()).collect()
}

pub fn find(name: &str) -> Option<&'static dyn ProviderAdapter> {
    ALL.iter().copied().find(|adapter| adapter.name() == name)
}

pub fn default_branch(target: &Target, explicit: Option<String>) -> Option<String> {
    explicit.or_else(|| target.local_dir().and_then(crate::repo::detect_branch_in))
}

pub fn select<'a>(
    adapters: &[&'a dyn ProviderAdapter],
    target: &Target,
    explicit: Option<&str>,
) -> anyhow::Result<&'a dyn ProviderAdapter> {
    let known = || {
        adapters
            .iter()
            .map(|adapter| adapter.name())
            .collect::<Vec<_>>()
            .join(", ")
    };
    if let Some(name) = explicit {
        return adapters
            .iter()
            .copied()
            .find(|adapter| adapter.name() == name)
            .ok_or_else(|| {
                anyhow::anyhow!("unknown provider {name:?}; known providers: {}", known())
            });
    }
    adapters
        .iter()
        .copied()
        .find(|adapter| adapter.claims(target))
        .ok_or_else(|| {
            anyhow::anyhow!(
                "can't tell where runs for {} come from: no provider recognises it; pass --provider ({})",
                target.describe(),
                known()
            )
        })
}

pub fn select_for<'a>(
    adapters: &[&'a dyn ProviderAdapter],
    target: &Target,
    explicit: Option<&str>,
    needs: &[Feature],
) -> anyhow::Result<&'a dyn ProviderAdapter> {
    if explicit.is_none() {
        let capable: Vec<&'a dyn ProviderAdapter> = adapters
            .iter()
            .copied()
            .filter(|adapter| needs.iter().all(|feature| adapter.supports(*feature)))
            .collect();
        if let Ok(adapter) = select(&capable, target, None) {
            return Ok(adapter);
        }
    }
    select(adapters, target, explicit)
}

pub fn require(adapter: &dyn ProviderAdapter, feature: Feature) -> anyhow::Result<()> {
    if adapter.supports(feature) {
        Ok(())
    } else {
        anyhow::bail!(
            "{} isn't available for {} runs",
            feature.label(),
            adapter.name()
        )
    }
}

pub async fn open(
    repo_arg: Option<&str>,
    common: &CommonArgs,
    config: &Config,
    needs: &[Feature],
    wait: Option<Wait>,
    webhook: Option<(String, String)>,
) -> anyhow::Result<Option<(Target, Opened)>> {
    let target = Target::parse(repo_arg)?;
    let explicit = common.provider.clone().or_else(|| config.provider.clone());
    let probe = target.clone();
    let wanted = needs.to_vec();
    let adapter = tokio::task::spawn_blocking(move || {
        select_for(ALL, &probe, explicit.as_deref(), &wanted).map(|adapter| adapter.name())
    })
    .await??;
    let adapter = find(adapter).expect("selected from the registry");
    for feature in needs {
        require(adapter, *feature)?;
    }
    let opened = adapter
        .open(OpenRequest {
            target: &target,
            common,
            config,
            wait,
            webhook,
        })
        .await?;
    Ok(opened.map(|opened| (target, opened)))
}

#[derive(Clone)]
pub struct Shared(pub Arc<dyn PipelineProvider>);

#[async_trait::async_trait]
impl RunSource for Shared {
    async fn list_runs(&self, query: &RunsQuery) -> Result<RunsPage, ProviderError> {
        self.0.list_runs(query).await
    }
    async fn get_run(&self, run_id: u64) -> Result<WorkflowRun, ProviderError> {
        self.0.get_run(run_id).await
    }
    async fn list_jobs(&self, run_id: u64) -> Result<Vec<Job>, ProviderError> {
        self.0.list_jobs(run_id).await
    }
}

#[async_trait::async_trait]
impl LogSource for Shared {
    fn logs_while_running(&self) -> bool {
        self.0.logs_while_running()
    }

    async fn job_logs(&self, job_id: u64) -> Result<Vec<u8>, ProviderError> {
        self.0.job_logs(job_id).await
    }
    async fn job_logs_from(&self, job_id: u64, offset: u64) -> Result<LogChunk, ProviderError> {
        self.0.job_logs_from(job_id, offset).await
    }
}

#[async_trait::async_trait]
impl AnnotationSource for Shared {
    async fn list_annotations(&self, job_id: u64) -> Result<Vec<Annotation>, ProviderError> {
        self.0.list_annotations(job_id).await
    }
}

#[async_trait::async_trait]
impl GraphSource for Shared {
    async fn job_graph(&self, run: &WorkflowRun) -> Result<Option<JobGraph>, ProviderError> {
        self.0.job_graph(run).await
    }
}

#[async_trait::async_trait]
impl PullRequestSource for Shared {
    async fn pr_head_sha(&self, number: u64) -> Result<String, ProviderError> {
        self.0.pr_head_sha(number).await
    }
}
