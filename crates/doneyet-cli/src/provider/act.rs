use std::io::Read;
use std::path::Path;
use std::sync::Arc;
use std::time::Duration;

use doneyet_act::host::{ActProcess, Host, SystemHost};
use doneyet_act::{TapMode, TapSession};

use super::{Feature, OpenRequest, Opened, ProviderAdapter, Shared, Target, Wait};
use crate::repo;

pub struct Act;

fn looks_like_act_stream(path: &Path) -> bool {
    let mut head = Vec::new();
    std::fs::File::open(path)
        .and_then(|file| file.take(64 * 1024).read_to_end(&mut head))
        .is_ok()
        && String::from_utf8_lossy(&head).contains("\"jobID\"")
}

#[async_trait::async_trait]
impl ProviderAdapter for Act {
    fn name(&self) -> &'static str {
        "act"
    }

    fn about(&self) -> &'static str {
        "a local nektos/act run: a directory where act is running, an `act --json` file, or - for stdin"
    }

    fn supports(&self, _feature: Feature) -> bool {
        false
    }

    fn claims(&self, target: &Target) -> bool {
        match target {
            Target::Stdin => true,
            Target::Stream(path) => looks_like_act_stream(path),
            Target::Local(dir) => doneyet_act::find_act(&SystemHost, dir).is_some(),
            Target::Slug(_) | Target::Url(_) => false,
        }
    }

    async fn open(&self, request: OpenRequest<'_>) -> anyhow::Result<Option<Opened>> {
        let cwd = std::env::current_dir()?;
        let session = match request.target {
            Target::Stdin => TapSession::from_reader(tokio::io::stdin(), run_info(&cwd)),
            Target::Stream(path) => {
                let file = tokio::fs::File::open(path).await.map_err(|e| {
                    anyhow::anyhow!("cannot read act stream {}: {e}", path.display())
                })?;
                TapSession::from_reader(file, run_info(&cwd))
            }
            Target::Local(dir) => {
                let host: Arc<dyn Host> = Arc::new(SystemHost);
                let Some(process) = find_or_wait(&host, dir, request.wait).await? else {
                    return Ok(None);
                };
                let session =
                    TapSession::attach(host, process, run_info(dir), Duration::from_millis(500));
                explain(session.mode());
                session
            }
            Target::Slug(_) | Target::Url(_) => anyhow::bail!(
                "act runs are local: give a directory, an `act --json` file or - for stdin"
            ),
        };
        let repo = session.provider().repo();
        Ok(Some(Opened {
            repo,
            provider: Shared(Arc::new(session.provider().clone())),
            writer: None,
            push: Some(Box::new(session.push_source())),
            pinned_run: Some(doneyet_act::RUN_ID),
            poll: Some(Duration::from_secs(1)),
        }))
    }
}

pub fn mode_notes(mode: Option<&TapMode>) -> Vec<String> {
    match mode {
        Some(TapMode::Stream(path)) => {
            vec![format!("following act's output in {}", path.display())]
        }
        Some(TapMode::Docker { rm }) => {
            let mut notes = vec![
                "act isn't writing --json to a file, so this is a coarse view from Docker (no logs or step names); for the full view start act with `act --json > .act.jsonl`".to_string(),
            ];
            if *rm {
                notes.push(
                    "act runs with --rm, so finished jobs can't be told apart from failed ones"
                        .to_string(),
                );
            }
            notes
        }
        None => Vec::new(),
    }
}

fn explain(mode: Option<&TapMode>) {
    for note in mode_notes(mode) {
        eprintln!("doneyet: {note}");
    }
}

async fn find_or_wait(
    host: &Arc<dyn Host>,
    dir: &Path,
    wait: Option<Wait>,
) -> anyhow::Result<Option<ActProcess>> {
    let mut announced = false;
    loop {
        let (probe, path) = (host.clone(), dir.to_path_buf());
        let found =
            tokio::task::spawn_blocking(move || doneyet_act::find_act(&*probe, &path)).await?;
        if found.is_some() {
            return Ok(found);
        }
        let Some(wait) = &wait else {
            anyhow::bail!("no act run is going on in {}", dir.display());
        };
        if !announced {
            eprintln!(
                "doneyet: waiting for act to start in {} (Ctrl-C to quit)",
                dir.display()
            );
            announced = true;
        }
        let expired = async {
            match wait.deadline {
                Some(deadline) => tokio::time::sleep_until(deadline).await,
                None => std::future::pending().await,
            }
        };
        tokio::select! {
            _ = tokio::time::sleep(Duration::from_secs(1)) => {}
            _ = wait.shutdown.cancelled() => return Ok(None),
            _ = expired => return Ok(None),
        }
    }
}

fn run_info(dir: &std::path::Path) -> doneyet_act::RunInfo {
    let repo = repo::origin_remote_in(dir)
        .and_then(|url| repo::from_remote_url(&url))
        .unwrap_or_else(|| doneyet_core::model::RepoRef {
            owner: "local".to_string(),
            name: dir
                .canonicalize()
                .ok()
                .and_then(|dir| {
                    dir.file_name()
                        .map(|name| name.to_string_lossy().into_owned())
                })
                .unwrap_or_else(|| "repo".to_string()),
        });
    let git = |args: &[&str]| {
        repo::git_stdout(
            std::process::Command::new("git")
                .args(args)
                .current_dir(dir),
        )
    };
    doneyet_act::RunInfo {
        repo,
        title: git(&["log", "-1", "--format=%s"]).unwrap_or_else(|| "local act run".to_string()),
        branch: repo::detect_branch_in(dir),
        sha: git(&["rev-parse", "HEAD"]).unwrap_or_default(),
        event: "push".to_string(),
        started_at: jiff::Timestamp::now(),
    }
}
