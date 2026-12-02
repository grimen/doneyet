use std::collections::HashSet;
use std::io::{BufRead, BufReader};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

use doneyet_core::graph::JobGraph;
use doneyet_core::model::{Conclusion, RepoRef};
use doneyet_core::ports::{ProviderError, PushSource, RefreshHint};
use jiff::{SignedDuration, Timestamp};
use tokio::io::{AsyncBufReadExt, AsyncRead};
use tokio::sync::Notify;

use crate::graph;
use crate::host::{ActProcess, Host};
use crate::plan::{self, PlannedJob};
use crate::provider::ActProvider;
use crate::run::{ActRun, RUN_ID, RunInfo};

const CLOCK_SLACK: SignedDuration = SignedDuration::from_secs(2);

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum TapMode {
    Stream(PathBuf),
    Docker { rm: bool },
}

impl TapMode {
    pub fn for_process(process: &ActProcess) -> Self {
        match &process.stdout {
            Some(path) if process.has_flag("--json") && path.is_file() => {
                TapMode::Stream(path.clone())
            }
            _ => TapMode::Docker {
                rm: process.has_flag("--rm"),
            },
        }
    }
}

pub fn find_act(host: &dyn Host, dir: &Path) -> Option<ActProcess> {
    let dir = canonical(dir);
    host.act_processes()
        .into_iter()
        .filter(|process| !process.is_listing())
        .filter(|process| dir.starts_with(canonical(&process.project_dir())))
        .max_by_key(|process| process.started_at)
}

fn canonical(path: &Path) -> PathBuf {
    path.canonicalize().unwrap_or_else(|_| path.to_path_buf())
}

#[derive(Clone)]
pub struct ActPush {
    notify: Arc<Notify>,
    repo: RepoRef,
}

#[async_trait::async_trait]
impl PushSource for ActPush {
    async fn wait(&mut self) -> Result<RefreshHint, ProviderError> {
        self.notify.notified().await;
        Ok(RefreshHint {
            repo: self.repo.clone(),
            run_id: Some(RUN_ID),
        })
    }
}

pub struct TapSession {
    provider: ActProvider,
    push: ActPush,
    mode: Option<TapMode>,
}

impl TapSession {
    pub fn attach(
        host: Arc<dyn Host>,
        process: ActProcess,
        mut info: RunInfo,
        poll: Duration,
    ) -> Self {
        let (event, planned) = plan::for_event(host.plan(&process), &process.args);
        info.event = event;
        info.started_at = process.started_at;
        let mode = TapMode::for_process(&process);
        let graph = graph::workflow_graph(&*host, &process, &planned);
        let mut run = ActRun::new(info, planned.clone());
        run.ignore_before(process.started_at - CLOCK_SLACK);
        let session = Self::start(run, Some(mode.clone()), graph);
        let provider = session.provider.clone();
        let notify = session.push.notify.clone();
        std::thread::spawn(move || match mode {
            TapMode::Stream(path) => follow_file(&*host, &process, &path, &provider, &notify, poll),
            TapMode::Docker { rm } => {
                watch_docker(&*host, &process, &planned, rm, &provider, &notify, poll)
            }
        });
        session
    }

    pub fn from_reader<R>(reader: R, info: RunInfo) -> Self
    where
        R: AsyncRead + Unpin + Send + 'static,
    {
        let session = Self::start(ActRun::new(info, Vec::new()), None, None);
        let provider = session.provider.clone();
        let notify = session.push.notify.clone();
        tokio::spawn(async move {
            let mut lines = tokio::io::BufReader::new(reader).lines();
            while let Ok(Some(line)) = lines.next_line().await {
                if provider.with_state(|run| run.apply_line(&line)) {
                    notify.notify_one();
                }
            }
            provider.with_state(ActRun::finish);
            notify.notify_one();
        });
        session
    }

    fn start(run: ActRun, mode: Option<TapMode>, graph: Option<JobGraph>) -> Self {
        let repo = run.repo().clone();
        let provider = ActProvider::new(run);
        Self {
            provider: match graph {
                Some(graph) => provider.with_graph(graph),
                None => provider,
            },
            push: ActPush {
                notify: Arc::new(Notify::new()),
                repo,
            },
            mode,
        }
    }

    pub fn provider(&self) -> &ActProvider {
        &self.provider
    }

    pub fn push_source(&self) -> ActPush {
        self.push.clone()
    }

    pub fn mode(&self) -> Option<&TapMode> {
        self.mode.as_ref()
    }
}

fn follow_file(
    host: &dyn Host,
    process: &ActProcess,
    path: &Path,
    provider: &ActProvider,
    notify: &Notify,
    poll: Duration,
) {
    let Ok(file) = std::fs::File::open(path) else {
        provider.with_state(ActRun::finish);
        notify.notify_one();
        return;
    };
    let mut reader = BufReader::new(file);
    let mut pending = String::new();
    let mut draining = false;
    loop {
        match reader.read_line(&mut pending) {
            Ok(0) | Err(_) => {
                if draining {
                    break;
                }
                if host.alive(process.pid) {
                    std::thread::sleep(poll);
                } else {
                    draining = true;
                }
            }
            Ok(_) if pending.ends_with('\n') => {
                if provider.with_state(|run| run.apply_line(&pending)) {
                    notify.notify_one();
                }
                pending.clear();
            }
            Ok(_) => {}
        }
    }
    provider.with_state(|run| {
        run.apply_line(&pending);
        run.finish();
    });
    notify.notify_one();
}

fn watch_docker(
    host: &dyn Host,
    process: &ActProcess,
    planned: &[PlannedJob],
    rm: bool,
    provider: &ActProvider,
    notify: &Notify,
    poll: Duration,
) {
    let project = canonical(&process.project_dir());
    let names: Vec<(String, &PlannedJob)> = planned
        .iter()
        .map(|job| (plan::container_name(&job.workflow, &job.name), job))
        .collect();
    let mut seen: HashSet<String> = HashSet::new();
    loop {
        let alive = host.alive(process.pid);
        let now = Timestamp::now();
        let containers: Vec<_> = host
            .containers()
            .into_iter()
            .filter(|container| container.created >= process.started_at - CLOCK_SLACK)
            .filter(|container| {
                container
                    .mounts
                    .iter()
                    .any(|mount| canonical(mount) == project)
            })
            .collect();
        for (name, job) in &names {
            let key = job.key();
            let container = containers.iter().find(|container| &container.name == name);
            match container {
                Some(container) => {
                    seen.insert(key.clone());
                    provider.with_state(|run| {
                        run.job_started(&key, Some(&job.job_id), container.created)
                    });
                    if container.running
                        && alive
                        && let Some(step) = host.running_step(name)
                    {
                        provider.with_state(|run| {
                            for earlier in 0..step {
                                let step_key = format!("docker:{earlier}");
                                run.step_seen(&key, &step_key, &step_name(earlier), now);
                                run.step_finished(&key, &step_key, Conclusion::Success, now);
                            }
                            run.step_seen(&key, &format!("docker:{step}"), &step_name(step), now);
                        });
                    }
                }
                None if seen.contains(&key) => provider.with_state(|run| {
                    if run.job_phase(&key).is_some_and(|phase| phase.is_active()) {
                        let conclusion = if rm {
                            Conclusion::Neutral
                        } else {
                            Conclusion::Success
                        };
                        run.job_finished(&key, conclusion, now);
                    }
                }),
                None => {}
            }
        }
        if !alive {
            provider.with_state(|run| {
                for (name, job) in &names {
                    let key = job.key();
                    let left = containers.iter().any(|container| &container.name == name);
                    if left && run.job_phase(&key).is_some_and(|phase| phase.is_active()) {
                        let conclusion = if rm {
                            Conclusion::Neutral
                        } else {
                            Conclusion::Failure
                        };
                        run.job_finished(&key, conclusion, now);
                    }
                }
                run.finish();
            });
            notify.notify_one();
            return;
        }
        notify.notify_one();
        std::thread::sleep(poll);
    }
}

fn step_name(index: u64) -> String {
    format!("step {}", index + 1)
}
